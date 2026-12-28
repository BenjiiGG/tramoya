//! Servicio de emisión propio: solo una dirección y una clave.
//!
//! El módulo `rtmp-services` de OBS haría lo mismo, pero al cargarse descarga su
//! catálogo de plataformas. Sin él, Tramoya no se conecta a ningún sitio hasta
//! que alguien empieza a emitir.

use std::ffi::{CString, c_char, c_void};

use tramoya_obs_sys::{self as sys, Obs, obs_data_t, obs_output_t, obs_service_info, obs_service_t};

use super::handles::Service;
use super::runtime::cstr;

const ID: &std::ffi::CStr = c"tramoya_rtmp";

struct Destination {
    server: CString,
    key: CString,
}

/// Lo que recogerá la próxima llamada a `create`, que ocurre dentro de
/// `obs_service_create`. Así la clave no pasa por los ajustes de libobs, que los
/// módulos pueden leer y escribir en el registro.
static NEXT: parking_lot::Mutex<Option<Destination>> = parking_lot::Mutex::new(None);

pub(super) fn register(obs: &Obs) {
    let info = obs_service_info {
        id: ID.as_ptr(),
        get_name: Some(name),
        create: Some(create),
        destroy: Some(destroy),
        activate: None,
        deactivate: None,
        update: None,
        get_defaults: None,
        get_properties: None,
        initialize: Some(initialize),
        get_url: Some(url),
        get_key: Some(key),
        get_username: None,
        get_password: None,
        deprecated_1: None,
        apply_encoder_settings: None,
        type_data: std::ptr::null_mut(),
        free_type_data: None,
        get_output_type: None,
        get_supported_resolutions: None,
        get_max_fps: None,
        get_max_bitrate: None,
        get_supported_video_codecs: None,
        get_protocol: Some(protocol),
        get_supported_audio_codecs: None,
        get_connect_info: Some(connect_info),
        can_try_to_connect: Some(ready),
    };
    // SAFETY: libobs copia la estructura; el id es estático y las funciones
    // existen mientras dure el proceso.
    unsafe { (obs.obs_register_service_s)(&info, std::mem::size_of::<obs_service_info>()) };
}

pub(super) fn new(obs: &'static Obs, server: &str, key: &str) -> Option<Service> {
    *NEXT.lock() = Some(Destination { server: cstr(server), key: cstr(key) });
    // SAFETY: cadenas estáticas; sin ajustes ni atajos.
    unsafe {
        let service =
            (obs.obs_service_create)(ID.as_ptr(), c"destino".as_ptr(), std::ptr::null_mut(), std::ptr::null_mut());
        Service::from_raw(obs, service)
    }
}

unsafe extern "C" fn name(_: *mut c_void) -> *const c_char {
    c"RTMP".as_ptr()
}

unsafe extern "C" fn create(_: *mut obs_data_t, _: *mut obs_service_t) -> *mut c_void {
    match NEXT.lock().take() {
        Some(destination) => Box::into_raw(Box::new(destination)).cast(),
        None => std::ptr::null_mut(),
    }
}

unsafe extern "C" fn destroy(data: *mut c_void) {
    if !data.is_null() {
        // SAFETY: lo creó `create` y libobs lo destruye una sola vez.
        drop(unsafe { Box::from_raw(data.cast::<Destination>()) });
    }
}

fn destination<'a>(data: *mut c_void) -> Option<&'a Destination> {
    // SAFETY: `data` es lo que devolvió `create` y vive hasta `destroy`.
    unsafe { data.cast::<Destination>().as_ref() }
}

unsafe extern "C" fn initialize(data: *mut c_void, _: *mut obs_output_t) -> bool {
    destination(data).is_some()
}

unsafe extern "C" fn url(data: *mut c_void) -> *const c_char {
    destination(data).map_or(std::ptr::null(), |d| d.server.as_ptr())
}

unsafe extern "C" fn key(data: *mut c_void) -> *const c_char {
    destination(data).map_or(std::ptr::null(), |d| d.key.as_ptr())
}

unsafe extern "C" fn protocol(data: *mut c_void) -> *const c_char {
    let encrypted = destination(data).is_some_and(|d| d.server.as_bytes().starts_with(b"rtmps://"));
    if encrypted { c"RTMPS".as_ptr() } else { c"RTMP".as_ptr() }
}

unsafe extern "C" fn connect_info(data: *mut c_void, kind: u32) -> *const c_char {
    // SAFETY: mismas condiciones que las funciones a las que delega.
    unsafe {
        match kind {
            sys::CONNECT_INFO_SERVER_URL => url(data),
            sys::CONNECT_INFO_STREAM_KEY => key(data),
            _ => std::ptr::null(),
        }
    }
}

unsafe extern "C" fn ready(data: *mut c_void) -> bool {
    destination(data).is_some_and(|d| !d.server.is_empty())
}
