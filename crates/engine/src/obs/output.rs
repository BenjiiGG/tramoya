//! Grabación y emisión.

use std::ffi::{CStr, c_void};
use std::rc::Rc;

use crossbeam_channel::{Receiver, Sender};
use tramoya_obs_sys as sys;
use tramoya_obs_sys::Obs;

use super::handles::{Encoder, Output, Service};
use crate::{OutputId, VideoEncoder};

#[derive(Clone, Copy)]
pub(super) enum Signal {
    Started,
    Stopped(i64),
    Reconnecting,
    Reconnected,
}

const SIGNALS: [(&CStr, sys::signal_callback_t); 4] =
    [(c"start", on_start), (c"stop", on_stop), (c"reconnect", on_reconnect), (c"reconnect_success", on_reconnected)];

struct Context {
    obs: &'static Obs,
    sender: Sender<Signal>,
}

/// # Safety
/// `data` debe ser el `Context` registrado con la señal.
unsafe fn send(data: *mut c_void, signal: Signal) {
    // SAFETY: lo garantiza quien llama.
    let context = unsafe { &*data.cast::<Context>() };
    let _ = context.sender.send(signal);
}

unsafe extern "C" fn on_start(data: *mut c_void, _: *mut sys::calldata_t) {
    // SAFETY: registrado con su contexto.
    unsafe { send(data, Signal::Started) }
}
unsafe extern "C" fn on_stop(data: *mut c_void, call: *mut sys::calldata_t) {
    let mut code: i64 = 0;
    // SAFETY: «code» es un `long long` según la declaración de la señal.
    unsafe {
        let obs = (*data.cast::<Context>()).obs;
        (obs.calldata_get_data)(call, c"code".as_ptr(), (&raw mut code).cast(), size_of::<i64>());
        send(data, Signal::Stopped(code));
    }
}
unsafe extern "C" fn on_reconnect(data: *mut c_void, _: *mut sys::calldata_t) {
    // SAFETY: registrado con su contexto.
    unsafe { send(data, Signal::Reconnecting) }
}
unsafe extern "C" fn on_reconnected(data: *mut c_void, _: *mut sys::calldata_t) {
    // SAFETY: registrado con su contexto.
    unsafe { send(data, Signal::Reconnected) }
}

/// Los codificadores de una salida, o de todas las emisiones a la vez: se
/// comprime una vez y se envía a cada destino.
pub(super) struct Encoders {
    pub video: Encoder,
    pub audio: Encoder,
    pub info: VideoEncoder,
}

/// Una salida en marcha con todo lo que necesita vivo a su alrededor.
pub(super) struct Running {
    obs: &'static Obs,
    pub output: Output,
    pub signals: Receiver<Signal>,
    context: *mut Context,
    pub stopping: bool,
    pub encoders: Rc<Encoders>,
    _service: Option<Service>,
}

impl Running {
    /// Intenta arrancar. Si falla devuelve el motivo que da libobs.
    pub fn start(
        obs: &'static Obs,
        output: Output,
        encoders: Rc<Encoders>,
        service: Option<Service>,
    ) -> Result<Self, String> {
        let (sender, signals) = crossbeam_channel::unbounded();
        let context = Box::into_raw(Box::new(Context { obs, sender }));
        // SAFETY: todos los punteros son válidos y sus dueños pasan a `Running`,
        // que retira las señales antes de liberar el contexto.
        let running = unsafe {
            let handler = (obs.obs_output_get_signal_handler)(output.ptr());
            for (name, callback) in SIGNALS {
                (obs.signal_handler_connect)(handler, name.as_ptr(), callback, context.cast());
            }
            (obs.obs_output_set_video_encoder)(output.ptr(), encoders.video.ptr());
            (obs.obs_output_set_audio_encoder)(output.ptr(), encoders.audio.ptr(), 0);
            if let Some(service) = &service {
                (obs.obs_output_set_service)(output.ptr(), service.ptr());
                (obs.obs_output_set_reconnect_settings)(output.ptr(), 20, 2);
            }
            Self { obs, output, signals, context, stopping: false, encoders, _service: service }
        };
        // SAFETY: salida válida y configurada.
        if unsafe { (obs.obs_output_start)(running.output.ptr()) } {
            return Ok(running);
        }
        let reason = [running.output.last_error(), running.encoders.video.last_error()]
            .into_iter()
            .find(|e| !e.is_empty())
            .unwrap_or_else(|| "el motor no dio más detalles (mira el registro).".into());
        Err(reason)
    }

    pub fn stop(&mut self) {
        self.stopping = true;
        // SAFETY: salida válida.
        unsafe { (self.obs.obs_output_stop)(self.output.ptr()) }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // SAFETY: tras retirar las señales (que espera a las que estén en curso)
        // nadie más usa el contexto.
        unsafe {
            if (self.obs.obs_output_active)(self.output.ptr()) {
                (self.obs.obs_output_force_stop)(self.output.ptr());
            }
            let handler = (self.obs.obs_output_get_signal_handler)(self.output.ptr());
            for (name, callback) in SIGNALS {
                (self.obs.signal_handler_disconnect)(handler, name.as_ptr(), callback, self.context.cast());
            }
            drop(Box::from_raw(self.context));
        }
    }
}

/// Códigos de `obs-defs.h`, en palabras.
pub(super) fn describe(output: &OutputId, code: i64) -> Option<&'static str> {
    Some(match (code, output) {
        (0, _) => return None,
        (-1, OutputId::Stream(_)) => "La dirección del servidor no es válida.",
        (-1, OutputId::Recording) => "No se puede escribir en la ruta de grabación.",
        (-2, _) => "No se pudo conectar con el servidor.",
        (-3, _) => "El servidor rechazó la emisión. Revisa la clave y que el canal esté habilitado.",
        (-5, _) => "Se perdió la conexión con el servidor.",
        (-6, _) => "El formato no es compatible con esta salida.",
        (-7, _) => "No queda espacio en el disco.",
        (-8, _) => "Falló el codificador de vídeo.",
        (-9, _) => "El destino no admite HDR.",
        _ => "La salida se detuvo por un error.",
    })
}
