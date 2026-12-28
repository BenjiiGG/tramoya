//! Enlaces mínimos a libobs, cargados en tiempo de ejecución.
//!
//! No se enlaza al compilar por dos motivos: la aplicación puede abrirse y
//! explicar qué falta si el motor no está instalado, y el proyecto se compila y
//! se prueba en máquinas sin OBS. Las firmas están copiadas a mano de las
//! cabeceras de OBS 33.0.3 (`libobs/obs.h`, `graphics/graphics.h`,
//! `obs-audio-controls.h`…); al subir de versión mayor hay que repasarlas.

#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_int, c_longlong, c_void};
use std::path::{Path, PathBuf};

use libloading::Library;

/// Versiones mayores de la API cuyas firmas se han comprobado.
pub const SUPPORTED_MAJOR: std::ops::RangeInclusive<u32> = 32..=33;

macro_rules! opaque {
    ($($name:ident),* $(,)?) => {$(
        #[repr(C)]
        pub struct $name { _private: [u8; 0], _marker: std::marker::PhantomData<(*mut u8, std::marker::PhantomPinned)> }
    )*};
}
opaque!(
    obs_source_t,
    obs_scene_t,
    obs_sceneitem_t,
    obs_canvas_t,
    obs_data_t,
    obs_properties_t,
    obs_property_t,
    obs_output_t,
    obs_encoder_t,
    obs_service_t,
    obs_module_t,
    obs_volmeter_t,
    signal_handler_t,
    calldata_t,
    video_t,
    audio_t,
    gs_texrender_t,
    gs_stagesurf_t,
    gs_texture_t,
    obs_display_t
);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct vec2 {
    pub x: f32,
    pub y: f32,
}

/// En C es una unión con `__m128`: exige alineación de 16 bytes.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct vec4 {
    pub ptr: [f32; 4],
}

#[cfg(windows)]
#[repr(C)]
pub struct gs_window {
    pub hwnd: *mut c_void,
}

#[cfg(not(windows))]
#[repr(C)]
pub struct gs_window {
    pub id: u32,
    pub display: *mut c_void,
}

impl gs_window {
    #[cfg(windows)]
    pub fn from_handle(handle: isize) -> Self {
        Self { hwnd: handle as *mut c_void }
    }

    #[cfg(not(windows))]
    pub fn from_handle(handle: isize) -> Self {
        Self { id: handle as u32, display: std::ptr::null_mut() }
    }
}

#[repr(C)]
pub struct gs_init_data {
    pub window: gs_window,
    pub cx: u32,
    pub cy: u32,
    pub num_backbuffers: u32,
    pub format: c_int,
    pub zsformat: c_int,
    pub adapter: u32,
}

#[repr(C)]
pub struct obs_sceneitem_crop {
    pub left: c_int,
    pub top: c_int,
    pub right: c_int,
    pub bottom: c_int,
}

#[repr(C)]
pub struct obs_video_info {
    pub graphics_module: *const c_char,
    pub fps_num: u32,
    pub fps_den: u32,
    pub base_width: u32,
    pub base_height: u32,
    pub output_width: u32,
    pub output_height: u32,
    pub output_format: c_int,
    pub adapter: u32,
    pub gpu_conversion: bool,
    pub colorspace: c_int,
    pub range: c_int,
    pub scale_type: c_int,
}

