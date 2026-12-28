//! El navegador de OBS (`obs-browser`, sobre CEF), que dibuja las páginas web.

use std::path::Path;
use std::time::{Duration, Instant};

use tramoya_model::page_secrets;

use super::runtime::redact_in_logs;

pub(super) const SOURCE: &str = "browser_source";
/// Botón de sus propiedades que recarga sin usar la copia guardada.
pub(super) const RELOAD: &str = "refreshnocache";
const START_TIMEOUT: Duration = Duration::from_secs(15);

#[cfg(windows)]
use libloading::os::windows as os;
#[cfg(windows)]
const LIBRARIES: [&str; 2] = ["obs-browser.dll", "libcef.dll"];

#[cfg(unix)]
use libloading::os::unix as os;
/// En Linux los símbolos de CEF se encuentran a través del plugin que lo usa.
#[cfg(unix)]
const LIBRARIES: [&str; 2] = ["obs-browser.so", "obs-browser.so"];

/// Una biblioteca que ya cargó el plugin; nunca carga una nueva.
fn loaded(name: &str) -> Option<os::Library> {
    #[cfg(windows)]
    return os::Library::open_already_loaded(name).ok();
    #[cfg(unix)]
    {
        const RTLD_NOLOAD: i32 = 4;
        // SAFETY: con `RTLD_NOLOAD` no se ejecuta código de ninguna biblioteca.
        unsafe { os::Library::open(Some(name), os::RTLD_LAZY | RTLD_NOLOAD) }.ok()
    }
}

/// Interfaz que `obs-browser` ofrece a la ventana de OBS: un objeto de C++ sin
/// estado cuyas funciones están en el orden de `panel/browser-panel.hpp`.
#[repr(C)]
struct Panel {
    functions: *const unsafe extern "C" fn(*const Panel) -> bool,
}

/// Versión de esa interfaz que se conoce. Con otra, el orden podría ser distinto.
const PANEL_VERSION: std::ffi::c_int = 3;

/// Posición de `initialized()`: detrás del destructor, que en Linux ocupa dos
/// huecos, y de `init_browser()`.
const INITIALIZED: usize = if cfg!(windows) { 2 } else { 3 };

/// Ajustes para que Chromium no pida a Google la hora ni el diccionario del
/// corrector, que una página no necesita. Solo la primera vez; después los
/// conserva él. Si no se pueden escribir, funciona igual.
pub(super) fn prepare_profile(dir: &Path) {
    let state = dir.join("Local State");
    if state.exists() {
        return;
    }
    let spelling = serde_json::json!({ "browser": { "enable_spellchecking": false } });
    let clock = serde_json::json!({ "network_time": { "network_time_queries_enabled": false } });
    let written = std::fs::create_dir_all(dir.join("Default"))
        .and_then(|()| std::fs::write(dir.join("Default/Preferences"), spelling.to_string()))
        .and_then(|()| std::fs::write(&state, clock.to_string()));
    if let Err(e) = written {
        log::warn!("no se pudo preparar el navegador: {e}");
    }
}

/// Arranca el navegador y le quita el acceso al disco. Hay que llamarla antes de
/// crear la primera página; si falla, no se debe crear ninguna.
///
/// `obs-browser` sirve los archivos del equipo en `http://absolute/`, para abrir
/// HTML local. Solo mira que la página principal venga de ahí, y al empezar una
/// carga aún no hay página principal: a un sitio cualquiera le basta con
/// redirigir a esa dirección. Tramoya no abre HTML local, así que se retira.
pub(super) fn start() -> Result<(), String> {
    let unavailable = || "El navegador de OBS no está disponible en este sistema.".to_owned();
    let [plugin, cef] = LIBRARIES.map(loaded);
    let (plugin, cef) = (plugin.ok_or_else(unavailable)?, cef.ok_or_else(unavailable)?);
    // SAFETY: firmas de `obs-browser-plugin.cpp`, `browser-panel.cpp` y
    // `cef_scheme_capi.h`. Las dos bibliotecas siguen cargadas mientras viva el
    // proceso y la versión asegura el orden de las funciones del objeto.
    unsafe {
        type Number = unsafe extern "C" fn() -> std::ffi::c_int;
        let version = plugin.get::<Number>(b"obs_browser_qcef_version_export\0").map_err(|_| unavailable())?;
        let panel = plugin
            .get::<unsafe extern "C" fn() -> *const Panel>(b"obs_browser_create_qcef\0")
            .map_err(|_| unavailable())?;
        let initialize =
            plugin.get::<unsafe extern "C" fn()>(b"obs_browser_initialize\0").map_err(|_| unavailable())?;
        let clear = cef.get::<Number>(b"cef_clear_scheme_handler_factories\0").map_err(|_| unavailable())?;
        if version() != PANEL_VERSION {
            return Err("La versión del navegador de OBS no es compatible.".into());
        }
        // No se destruye: no guarda nada y se crea una sola vez.
        let panel = panel();
        let initialized = *(*panel).functions.add(INITIALIZED);
        initialize();
        // CEF no admite ninguna llamada mientras arranca, ni siquiera para
        // preguntarle si ya está. El plugin avisa cuando ha acabado, y para entonces
        // ya ha registrado `http://absolute/`.
        let deadline = Instant::now() + START_TIMEOUT;
        while !initialized(panel) {
            if Instant::now() > deadline {
                return Err("El navegador de OBS no arrancó.".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if clear() == 0 {
            return Err("No se pudo quitar al navegador de OBS el acceso al disco.".into());
        }
    }
    Ok(())
}

/// Las direcciones de alertas y chat suelen llevar una clave, y el navegador
/// escribe en el registro la de la página que da un error.
pub(super) fn hide_in_logs(url: &str) {
    page_secrets(url).iter().for_each(|s| redact_in_logs(s));
}
