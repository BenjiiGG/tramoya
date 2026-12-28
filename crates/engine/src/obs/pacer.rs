//! Espera entre fotogramas sin gastar procesador.
//!
//! El hilo gráfico de libobs duerme hasta uno o dos milisegundos antes de cada
//! fotograma y el resto lo pasa dando vueltas: un 4 % de un núcleo sin hacer nada.
//! Aquí se le encarga una tarea, la última de cada fotograma, que duerme con un
//! temporizador de alta resolución casi hasta la hora. Lo que queda lo espera él.
//!
//! Las marcas de tiempo no dependen de esto: libobs avanza siempre un intervalo
//! exacto. Si la tarea no llega a tiempo, espera como siempre. Y si Windows despierta
//! tarde alguna vez, se deja un rato la espera de libobs.
//!
//! Dormir de verdad tiene un riesgo: con el procesador lleno, otro hilo puede ocupar
//! el sitio. Por eso el gráfico pasa a prioridad alta; apenas trabaja, y así es más
//! puntual que el original (medido en `docs/verificacion.md`).

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::null;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{JoinHandle, Thread};

use tramoya_obs_sys as sys;
use tramoya_obs_sys::Obs;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, GetCurrentThread, SetThreadPriority,
    SetWaitableTimer, THREAD_PRIORITY_HIGHEST, TIMER_ALL_ACCESS, WaitForSingleObject,
};

/// Con esta variable, la espera entre fotogramas es la de libobs. Para comparar.
const STOCK_ENV: &str = "TRAMOYA_ESPERA_ORIGINAL";
/// Lo que se deja para la espera de libobs.
const MARGIN_NS: u64 = 500_000;
/// Cuánto se confía solo en libobs después de un retraso grande. Es corto porque uno
/// suelto no pierde nada; si el equipo sigue ahogado, vuelve a saltar.
const REST_NS: u64 = 5_000_000_000;

thread_local! {
    /// Si este hilo ya tiene prioridad alta.
    static RAISED: Cell<bool> = const { Cell::new(false) };
}

/// Lo usa el hilo gráfico, quizá después de soltar el [`Pacer`]: vive para siempre.
pub(super) struct Alarm {
    obs: &'static Obs,
    timer: HANDLE,
    /// Hasta entonces, la espera es la de libobs.
    resting_until: AtomicU64,
}

// SAFETY: un temporizador de Windows se puede usar desde cualquier hilo.
unsafe impl Send for Alarm {}
// SAFETY: lo mismo.
unsafe impl Sync for Alarm {}

