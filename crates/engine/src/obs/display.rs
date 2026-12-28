//! Vista previa que el motor pinta él mismo en una ventana del sistema.
//!
//! La imagen no sale de la GPU ni obliga a la interfaz a redibujarse: es lo más
//! barato que hay. Donde no se puede, queda la lectura de [`super::preview`].

use std::ffi::c_void;
use std::sync::Arc;

use parking_lot::Mutex;
use tramoya_model::Canvas;
use tramoya_obs_sys as sys;
use tramoya_obs_sys::Obs;

use crate::frame::{NativeWindow, Screen};

/// Qué lienzo se pinta. `None` cuando ya no existe.
#[derive(Default)]
pub(super) struct Program(Mutex<Option<Shown>>);

struct Shown {
    /// Nulo es el principal.
    canvas: *mut sys::obs_canvas_t,
    size: Canvas,
}

// SAFETY: el puntero solo se usa con el cerrojo tomado, y quien libera el lienzo
// pasa antes por `clear`.
unsafe impl Send for Shown {}

impl Program {
    pub fn set(&self, canvas: *mut sys::obs_canvas_t, size: Canvas) {
        *self.0.lock() = Some(Shown { canvas, size });
    }

    /// Al volver, nadie está usando el lienzo ni lo usará.
    pub fn clear(&self) {
        *self.0.lock() = None;
    }
}

struct Painter {
    obs: &'static Obs,
    program: Arc<Program>,
}

struct Display {
    obs: &'static Obs,
    ptr: *mut sys::obs_display_t,
    /// De `Box::into_raw`; se libera después que `ptr`.
    painter: *mut Painter,
}

// SAFETY: libobs protege sus pantallas con cerrojos propios y `Display` es el
// único dueño de ambos punteros.
unsafe impl Send for Display {}

/// Abre una pantalla en `window`. Debe llamarse desde el hilo de esa ventana.
pub(super) fn open(obs: &'static Obs, program: &Arc<Program>, window: NativeWindow) -> Option<Box<dyn Screen>> {
    if !cfg!(windows) {
        return None;
    }
    let info = sys::gs_init_data {
        window: sys::gs_window::from_handle(window.handle),
        cx: window.width.max(1),
        cy: window.height.max(1),
        num_backbuffers: 0,
        format: sys::GS_BGRA,
        zsformat: sys::GS_ZS_NONE,
        adapter: 0,
    };
    // SAFETY: la estructura vive durante la llamada; el puntero de `painter` es
    // estable hasta `drop`, que antes destruye la pantalla.
    unsafe {
        let ptr = (obs.obs_display_create)(&info, 0xff00_0000);
        if ptr.is_null() {
            return None;
        }
        let painter = Box::into_raw(Box::new(Painter { obs, program: program.clone() }));
        (obs.obs_display_add_draw_callback)(ptr, on_draw, painter.cast());
        Some(Box::new(Display { obs, ptr, painter }))
    }
}

impl Screen for Display {
    fn resize(&mut self, width: u32, height: u32) {
        // SAFETY: pantalla viva; solo apunta el tamaño para el próximo fotograma.
        unsafe { (self.obs.obs_display_resize)(self.ptr, width.max(1), height.max(1)) };
    }

    fn set_enabled(&mut self, enabled: bool) {
        // SAFETY: pantalla viva.
        unsafe { (self.obs.obs_display_set_enabled)(self.ptr, enabled) };
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        // SAFETY: destruirla espera al fotograma en curso (comparten cerrojo);
        // después nadie más tiene el puntero de `painter`.
        unsafe {
            (self.obs.obs_display_destroy)(self.ptr);
            drop(Box::from_raw(self.painter));
        }
    }
}

unsafe extern "C" fn on_draw(param: *mut c_void, _: u32, _: u32) {
    // SAFETY: `param` es el `Painter` de una pantalla viva.
    let Painter { obs, program } = unsafe { &*param.cast::<Painter>() };
    let shown = program.0.lock();
    let Some(Shown { canvas, size }) = &*shown else { return };
    // SAFETY: hilo gráfico con el contexto activo; el lienzo vive mientras dure el cerrojo.
    unsafe {
        (obs.gs_ortho)(0.0, size.width as f32, 0.0, size.height as f32, -100.0, 100.0);
        if canvas.is_null() {
            (obs.obs_render_main_texture)();
        } else {
            (obs.obs_render_canvas_texture)(*canvas);
        }
    }
}