/// Descripción de un servicio de emisión. `obs_register_service_s` recibe el
/// tamaño, así que los campos posteriores a `can_try_to_connect` no hacen falta.
#[repr(C)]
pub struct obs_service_info {
    pub id: *const c_char,
    pub get_name: Option<unsafe extern "C" fn(type_data: *mut c_void) -> *const c_char>,
    pub create: Option<unsafe extern "C" fn(settings: *mut obs_data_t, service: *mut obs_service_t) -> *mut c_void>,
    pub destroy: Option<unsafe extern "C" fn(data: *mut c_void)>,
    pub activate: Option<unsafe extern "C" fn(data: *mut c_void, settings: *mut obs_data_t)>,
    pub deactivate: Option<unsafe extern "C" fn(data: *mut c_void)>,
    pub update: Option<unsafe extern "C" fn(data: *mut c_void, settings: *mut obs_data_t)>,
    pub get_defaults: Option<unsafe extern "C" fn(settings: *mut obs_data_t)>,
    pub get_properties: Option<unsafe extern "C" fn(data: *mut c_void) -> *mut obs_properties_t>,
    pub initialize: Option<unsafe extern "C" fn(data: *mut c_void, output: *mut obs_output_t) -> bool>,
    pub get_url: Option<unsafe extern "C" fn(data: *mut c_void) -> *const c_char>,
    pub get_key: Option<unsafe extern "C" fn(data: *mut c_void) -> *const c_char>,
    pub get_username: Option<unsafe extern "C" fn(data: *mut c_void) -> *const c_char>,
    pub get_password: Option<unsafe extern "C" fn(data: *mut c_void) -> *const c_char>,
    pub deprecated_1: Option<unsafe extern "C" fn() -> bool>,
    pub apply_encoder_settings:
        Option<unsafe extern "C" fn(data: *mut c_void, video: *mut obs_data_t, audio: *mut obs_data_t)>,
    pub type_data: *mut c_void,
    pub free_type_data: Option<unsafe extern "C" fn(type_data: *mut c_void)>,
    pub get_output_type: Option<unsafe extern "C" fn(data: *mut c_void) -> *const c_char>,
    pub get_supported_resolutions: Option<unsafe extern "C" fn(data: *mut c_void, out: *mut c_void, count: *mut usize)>,
    pub get_max_fps: Option<unsafe extern "C" fn(data: *mut c_void, fps: *mut c_int)>,
    pub get_max_bitrate: Option<unsafe extern "C" fn(data: *mut c_void, video: *mut c_int, audio: *mut c_int)>,
    pub get_supported_video_codecs: Option<unsafe extern "C" fn(data: *mut c_void) -> *const *const c_char>,
    pub get_protocol: Option<unsafe extern "C" fn(data: *mut c_void) -> *const c_char>,
    pub get_supported_audio_codecs: Option<unsafe extern "C" fn(data: *mut c_void) -> *const *const c_char>,
    pub get_connect_info: Option<unsafe extern "C" fn(data: *mut c_void, kind: u32) -> *const c_char>,
    pub can_try_to_connect: Option<unsafe extern "C" fn(data: *mut c_void) -> bool>,
}

pub const CONNECT_INFO_SERVER_URL: u32 = 0;
pub const CONNECT_INFO_STREAM_KEY: u32 = 2;

#[repr(C)]
pub struct obs_audio_info {
    pub samples_per_sec: u32,
    pub speakers: c_int,
}

pub const VIDEO_FORMAT_NV12: c_int = 2;
pub const VIDEO_CS_709: c_int = 2;
pub const VIDEO_RANGE_PARTIAL: c_int = 1;
pub const OBS_SCALE_BICUBIC: c_int = 2;
pub const SPEAKERS_STEREO: c_int = 2;

pub const OBS_VIDEO_SUCCESS: c_int = 0;
pub const OBS_VIDEO_NOT_SUPPORTED: c_int = -2;
pub const OBS_VIDEO_MODULE_NOT_FOUND: c_int = -5;
pub const MODULE_SUCCESS: c_int = 0;

/// `enum obs_canvas_flags`: sus fuentes están activas mientras se ven, no se
/// guarda y no aporta audio (el mezclador va por el lienzo principal).
pub const OBS_CANVAS_DEVICE: u32 = 1 << 1 | 1 << 4;
pub const OBS_BOUNDS_STRETCH: c_int = 1;
pub const OBS_BOUNDS_SCALE_INNER: c_int = 2;
pub const OBS_BOUNDS_SCALE_OUTER: c_int = 3;
pub const OBS_BOUNDS_MAX_ONLY: c_int = 6;

pub const OBS_ALIGN_CENTER: u32 = 0;
pub const OBS_ALIGN_LEFT: u32 = 1;
pub const OBS_ALIGN_TOP: u32 = 1 << 2;

pub const OBS_PROPERTY_LIST: c_int = 6;
pub const OBS_PROPERTY_BUTTON: c_int = 8;
pub const OBS_COMBO_FORMAT_INT: c_int = 1;
pub const OBS_COMBO_FORMAT_STRING: c_int = 3;

