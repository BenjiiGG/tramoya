//! Localización, arranque y registro de libobs.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};

use parking_lot::RwLock;
use tramoya_obs_sys as sys;
use tramoya_obs_sys::Obs;

use super::handles::Data;
use super::service;
use crate::EngineError;

/// Carpeta alternativa del motor, para desarrollo.
pub const ENGINE_DIR_ENV: &str = "TRAMOYA_ENGINE_DIR";

/// Solo se cargan estos: menos código ajeno en marcha y arranque más corto.
#[cfg(windows)]
const MODULES: &[&str] = &[
    "image-source",
    "obs-browser",
    "obs-ffmpeg",
    "obs-nvenc",
    "obs-outputs",
    "obs-qsv11",
    "obs-text",
    "obs-x264",
    "win-capture",
    "win-dshow",
    "win-wasapi",
];
#[cfg(not(windows))]
const MODULES: &[&str] = &[
    "image-source",
    "obs-browser",
    "obs-ffmpeg",
    "obs-nvenc",
    "obs-outputs",
    "obs-x264",
    "text-freetype2",
    "linux-capture",
    "linux-pipewire",
    "linux-pulseaudio",
    "linux-v4l2",
];

static SECRETS: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Texto que nunca debe llegar al registro, aunque lo escriba un plugin.
pub fn redact_in_logs(secret: &str) {
    let mut secrets = SECRETS.write();
    if secret.len() >= 4 && !secrets.iter().any(|s| s == secret) {
        secrets.push(secret.to_owned());
    }
}

pub(super) fn cstr(text: &str) -> CString {
    CString::new(text.replace('\0', "")).expect("sin ceros interiores")
}

pub(super) fn path_cstr(path: &Path) -> CString {
    // libobs trabaja en UTF-8 con barras normales en todas las plataformas.
    cstr(&path.to_string_lossy().replace('\\', "/"))
}

/// # Safety
/// `ptr` debe ser nulo o apuntar a una cadena C válida.
pub(super) unsafe fn string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
}

#[cfg_attr(windows, link(name = "legacy_stdio_definitions"))]
unsafe extern "C" {
    fn vsnprintf(buffer: *mut c_char, size: usize, format: *const c_char, args: sys::va_list) -> c_int;
}

unsafe extern "C" fn log_handler(level: c_int, format: *const c_char, args: sys::va_list, _: *mut c_void) {
    let mut buffer = [0u8; 4096];
    // SAFETY: `format` y `args` vienen emparejados de libobs y el tamaño es el real.
    let written = unsafe { vsnprintf(buffer.as_mut_ptr().cast(), buffer.len(), format, args) };
    if written < 0 {
        return;
    }
    let text = CStr::from_bytes_until_nul(&buffer).map(CStr::to_string_lossy).unwrap_or_default();
    let mut text = text.trim_end().to_owned();
    for secret in &*SECRETS.read() {
        text = text.replace(secret.as_str(), "[oculto]");
    }
    let level = match level {
        i32::MIN..200 => log::Level::Error,
        sys::LOG_WARNING..300 => log::Level::Warn,
        sys::LOG_INFO..400 => log::Level::Info,
        _ => log::Level::Debug,
    };
    log::log!(target: "libobs", level, "{text}");
}

/// Los plugins piden a veces ejecutar algo «en el hilo de la interfaz»; aquí no
/// hay ninguno propio del motor, así que se ejecuta en el momento.
unsafe extern "C" fn run_task(task: sys::obs_task_t, param: *mut c_void, _wait: bool) {
    // SAFETY: tarea y parámetro vienen emparejados de libobs.
    unsafe { task(param) };
}

pub(super) struct Layout {
    pub libraries: Vec<PathBuf>,
    /// Pares (binario, datos) con `%m%` en lugar del nombre del módulo.
    modules: Vec<(PathBuf, PathBuf)>,
    data: Option<PathBuf>,
    #[cfg_attr(not(windows), allow(dead_code))]
    bin: PathBuf,
}

#[cfg(windows)]
pub(super) fn layout() -> Layout {
    let exe_bin = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned)).unwrap_or_default();
    let root = match std::env::var_os(ENGINE_DIR_ENV) {
        Some(dir) => PathBuf::from(dir),
        None => exe_bin.ancestors().nth(2).map(Path::to_owned).unwrap_or_default(),
    };
    let bin = root.join("bin").join("64bit");
    Layout {
        libraries: vec![bin.join("obs.dll")],
        modules: vec![
            (root.join("core/%m%/%m%.dll"), root.join("core/%m%/data")),
            (root.join("obs-plugins/64bit/%m%.dll"), root.join("data/obs-plugins/%m%")),
        ],
        data: Some(root.join("data/libobs")),
        bin,
    }
}

