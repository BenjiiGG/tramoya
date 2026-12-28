//! Lectura de un lienzo desde la GPU para la vista previa.
//!
//! Se reduce en la GPU y se lee con un fotograma de retraso, para no detener el
//! hilo gráfico esperando a la copia. El mismo camino sirve en Windows, X11 y
//! Wayland; en Windows solo se usa si no se puede pintar directamente en la
//! ventana (véase [`super::display`]).

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use tramoya_model::Canvas;
use tramoya_obs_sys as sys;
use tramoya_obs_sys::Obs;

use super::display;
use crate::{Frame, PreviewFeed};

const PREVIEW_SIDE: u32 = 1280;
const PREVIEW_FPS: u32 = 30;

pub(super) fn fit(canvas: Canvas, max_side: u32) -> (u32, u32) {
    let side = canvas.width.max(canvas.height);
    if side <= max_side {
        return (canvas.width, canvas.height);
    }
    let scale = |v: u32| (u64::from(v) * u64::from(max_side) / u64::from(side)).max(2) as u32;
    (scale(canvas.width), scale(canvas.height))
}

/// Lado que se lee para un hueco de `wanted` píxeles. Va a saltos: cambiar el
/// tamaño de la ventana no debe crear superficies nuevas a cada píxel.
fn side_for(wanted: u32) -> u32 {
    if wanted == 0 { PREVIEW_SIDE } else { wanted.next_multiple_of(64).min(PREVIEW_SIDE) }
}

struct Surfaces {
    size: (u32, u32),
    render: *mut sys::gs_texrender_t,
    stages: [*mut sys::gs_stagesurf_t; 2],
    filled: [bool; 2],
    next: usize,
}

/// Lo que el hilo del motor le dice al hilo gráfico.
#[derive(Default)]
struct Target {
    width: AtomicU32,
    height: AtomicU32,
    /// Uno de cada cuántos fotogramas se lee.
    every: AtomicU32,
}

/// Se instala como función de retorno del hilo gráfico. Vive en una caja con
/// dirección estable que `Preview` libera después de quitarla.
struct Renderer {
    obs: &'static Obs,
    feed: PreviewFeed,
    /// Nulo es el principal.
    canvas: *mut sys::obs_canvas_t,
    target: Arc<Target>,
    /// Instante del último fotograma visto.
    time: u64,
    tick: u32,
    surfaces: Option<Surfaces>,
    /// Memoria del último fotograma que resultó igual al anterior.
    spare: Vec<u8>,
}

pub(super) struct Preview {
    obs: &'static Obs,
    renderer: *mut Renderer,
    target: Arc<Target>,
    canvas: *mut sys::obs_canvas_t,
    program: Arc<display::Program>,
}

impl Preview {
    /// # Safety
    /// `canvas` es nulo (el principal) o un lienzo que vive más que el resultado.
    pub unsafe fn install(obs: &'static Obs, canvas: *mut sys::obs_canvas_t, feed: PreviewFeed) -> Self {
        let target = Arc::new(Target::default());
        let program = Arc::new(display::Program::default());
        let shown = program.clone();
        feed.set_opener(Some(Box::new(move |window| display::open(obs, &shown, window))));
        let renderer = Box::into_raw(Box::new(Renderer {
            obs,
            feed,
            canvas,
            target: target.clone(),
            time: 0,
            tick: 0,
            surfaces: None,
            spare: Vec::new(),
        }));
        // SAFETY: el puntero es estable y se retira en `drop` antes de liberarlo.
        unsafe { (obs.obs_add_main_rendered_callback)(on_rendered, renderer.cast()) };
        Self { obs, renderer, target, canvas, program }
    }

    pub fn set_canvas(&self, canvas: Canvas, fps: u32) {
        self.program.set(self.canvas, canvas);
        self.target.width.store(canvas.width, Ordering::Relaxed);
        self.target.height.store(canvas.height, Ordering::Relaxed);
        self.target.every.store((fps / PREVIEW_FPS).max(1), Ordering::Relaxed);
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.program.clear();
        // SAFETY: quitar la función espera a que termine la que esté en curso
        // (comparten cerrojo); después nadie más usa el puntero.
        unsafe {
            (self.obs.obs_remove_main_rendered_callback)(on_rendered, self.renderer.cast());
            let mut renderer = Box::from_raw(self.renderer);
            (self.obs.obs_enter_graphics)();
            renderer.release();
            (self.obs.obs_leave_graphics)();
            renderer.feed.set_opener(None);
            renderer.feed.clear();
        }
    }
}