pub const OBS_FADER_LOG: c_int = 2;
pub const MAX_AUDIO_CHANNELS: usize = 8;

pub const GS_RGBA: c_int = 3;
pub const GS_BGRA: c_int = 5;
pub const GS_ZS_NONE: c_int = 0;
pub const GS_CS_SRGB: c_int = 0;
pub const GS_CLEAR_COLOR: u32 = 1;
pub const GS_BLEND_ZERO: c_int = 0;
pub const GS_BLEND_ONE: c_int = 1;

pub const OBS_NIX_PLATFORM_X11_EGL: c_int = 1;
pub const OBS_NIX_PLATFORM_WAYLAND: c_int = 2;

pub const LOG_WARNING: c_int = 200;
pub const LOG_INFO: c_int = 300;

/// `va_list` tal como llega a una función: en las ABI admitidas (Windows x64,
/// SysV x86-64 y AArch64 de Linux) se pasa como un puntero.
pub type va_list = *mut c_void;
pub type log_handler_t = unsafe extern "C" fn(c_int, *const c_char, va_list, *mut c_void);
pub type signal_callback_t = unsafe extern "C" fn(*mut c_void, *mut calldata_t);
pub type rendered_callback_t = unsafe extern "C" fn(*mut c_void);
pub type display_draw_t = unsafe extern "C" fn(param: *mut c_void, cx: u32, cy: u32);
pub type volmeter_callback_t = unsafe extern "C" fn(
    *mut c_void,
    *const [f32; MAX_AUDIO_CHANNELS],
    *const [f32; MAX_AUDIO_CHANNELS],
    *const [f32; MAX_AUDIO_CHANNELS],
);
pub type obs_task_t = unsafe extern "C" fn(*mut c_void);
pub type tick_callback_t = unsafe extern "C" fn(param: *mut c_void, seconds: f32);
/// Se ejecuta en el hilo gráfico al acabar el fotograma.
pub const OBS_TASK_GRAPHICS: c_int = 1;
pub type task_handler_t = unsafe extern "C" fn(obs_task_t, *mut c_void, bool);

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("No se encontró el motor multimedia (libobs). Se buscó en: {}", .0.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "))]
    NotFound(Vec<PathBuf>),
    #[error("No se pudo cargar {path}: {message}")]
    Load { path: PathBuf, message: String },
    #[error("El motor instalado no tiene la función {0}: no es una versión compatible de libobs.")]
    MissingSymbol(&'static str),
    #[error("libobs {found} no es compatible. Se necesita una versión entre la 32 y la 33.")]
    Version { found: String },
}

macro_rules! functions {
    (
        $(fn $name:ident($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)?;)*
        #[cfg(target_os = "linux")]
        linux { $(fn $lname:ident($($larg:ident: $lty:ty),* $(,)?) $(-> $lret:ty)?;)* }
    ) => {
        /// Tabla de funciones de libobs. Vive tanto como el proceso.
        pub struct Obs {
            $(pub $name: unsafe extern "C" fn($($ty),*) $(-> $ret)?,)*
            $(#[cfg(target_os = "linux")] pub $lname: unsafe extern "C" fn($($lty),*) $(-> $lret)?,)*
            _library: Library,
        }

        impl Obs {
            fn from_library(library: Library) -> Result<Self, LoadError> {
                // SAFETY: los tipos coinciden con las cabeceras de la versión
                // comprobada en `load`, y la biblioteca se guarda en la tabla.
                unsafe {
                    Ok(Self {
                        $($name: *library
                            .get(concat!(stringify!($name), "\0").as_bytes())
                            .map_err(|_| LoadError::MissingSymbol(stringify!($name)))?,)*
                        $(#[cfg(target_os = "linux")] $lname: *library
                            .get(concat!(stringify!($lname), "\0").as_bytes())
                            .map_err(|_| LoadError::MissingSymbol(stringify!($lname)))?,)*
                        _library: library,
                    })
                }
            }
        }
    };
}

functions! {
    // Arranque
    fn obs_startup(locale: *const c_char, module_config_path: *const c_char, store: *mut c_void) -> bool;
    fn obs_shutdown();
    fn obs_get_version() -> u32;
    fn obs_get_version_string() -> *const c_char;
    fn obs_add_data_path(path: *const c_char);
    fn obs_reset_video(ovi: *mut obs_video_info) -> c_int;
    fn obs_reset_audio(oai: *const obs_audio_info) -> bool;
    fn obs_open_module(module: *mut *mut obs_module_t, path: *const c_char, data_path: *const c_char) -> c_int;
    fn obs_init_module(module: *mut obs_module_t) -> bool;
    fn obs_post_load_modules();
    fn obs_set_ui_task_handler(handler: task_handler_t);
    fn obs_set_private_data(settings: *mut obs_data_t);
    fn obs_wait_for_destroy_queue() -> bool;
    fn base_set_log_handler(handler: log_handler_t, param: *mut c_void);
    fn obs_get_video() -> *mut video_t;
    fn obs_get_audio() -> *mut audio_t;
    fn obs_get_active_fps() -> f64;
    fn obs_get_total_frames() -> u32;
    fn obs_get_lagged_frames() -> u32;
    fn obs_get_video_frame_time() -> u64;
    fn obs_get_frame_interval_ns() -> u64;
    fn os_gettime_ns() -> u64;
    fn obs_add_tick_callback(callback: tick_callback_t, param: *mut c_void);
    fn obs_remove_tick_callback(callback: tick_callback_t, param: *mut c_void);
    fn obs_queue_task(kind: c_int, task: obs_task_t, param: *mut c_void, wait: bool);
    fn video_output_get_total_frames(video: *const video_t) -> u32;
    fn video_output_get_skipped_frames(video: *const video_t) -> u32;
    // Catálogo
    fn obs_enum_input_types(idx: usize, id: *mut *const c_char) -> bool;
    fn obs_enum_encoder_types(idx: usize, id: *mut *const c_char) -> bool;
    fn obs_enum_output_types(idx: usize, id: *mut *const c_char) -> bool;
    fn obs_get_latest_input_type_id(unversioned_id: *const c_char) -> *const c_char;
    // Datos y propiedades
    fn obs_data_create_from_json(json: *const c_char) -> *mut obs_data_t;
    fn obs_data_get_json(data: *mut obs_data_t) -> *const c_char;
    fn obs_data_release(data: *mut obs_data_t);
    fn obs_properties_destroy(props: *mut obs_properties_t);
    fn obs_properties_get(props: *mut obs_properties_t, name: *const c_char) -> *mut obs_property_t;
    fn obs_property_get_type(p: *mut obs_property_t) -> c_int;
    fn obs_property_button_clicked(p: *mut obs_property_t, obj: *mut c_void) -> bool;
    fn obs_property_list_format(p: *mut obs_property_t) -> c_int;
    fn obs_property_list_item_count(p: *mut obs_property_t) -> usize;
    fn obs_property_list_item_disabled(p: *mut obs_property_t, idx: usize) -> bool;
    fn obs_property_list_item_name(p: *mut obs_property_t, idx: usize) -> *const c_char;
    fn obs_property_list_item_string(p: *mut obs_property_t, idx: usize) -> *const c_char;
    fn obs_property_list_item_int(p: *mut obs_property_t, idx: usize) -> c_longlong;
    // Fuentes
    fn obs_source_create(id: *const c_char, name: *const c_char, settings: *mut obs_data_t, hotkeys: *mut obs_data_t) -> *mut obs_source_t;
    fn obs_source_create_private(id: *const c_char, name: *const c_char, settings: *mut obs_data_t) -> *mut obs_source_t;
    fn obs_source_release(source: *mut obs_source_t);
    fn obs_source_remove(source: *mut obs_source_t);
    fn obs_source_update(source: *mut obs_source_t, settings: *mut obs_data_t);
    fn obs_source_get_settings(source: *const obs_source_t) -> *mut obs_data_t;
    fn obs_source_properties(source: *const obs_source_t) -> *mut obs_properties_t;
    fn obs_source_get_width(source: *mut obs_source_t) -> u32;
    fn obs_source_get_height(source: *mut obs_source_t) -> u32;
    fn obs_source_video_render(source: *mut obs_source_t);
    fn obs_source_inc_showing(source: *mut obs_source_t);
    fn obs_source_dec_showing(source: *mut obs_source_t);
    fn obs_source_set_volume(source: *mut obs_source_t, volume: f32);
    fn obs_source_set_muted(source: *mut obs_source_t, muted: bool);
    fn obs_set_output_source(channel: u32, source: *mut obs_source_t);
    // Lienzos además del principal
    fn obs_canvas_create_private(name: *const c_char, ovi: *mut obs_video_info, flags: u32) -> *mut obs_canvas_t;
    fn obs_canvas_release(canvas: *mut obs_canvas_t);
    fn obs_canvas_reset_video(canvas: *mut obs_canvas_t, ovi: *mut obs_video_info) -> bool;
    fn obs_canvas_get_video(canvas: *const obs_canvas_t) -> *mut video_t;
    fn obs_canvas_set_channel(canvas: *mut obs_canvas_t, channel: u32, source: *mut obs_source_t);
    fn obs_render_canvas_texture(canvas: *mut obs_canvas_t);
    // Escenas
    fn obs_scene_create(name: *const c_char) -> *mut obs_scene_t;
    fn obs_scene_release(scene: *mut obs_scene_t);
    fn obs_scene_get_source(scene: *const obs_scene_t) -> *mut obs_source_t;
    fn obs_scene_add(scene: *mut obs_scene_t, source: *mut obs_source_t) -> *mut obs_sceneitem_t;
    fn obs_scene_reorder_items(scene: *mut obs_scene_t, order: *const *mut obs_sceneitem_t, size: usize) -> bool;
    fn obs_sceneitem_remove(item: *mut obs_sceneitem_t);
    fn obs_sceneitem_set_visible(item: *mut obs_sceneitem_t, visible: bool) -> bool;
    fn obs_sceneitem_set_pos(item: *mut obs_sceneitem_t, pos: *const vec2);
    fn obs_sceneitem_set_alignment(item: *mut obs_sceneitem_t, alignment: u32);
    fn obs_sceneitem_set_bounds_type(item: *mut obs_sceneitem_t, kind: c_int);
    fn obs_sceneitem_set_bounds_alignment(item: *mut obs_sceneitem_t, alignment: u32);
    fn obs_sceneitem_set_bounds_crop(item: *mut obs_sceneitem_t, crop: bool);
    fn obs_sceneitem_set_bounds(item: *mut obs_sceneitem_t, bounds: *const vec2);
    fn obs_sceneitem_set_crop(item: *mut obs_sceneitem_t, crop: *const obs_sceneitem_crop);
    fn obs_sceneitem_set_scale_filter(item: *mut obs_sceneitem_t, filter: c_int);
    fn obs_sceneitem_defer_update_begin(item: *mut obs_sceneitem_t);
    fn obs_sceneitem_defer_update_end(item: *mut obs_sceneitem_t);
    // Audio
    fn obs_volmeter_create(kind: c_int) -> *mut obs_volmeter_t;
    fn obs_volmeter_destroy(meter: *mut obs_volmeter_t);
    fn obs_volmeter_attach_source(meter: *mut obs_volmeter_t, source: *mut obs_source_t) -> bool;
    fn obs_volmeter_detach_source(meter: *mut obs_volmeter_t);
    fn obs_volmeter_add_callback(meter: *mut obs_volmeter_t, callback: volmeter_callback_t, param: *mut c_void);
    fn obs_volmeter_remove_callback(meter: *mut obs_volmeter_t, callback: volmeter_callback_t, param: *mut c_void);
    fn obs_db_to_mul(db: f32) -> f32;
    // Codificadores, servicios y salidas
    fn obs_video_encoder_create(id: *const c_char, name: *const c_char, settings: *mut obs_data_t, hotkeys: *mut obs_data_t) -> *mut obs_encoder_t;
    fn obs_audio_encoder_create(id: *const c_char, name: *const c_char, settings: *mut obs_data_t, mixer: usize, hotkeys: *mut obs_data_t) -> *mut obs_encoder_t;
    fn obs_encoder_release(encoder: *mut obs_encoder_t);
    fn obs_encoder_set_video(encoder: *mut obs_encoder_t, video: *mut video_t);
    fn obs_encoder_set_audio(encoder: *mut obs_encoder_t, audio: *mut audio_t);
    fn obs_encoder_get_last_error(encoder: *mut obs_encoder_t) -> *const c_char;
    fn obs_service_create(id: *const c_char, name: *const c_char, settings: *mut obs_data_t, hotkeys: *mut obs_data_t) -> *mut obs_service_t;
    fn obs_register_service_s(info: *const obs_service_info, size: usize);
    fn obs_service_release(service: *mut obs_service_t);
    fn obs_output_create(id: *const c_char, name: *const c_char, settings: *mut obs_data_t, hotkeys: *mut obs_data_t) -> *mut obs_output_t;
    fn obs_output_release(output: *mut obs_output_t);
    fn obs_output_start(output: *mut obs_output_t) -> bool;
    fn obs_output_stop(output: *mut obs_output_t);
    fn obs_output_force_stop(output: *mut obs_output_t);
    fn obs_output_active(output: *const obs_output_t) -> bool;
    fn obs_output_reconnecting(output: *const obs_output_t) -> bool;
    fn obs_output_set_video_encoder(output: *mut obs_output_t, encoder: *mut obs_encoder_t);
    fn obs_output_set_audio_encoder(output: *mut obs_output_t, encoder: *mut obs_encoder_t, idx: usize);
    fn obs_output_set_service(output: *mut obs_output_t, service: *mut obs_service_t);
    fn obs_output_set_reconnect_settings(output: *mut obs_output_t, retry_count: c_int, retry_sec: c_int);
    fn obs_output_get_last_error(output: *mut obs_output_t) -> *const c_char;
    fn obs_output_get_total_bytes(output: *const obs_output_t) -> u64;
    fn obs_output_get_frames_dropped(output: *const obs_output_t) -> c_int;
    fn obs_output_get_total_frames(output: *const obs_output_t) -> c_int;
    fn obs_output_get_congestion(output: *mut obs_output_t) -> f32;
    fn obs_output_get_signal_handler(output: *const obs_output_t) -> *mut signal_handler_t;
    fn signal_handler_connect(handler: *mut signal_handler_t, signal: *const c_char, callback: signal_callback_t, data: *mut c_void);
    fn signal_handler_disconnect(handler: *mut signal_handler_t, signal: *const c_char, callback: signal_callback_t, data: *mut c_void);
    fn calldata_get_data(data: *const calldata_t, name: *const c_char, out: *mut c_void, size: usize) -> bool;
    // Gráficos
    fn obs_enter_graphics();
    fn obs_leave_graphics();
    fn obs_add_main_rendered_callback(callback: rendered_callback_t, param: *mut c_void);
    fn obs_remove_main_rendered_callback(callback: rendered_callback_t, param: *mut c_void);
    fn obs_render_main_texture();
    fn obs_display_create(data: *const gs_init_data, background: u32) -> *mut obs_display_t;
    fn obs_display_destroy(display: *mut obs_display_t);
    fn obs_display_resize(display: *mut obs_display_t, cx: u32, cy: u32);
    fn obs_display_set_enabled(display: *mut obs_display_t, enable: bool);
    fn obs_display_add_draw_callback(display: *mut obs_display_t, draw: display_draw_t, param: *mut c_void);
    fn gs_get_device_name() -> *const c_char;
    fn gs_texrender_create(format: c_int, zsformat: c_int) -> *mut gs_texrender_t;
    fn gs_texrender_destroy(texrender: *mut gs_texrender_t);
    fn gs_texrender_begin_with_color_space(texrender: *mut gs_texrender_t, cx: u32, cy: u32, space: c_int) -> bool;
    fn gs_texrender_end(texrender: *mut gs_texrender_t);
    fn gs_texrender_reset(texrender: *mut gs_texrender_t);
    fn gs_texrender_get_texture(texrender: *const gs_texrender_t) -> *mut gs_texture_t;
    fn gs_stagesurface_create(width: u32, height: u32, format: c_int) -> *mut gs_stagesurf_t;
    fn gs_stagesurface_destroy(surface: *mut gs_stagesurf_t);
    fn gs_stagesurface_map(surface: *mut gs_stagesurf_t, data: *mut *mut u8, linesize: *mut u32) -> bool;
    fn gs_stagesurface_unmap(surface: *mut gs_stagesurf_t);
    fn gs_stage_texture(dst: *mut gs_stagesurf_t, src: *mut gs_texture_t);
    fn gs_clear(flags: u32, color: *const vec4, depth: f32, stencil: u8);
    fn gs_ortho(left: f32, right: f32, top: f32, bottom: f32, znear: f32, zfar: f32);
    fn gs_blend_state_push();
    fn gs_blend_state_pop();
    fn gs_blend_function(src: c_int, dest: c_int);

    #[cfg(target_os = "linux")]
    linux {
        fn obs_set_nix_platform(platform: c_int);
        fn obs_set_nix_platform_display(display: *mut c_void);
    }
}

impl Obs {
    /// Carga libobs desde la primera ruta que exista.
    ///
    /// # Safety
    /// Ejecuta el código de inicialización de la biblioteca: las rutas deben
    /// apuntar a una copia de libobs de confianza.
    pub unsafe fn load(candidates: &[PathBuf]) -> Result<Self, LoadError> {
        let path = candidates.iter().find(|p| p.is_file()).ok_or_else(|| LoadError::NotFound(candidates.to_vec()))?;
        // SAFETY: lo garantiza quien llama.
        let library =
            unsafe { open(path) }.map_err(|e| LoadError::Load { path: path.clone(), message: e.to_string() })?;
        let version: u32 = {
            // SAFETY: `obs_get_version` tiene esta firma en todas las versiones.
            let get = unsafe { library.get::<unsafe extern "C" fn() -> u32>(b"obs_get_version\0") }
                .map_err(|_| LoadError::MissingSymbol("obs_get_version"))?;
            // SAFETY: función pura, sin estado previo.
            unsafe { get() }
        };
        let (major, minor, patch) = (version >> 24, (version >> 16) & 0xff, version & 0xffff);
        if !SUPPORTED_MAJOR.contains(&major) {
            return Err(LoadError::Version { found: format!("{major}.{minor}.{patch}") });
        }
        Self::from_library(library)
    }
}

/// En Windows las DLL vecinas (FFmpeg, w32-pthreads…) se resuelven desde la
/// carpeta de `obs.dll`, sin pasar por el directorio actual ni por `PATH`.
#[cfg(windows)]
unsafe fn open(path: &Path) -> Result<Library, libloading::Error> {
    use libloading::os::windows::{LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, Library as Win};
    // SAFETY: la misma condición que `Obs::load`.
    unsafe {
        Win::load_with_flags(path, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS).map(Into::into)
    }
}

/// Los plugins esperan encontrar los símbolos de libobs ya cargados.
#[cfg(unix)]
unsafe fn open(path: &Path) -> Result<Library, libloading::Error> {
    use libloading::os::unix::{Library as Unix, RTLD_GLOBAL, RTLD_NOW};
    // SAFETY: la misma condición que `Obs::load`.
    unsafe { Unix::open(Some(path), RTLD_NOW | RTLD_GLOBAL).map(Into::into) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_headers() {
        // Tamaños calculados a partir de `obs.h` y `vec4.h` en 64 bits.
        assert_eq!(std::mem::size_of::<obs_video_info>(), 56);
        assert_eq!(std::mem::offset_of!(obs_video_info, colorspace), 44);
        assert_eq!(std::mem::align_of::<vec4>(), 16);
        assert_eq!(std::mem::size_of::<obs_sceneitem_crop>(), 16);
        // 27 punteros, contados en `obs-service.h`.
        assert_eq!(std::mem::size_of::<obs_service_info>(), 27 * 8);
        assert_eq!(std::mem::offset_of!(obs_service_info, get_protocol), 23 * 8);
    }

    #[test]
    fn a_missing_engine_says_where_it_looked() {
        // SAFETY: la ruta no existe, así que no se carga nada.
        let error = unsafe { Obs::load(&[PathBuf::from("/no/existe/obs.dll")]) }.err().unwrap();
        assert!(error.to_string().contains("/no/existe/obs.dll"));
    }
}