impl Alarm {
    /// `None` antes de Windows 10 1803, que no tiene estos temporizadores, o si se
    /// ha pedido la espera original con [`STOCK_ENV`].
    pub fn new(obs: &'static Obs) -> Option<&'static Self> {
        if std::env::var_os(STOCK_ENV).is_some() {
            return None;
        }
        // SAFETY: sin nombre ni atributos.
        let timer =
            unsafe { CreateWaitableTimerExW(null(), null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS) };
        (!timer.is_null()).then(|| &*Box::leak(Box::new(Self { obs, timer, resting_until: AtomicU64::new(0) })))
    }

    fn sleep(&self) {
        // Cada reinicio del vídeo estrena hilo.
        if !RAISED.replace(true) {
            // SAFETY: el identificador del hilo actual siempre vale.
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
        }
        // SAFETY: solo se llama desde el hilo gráfico, con el vídeo en marcha.
        let (now, frame, interval) = unsafe {
            ((self.obs.os_gettime_ns)(), (self.obs.obs_get_video_frame_time)(), (self.obs.obs_get_frame_interval_ns)())
        };
        let wait = until_wake(now, frame, interval);
        if wait == 0 || now < self.resting_until.load(Ordering::Relaxed) {
            return;
        }
        // Negativo es relativo, en unidades de 100 ns.
        let due = -((wait / 100) as i64);
        // SAFETY: `timer` es nuestro y no se cierra; `due` vive durante la llamada.
        let woke = unsafe {
            if SetWaitableTimer(self.timer, &due, 0, None, null(), 0) == 0 {
                return;
            }
            WaitForSingleObject(self.timer, (wait / 1_000_000) as u32 + 2);
            (self.obs.os_gettime_ns)()
        };
        let late = woke.saturating_sub(now + wait);
        // Hasta aquí no se pierde nada: el fotograma sale algo tarde, con su marca de tiempo exacta.
        if late > interval / 4 {
            self.resting_until.store(woke + REST_NS, Ordering::Relaxed);
            log::info!("Windows despertó {} ms tarde al hilo gráfico: espera libobs un rato.", late / 1_000_000);
        }
    }
}

/// Cuánto dormir para despertar poco antes del fotograma siguiente a `frame`.
fn until_wake(now: u64, frame: u64, interval: u64) -> u64 {
    (frame + interval).saturating_sub(now + MARGIN_NS).min(interval)
}

/// Encarga la espera de cada fotograma. Hay que soltarlo antes de reiniciar o
/// cerrar el vídeo de libobs.
pub(super) struct Pacer {
    obs: &'static Obs,
    /// De `Box::into_raw`: el hilo al que avisa cada fotograma.
    helper: *mut Thread,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Pacer {
    pub fn start(alarm: &'static Alarm) -> Option<Self> {
        let obs = alarm.obs;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        // Desde el propio hilo gráfico libobs ejecutaría la tarea en el acto.
        let worker = std::thread::Builder::new()
            .name("espera".into())
            .stack_size(64 * 1024)
            .spawn(move || {
                loop {
                    std::thread::park();
                    if stopped.load(Ordering::Acquire) {
                        break;
                    }
                    let alarm = std::ptr::from_ref(alarm).cast_mut().cast();
                    // SAFETY: `alarm` vive para siempre; `Drop` espera a este hilo antes de que el vídeo se cierre.
                    unsafe { (obs.obs_queue_task)(sys::OBS_TASK_GRAPHICS, on_frame_end, alarm, false) };
                }
            })
            .ok()?;
        let helper = Box::into_raw(Box::new(worker.thread().clone()));
        // SAFETY: `helper` vive hasta que `Drop` retira la llamada.
        unsafe { (obs.obs_add_tick_callback)(on_frame_start, helper.cast()) };
        Some(Self { obs, helper, stop, worker: Some(worker) })
    }
}

impl Drop for Pacer {
    fn drop(&mut self) {
        // SAFETY: los mismos argumentos que al añadirla. Al volver, nadie usa `helper`.
        unsafe {
            (self.obs.obs_remove_tick_callback)(on_frame_start, self.helper.cast());
            drop(Box::from_raw(self.helper));
        }
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

unsafe extern "C" fn on_frame_start(helper: *mut c_void, _: f32) {
    // SAFETY: es el `Thread` de `Pacer::start`.
    unsafe { &*helper.cast::<Thread>() }.unpark();
}

unsafe extern "C" fn on_frame_end(alarm: *mut c_void) {
    // SAFETY: es el `Alarm` de `Pacer::start`, que no se libera.
    unsafe { &*alarm.cast::<Alarm>() }.sleep();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wakes_just_before_the_next_frame_and_never_oversleeps() {
        const FRAME: u64 = 33_333_333;
        let start = 1_000 * FRAME;
        assert_eq!(until_wake(start + 2_000_000, start, FRAME), FRAME - 2_000_000 - MARGIN_NS);
        // Ya es la hora, o se ha pasado: que siga libobs.
        assert_eq!(until_wake(start + FRAME - MARGIN_NS, start, FRAME), 0);
        assert_eq!(until_wake(start + 3 * FRAME, start, FRAME), 0);
        // Un reloj que no cuadra no puede parar el vídeo.
        assert_eq!(until_wake(0, start, FRAME), FRAME);
    }
}