unsafe extern "C" fn on_rendered(param: *mut c_void) {
    // SAFETY: `param` es el `Renderer` instalado y, hasta que se retira esta
    // función, solo lo usa el hilo gráfico.
    let renderer = unsafe { &mut *param.cast::<Renderer>() };
    // Se llama una vez por lienzo y fotograma, sin decir cuál: basta con una.
    // SAFETY: función de consulta.
    let time = unsafe { (renderer.obs.obs_get_video_frame_time)() };
    if std::mem::replace(&mut renderer.time, time) == time {
        return;
    }
    renderer.tick = renderer.tick.wrapping_add(1);
    let every = renderer.target.every.load(Ordering::Relaxed);
    if every > 0 && renderer.feed.is_enabled() && renderer.tick.is_multiple_of(every) {
        // SAFETY: estamos en el hilo gráfico, con el contexto activo.
        unsafe { renderer.capture() };
    }
}

impl Renderer {
    /// # Safety
    /// Con el contexto gráfico activo.
    unsafe fn capture(&mut self) {
        let obs = self.obs;
        let canvas = Canvas {
            width: self.target.width.load(Ordering::Relaxed),
            height: self.target.height.load(Ordering::Relaxed),
        };
        if canvas.width == 0 || canvas.height == 0 {
            return;
        }
        let size = fit(canvas, side_for(self.feed.side()));
        // SAFETY: contexto activo (lo exige la función).
        unsafe {
            if self.surfaces.as_ref().is_none_or(|s| s.size != size) {
                self.release();
                self.surfaces = Surfaces::new(obs, size);
            }
            let Some(s) = &mut self.surfaces else { return };
            let (write, read) = (s.next, 1 - s.next);
            if s.filled[read]
                && let Some(frame) = read_stage(obs, s.stages[read], size, std::mem::take(&mut self.spare))
            {
                // Con la imagen quieta, la ventana no tiene nada que redibujar.
                if self.feed.latest().is_some_and(|last| *last == frame) {
                    self.spare = frame.rgba;
                } else {
                    self.feed.publish(frame);
                }
            }
            let source = self.canvas;
            let paint = || match source.is_null() {
                true => (obs.obs_render_main_texture)(),
                false => (obs.obs_render_canvas_texture)(source),
            };
            if draw(obs, s.render, size, canvas, paint) {
                (obs.gs_stage_texture)(s.stages[write], (obs.gs_texrender_get_texture)(s.render));
                s.filled[write] = true;
                s.next = read;
            }
        }
    }

    /// # Safety
    /// Con el contexto gráfico activo.
    unsafe fn release(&mut self) {
        if let Some(s) = self.surfaces.take() {
            // SAFETY: contexto activo y objetos propios.
            unsafe { s.destroy(self.obs) }
        }
    }
}

impl Surfaces {
    /// # Safety
    /// Con el contexto gráfico activo.
    unsafe fn new(obs: &Obs, size: (u32, u32)) -> Option<Self> {
        // SAFETY: contexto activo.
        let s = unsafe {
            Self {
                size,
                render: (obs.gs_texrender_create)(sys::GS_RGBA, sys::GS_ZS_NONE),
                stages: std::array::from_fn(|_| (obs.gs_stagesurface_create)(size.0, size.1, sys::GS_RGBA)),
                filled: [false; 2],
                next: 0,
            }
        };
        if s.render.is_null() || s.stages.iter().any(|p| p.is_null()) {
            // SAFETY: contexto activo.
            unsafe { s.destroy(obs) };
            return None;
        }
        Some(s)
    }

    /// # Safety
    /// Con el contexto gráfico activo.
    unsafe fn destroy(self, obs: &Obs) {
        // SAFETY: objetos propios, creados en este contexto.
        unsafe {
            if !self.render.is_null() {
                (obs.gs_texrender_destroy)(self.render);
            }
            for stage in self.stages.into_iter().filter(|p| !p.is_null()) {
                (obs.gs_stagesurface_destroy)(stage);
            }
        }
    }
}