#[cfg(not(windows))]
pub(super) fn layout() -> Layout {
    let mut roots: Vec<(PathBuf, PathBuf)> = Vec::new();
    if let Some(dir) = std::env::var_os(ENGINE_DIR_ENV) {
        let dir = PathBuf::from(dir);
        roots.push((dir.join("lib"), dir.join("share/obs")));
    }
    for lib in [
        "/usr/local/lib",
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
        "/usr/lib64",
        "/usr/lib",
        "/app/lib",
    ] {
        let share = if lib.starts_with("/usr/local") {
            "/usr/local/share/obs"
        } else if lib.starts_with("/app") {
            "/app/share/obs"
        } else {
            "/usr/share/obs"
        };
        roots.push((lib.into(), share.into()));
    }
    let mut libraries = Vec::new();
    for (lib, _) in &roots {
        // `libobs.so` a secas solo está con el paquete de desarrollo.
        let mut found: Vec<PathBuf> = std::fs::read_dir(lib)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("libobs.so.")))
            .collect();
        found.sort();
        libraries.extend(found);
    }
    if libraries.is_empty() {
        libraries.push("/usr/lib/libobs.so.*".into());
    }
    let modules = roots
        .iter()
        .flat_map(|(lib, share)| {
            let bin = lib.join("obs-plugins/%m%.so");
            [(bin.clone(), share.join("obs-modules/core/%m%")), (bin, share.join("obs-plugins/%m%"))]
        })
        .collect();
    Layout { libraries, modules, data: None, bin: PathBuf::new() }
}

#[cfg(windows)]
fn prepare_process(layout: &Layout) {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetDefaultDllDirectories(flags: u32) -> i32;
        fn AddDllDirectory(path: *const u16) -> *mut c_void;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetProcessDpiAwarenessContext(context: isize) -> i32;
    }
    /// `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`
    const PER_MONITOR_V2: isize = -4;
    const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x1000;
    // `win-capture` consulta en obsproject.com, en cada arranque, una lista de
    // avisos que aquí no se enseña. Es lo único que usa esta variable, y no admite
    // otra forma de evitarlo: se le da un intermediario que no existe.
    // SAFETY: en Windows cambiar el entorno es seguro aunque haya otros hilos.
    unsafe { std::env::set_var("https_proxy", "http://127.0.0.1:9") };
    let wide: Vec<u16> = layout.bin.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: la cadena termina en cero y vive durante la llamada. Sin directorio
    // actual ni PATH en la búsqueda, nadie puede colar una DLL. Sin DPI por
    // monitor, DXGI rechaza duplicar la pantalla (DXGI_ERROR_UNSUPPORTED); si la
    // interfaz ya lo declaró, la llamada falla sin consecuencias.
    unsafe {
        SetProcessDpiAwarenessContext(PER_MONITOR_V2);
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
        AddDllDirectory(wide.as_ptr());
    }
}