/// # Safety
/// Con el contexto gráfico activo y punteros válidos.
unsafe fn draw(
    obs: &Obs,
    render: *mut sys::gs_texrender_t,
    size: (u32, u32),
    canvas: Canvas,
    paint: impl FnOnce(),
) -> bool {
    // SAFETY: lo garantiza quien llama; estado de mezcla restaurado al salir.
    unsafe {
        (obs.gs_texrender_reset)(render);
        if !(obs.gs_texrender_begin_with_color_space)(render, size.0, size.1, sys::GS_CS_SRGB) {
            return false;
        }
        let black = sys::vec4 { ptr: [0.0, 0.0, 0.0, 1.0] };
        (obs.gs_clear)(sys::GS_CLEAR_COLOR, &black, 0.0, 0);
        (obs.gs_ortho)(0.0, canvas.width as f32, 0.0, canvas.height as f32, -100.0, 100.0);
        (obs.gs_blend_state_push)();
        (obs.gs_blend_function)(sys::GS_BLEND_ONE, sys::GS_BLEND_ZERO);
        paint();
        (obs.gs_blend_state_pop)();
        (obs.gs_texrender_end)(render);
    }
    true
}

/// # Safety
/// Con el contexto gráfico activo y una superficie de tamaño `size`.
unsafe fn read_stage(obs: &Obs, stage: *mut sys::gs_stagesurf_t, size: (u32, u32), mut rgba: Vec<u8>) -> Option<Frame> {
    let (width, height) = size;
    let row = width as usize * 4;
    rgba.resize(row * height as usize, 0);
    let (mut data, mut stride) = (std::ptr::null_mut::<u8>(), 0u32);
    // SAFETY: mientras está mapeada, la superficie ofrece `height` filas de
    // `stride` bytes, con `stride >= row`.
    unsafe {
        if !(obs.gs_stagesurface_map)(stage, &mut data, &mut stride) {
            return None;
        }
        for (y, line) in rgba.chunks_exact_mut(row).enumerate() {
            let source = std::slice::from_raw_parts(data.add(y * stride as usize), row);
            // El programa es opaco, diga lo que diga su canal alfa.
            for (to, from) in line.as_chunks_mut::<4>().0.iter_mut().zip(source.as_chunks::<4>().0) {
                *to = [from[0], from[1], from[2], 255];
            }
        }
        (obs.gs_stagesurface_unmap)(stage);
    }
    Some(Frame { width, height, rgba })
}

/// Dibuja una fuente (normalmente una escena) y espera a tener la imagen.
pub(super) fn render_once(
    obs: &'static Obs,
    source: *mut sys::obs_source_t,
    canvas: Canvas,
    max_side: u32,
) -> Option<Frame> {
    let size = fit(canvas, max_side);
    // SAFETY: entra y sale del contexto en la misma función; `source` es válida.
    unsafe {
        (obs.obs_enter_graphics)();
        let frame = Surfaces::new(obs, size).and_then(|s| {
            let drawn = draw(obs, s.render, size, canvas, || (obs.obs_source_video_render)(source));
            let frame = drawn.then(|| {
                (obs.gs_stage_texture)(s.stages[0], (obs.gs_texrender_get_texture)(s.render));
                read_stage(obs, s.stages[0], size, Vec::new())
            });
            s.destroy(obs);
            frame.flatten()
        });
        (obs.obs_leave_graphics)();
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_visible_size_is_read() {
        assert_eq!(side_for(0), 1280);
        assert_eq!(side_for(730), 768);
        assert_eq!(side_for(768), 768);
        assert_eq!(side_for(3000), 1280);
    }

    #[test]
    fn previews_keep_the_canvas_shape() {
        assert_eq!(fit(Canvas::HORIZONTAL, 1280), (1280, 720));
        assert_eq!(fit(Canvas::VERTICAL, 1280), (720, 1280));
        assert_eq!(fit(Canvas { width: 640, height: 360 }, 1280), (640, 360));
    }
}