/// libobs inicia COM en este hilo como apartamento de un solo hilo, y esos hilos
/// tienen que atender su cola de mensajes para que las llamadas no se bloqueen.
#[cfg(windows)]
pub(super) fn pump_messages() {
    #[repr(C)]
    struct Msg {
        window: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        point: [i32; 2],
        private: u32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn PeekMessageW(msg: *mut Msg, window: isize, first: u32, last: u32, remove: u32) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
    }
    const PM_REMOVE: u32 = 1;
    // SAFETY: `Msg` tiene la forma de `MSG` y solo se usa si la llamada la rellenó.
    unsafe {
        let mut msg = std::mem::zeroed();
        while PeekMessageW(&mut msg, 0, 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Session {
    Wayland,
    X11,
}

/// libobs necesita la conexión con el servidor gráfico antes de arrancar.
#[cfg(target_os = "linux")]
fn connect_display(obs: &Obs) -> Result<Session, EngineError> {
    use libloading::Library;
    type Connect = unsafe extern "C" fn(*const c_char) -> *mut c_void;
    let open = |library: &str, symbol: &[u8]| -> Option<*mut c_void> {
        // SAFETY: bibliotecas del sistema; ambas funciones aceptan nulo como
        // «servidor predeterminado» y devuelven nulo si fallan. La biblioteca se
        // mantiene cargada porque la conexión la usa mientras viva el proceso.
        unsafe {
            let library = std::mem::ManuallyDrop::new(Library::new(library).ok()?);
            if let Ok(init) = library.get::<unsafe extern "C" fn() -> c_int>(b"XInitThreads\0") {
                init();
            }
            let connect = library.get::<Connect>(symbol).ok()?;
            let display = connect(std::ptr::null());
            (!display.is_null()).then_some(display)
        }
    };
    let wayland = std::env::var_os("WAYLAND_DISPLAY")
        .and_then(|_| open("libwayland-client.so.0", b"wl_display_connect\0"))
        .map(|d| (Session::Wayland, sys::OBS_NIX_PLATFORM_WAYLAND, d));
    let (session, platform, display) = wayland
        .or_else(|| open("libX11.so.6", b"XOpenDisplay\0").map(|d| (Session::X11, sys::OBS_NIX_PLATFORM_X11_EGL, d)))
        .ok_or_else(|| {
            EngineError::Unavailable("No hay sesión gráfica: no se pudo conectar con Wayland ni con X11.".into())
        })?;
    // SAFETY: la conexión es válida y del tipo que se declara.
    unsafe {
        (obs.obs_set_nix_platform)(platform);
        (obs.obs_set_nix_platform_display)(display);
    }
    Ok(session)
}

pub(super) struct Runtime {
    pub obs: &'static Obs,
    pub version: String,
    #[cfg(target_os = "linux")]
    pub session: Session,
}

/// Carga libobs y la deja lista para `obs_reset_video`.
pub(super) fn start(config_dir: &Path, layout: &Layout) -> Result<Runtime, EngineError> {
    let unavailable = |m: String| EngineError::Unavailable(m);
    #[cfg(windows)]
    prepare_process(layout);
    // SAFETY: las rutas son la carpeta de la aplicación o las del sistema.
    let obs = unsafe { Obs::load(&layout.libraries) }.map_err(|e| unavailable(e.to_string()))?;
    // La biblioteca crea hilos y guarda punteros a funciones: descargarla antes
    // de que acabe el proceso no es seguro, así que la tabla se conserva.
    let obs: &'static Obs = Box::leak(Box::new(obs));
    // SAFETY: orden de arranque documentado por libobs; las cadenas viven durante
    // cada llamada y libobs las copia.
    unsafe {
        (obs.base_set_log_handler)(log_handler, std::ptr::null_mut());
        #[cfg(target_os = "linux")]
        let session = connect_display(obs)?;
        let modules_config = config_dir.join("engine");
        // Algunos plugins escriben aquí y no crean la carpeta.
        if let Err(e) = std::fs::create_dir_all(&modules_config) {
            log::warn!("no se pudo crear {}: {e}", modules_config.display());
        }
        super::web::prepare_profile(&modules_config.join("obs-browser"));
        let modules_config = path_cstr(&modules_config);
        if !(obs.obs_startup)(c"es-ES".as_ptr(), modules_config.as_ptr(), std::ptr::null_mut()) {
            return Err(unavailable("libobs no pudo arrancar.".into()));
        }
        (obs.obs_set_ui_task_handler)(run_task);
        if let Some(data) = &layout.data {
            let mut dir = data.to_string_lossy().replace('\\', "/");
            dir.push('/');
            (obs.obs_add_data_path)(cstr(&dir).as_ptr());
        }
        // Posiciones en píxeles: por defecto se guardan en proporción al lienzo
        // principal, y al cambiarlo se descolocarían las escenas de otro tamaño.
        // `BrowserHWAccel` dibuja las páginas con la gráfica, si el plugin la admite.
        let options = Data::new(obs, &serde_json::json!({ "AbsoluteCoordinates": true, "BrowserHWAccel": true }));
        (obs.obs_set_private_data)(options.ptr());
        let audio = sys::obs_audio_info { samples_per_sec: 48_000, speakers: sys::SPEAKERS_STEREO };
        if !(obs.obs_reset_audio)(&audio) {
            return Err(unavailable("libobs no pudo iniciar el audio.".into()));
        }
        Ok(Runtime {
            obs,
            version: string((obs.obs_get_version_string)()),
            #[cfg(target_os = "linux")]
            session,
        })
    }
}

/// Carga los módulos disponibles. Que falte uno no es un error: se refleja en
/// las capacidades.
pub(super) fn load_modules(obs: &Obs, layout: &Layout) {
    for name in MODULES {
        let expand = |p: &Path| PathBuf::from(p.to_string_lossy().replace("%m%", name));
        let candidate = layout
            .modules
            .iter()
            .map(|(bin, data)| (expand(bin), expand(data)))
            .filter(|(bin, _)| bin.is_file())
            .min_by_key(|(_, data)| !data.is_dir());
        let Some((bin, data)) = candidate else {
            log::warn!("módulo {name} no encontrado");
            continue;
        };
        let (bin, data) = (path_cstr(&bin), path_cstr(&data));
        let mut module = std::ptr::null_mut();
        // SAFETY: las cadenas viven durante la llamada; el módulo solo se usa si se abrió.
        let loaded = unsafe {
            (obs.obs_open_module)(&mut module, bin.as_ptr(), data.as_ptr()) == sys::MODULE_SUCCESS
                && (obs.obs_init_module)(module)
        };
        if !loaded {
            log::warn!("módulo {name} no disponible en este equipo");
        }
    }
    service::register(obs);
    // SAFETY: se llama una vez, después de cargar todos.
    unsafe { (obs.obs_post_load_modules)() };
}
