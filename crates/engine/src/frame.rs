use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use parking_lot::Mutex;

/// Imagen RGBA de 8 bits, sin relleno entre filas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Frame {
    pub fn to_png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        // El programa es opaco: sin canal alfa pesa menos y no hay sorpresas.
        let rgb: Vec<u8> = self.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        let mut writer = encoder.write_header().expect("escribir en memoria no falla");
        writer.write_image_data(&rgb).expect("el tamaño coincide con la cabecera");
        writer.finish().expect("escribir en memoria no falla");
        out
    }
}

type Waker = Box<dyn Fn() + Send + Sync>;

/// Ventana del sistema, propiedad de la interfaz, donde el motor puede pintar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeWindow {
    /// `HWND` en Windows.
    pub handle: isize,
    pub width: u32,
    pub height: u32,
}

/// Lo que el motor tiene abierto en una [`NativeWindow`]. Se cierra al soltarlo.
pub(crate) trait Screen: Send {
    fn resize(&mut self, width: u32, height: u32);
    fn set_enabled(&mut self, enabled: bool);
}

type Opener = Box<dyn Fn(NativeWindow) -> Option<Box<dyn Screen>> + Send>;

#[derive(Default)]
struct Stage {
    open: Option<Opener>,
    screen: Option<(NativeWindow, Box<dyn Screen>)>,
    /// El lienzo de `screen` ya no es el de `open`.
    stale: bool,
    /// El sistema dijo que no: insistir en cada fotograma no lo arregla.
    refused: bool,
}

#[derive(Default)]
struct Shared {
    latest: Mutex<Option<Arc<Frame>>>,
    generation: AtomicU64,
    enabled: AtomicBool,
    side: AtomicU32,
    waker: Mutex<Option<Waker>>,
    stage: Mutex<Stage>,
}

/// Último fotograma del programa. El motor escribe; la interfaz lee el más
/// reciente y nunca hace esperar al motor.
#[derive(Clone, Default)]
pub struct PreviewFeed(Arc<Shared>);

impl PreviewFeed {
    pub fn latest(&self) -> Option<Arc<Frame>> {
        self.0.latest.lock().clone()
    }

    /// Cambia con cada fotograma; sirve para no subir dos veces la misma textura.
    pub fn generation(&self) -> u64 {
        self.0.generation.load(Ordering::Acquire)
    }

    /// Píxeles que ocupa en pantalla el lado mayor: leer más de la GPU no se vería.
    pub fn set_side(&self, pixels: u32) {
        self.0.side.store(pixels, Ordering::Relaxed);
    }

    /// Cero si nadie lo ha dicho.
    pub(crate) fn side(&self) -> u32 {
        self.0.side.load(Ordering::Relaxed)
    }

    /// Con la ventana minimizada no hace falta leer nada de la GPU.
    pub fn set_enabled(&self, enabled: bool) {
        self.0.enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn is_enabled(&self) -> bool {
        self.0.enabled.load(Ordering::Relaxed)
    }

    /// Si merece la pena preparar una ventana para [`Self::present`].
    pub fn can_present(&self) -> bool {
        let stage = self.0.stage.lock();
        stage.open.is_some() && !stage.refused
    }

    /// El motor pinta directamente en `window`, o deja de hacerlo con `None`.
    /// Devuelve si lo está haciendo; si no, hay que usar [`Self::latest`].
    ///
    /// Solo desde el hilo dueño de la ventana, y siempre con `None` antes de destruirla.
    pub fn present(&self, window: Option<NativeWindow>) -> bool {
        let mut stage = self.0.stage.lock();
        let Some(window) = window else {
            stage.screen = None;
            return false;
        };
        if stage.stale || stage.screen.as_ref().is_some_and(|(w, _)| w.handle != window.handle) {
            stage.screen = None;
            stage.stale = false;
        }
        if let Some((open, screen)) = &mut stage.screen {
            if *open != window {
                screen.resize(window.width, window.height);
                *open = window;
            }
            return true;
        }
        stage.screen = stage.open.as_ref().and_then(|open| open(window)).map(|screen| (window, screen));
        stage.refused = stage.screen.is_none();
        !stage.refused
    }

    /// Con la ventana minimizada, lo que pinta el motor tampoco lo ve nadie.
    pub fn set_presenting(&self, enabled: bool) {
        if let Some((_, screen)) = &mut self.0.stage.lock().screen {
            screen.set_enabled(enabled);
        }
    }

    /// Cómo abrir una pantalla de este lienzo; `None` cuando el lienzo desaparece.
    pub(crate) fn set_opener(&self, open: Option<Opener>) {
        let mut stage = self.0.stage.lock();
        stage.stale = stage.screen.is_some();
        stage.refused = false;
        stage.open = open;
    }

    /// Cierra la pantalla si la interfaz no lo hizo: el motor se va.
    pub(crate) fn close_screen(&self) {
        let screen = self.0.stage.lock().screen.take();
        drop(screen);
    }

    /// Se llama desde el hilo gráfico: debe ser inmediata.
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        *self.0.waker.lock() = Some(Box::new(waker));
    }

    /// Olvida el último fotograma: ya no representa a nada.
    pub(crate) fn clear(&self) {
        *self.0.latest.lock() = None;
        self.0.generation.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn publish(&self, frame: Frame) {
        *self.0.latest.lock() = Some(Arc::new(frame));
        self.0.generation.fetch_add(1, Ordering::Release);
        if let Some(waker) = &*self.0.waker.lock() {
            waker();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Log(Mutex<Vec<String>>);

    struct Fake(Arc<Log>);

    impl Screen for Fake {
        fn resize(&mut self, width: u32, height: u32) {
            self.0.0.lock().push(format!("{width}x{height}"));
        }
        fn set_enabled(&mut self, enabled: bool) {
            self.0.0.lock().push(format!("{enabled}"));
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.0.0.lock().push("cierra".into());
        }
    }

    fn opener(log: &Arc<Log>) -> Option<Opener> {
        let log = log.clone();
        Some(Box::new(move |_| {
            log.0.lock().push("abre".into());
            Some(Box::new(Fake(log.clone())))
        }))
    }

    #[test]
    fn the_engine_paints_in_the_window_it_is_given() {
        let (feed, log) = (PreviewFeed::default(), Arc::new(Log::default()));
        let window = |handle, width| Some(NativeWindow { handle, width, height: 10 });
        let did = || std::mem::take(&mut *log.0.lock());

        assert!(!feed.can_present() && !feed.present(window(1, 20)), "aún no hay motor");
        feed.set_opener(opener(&log));
        assert!(feed.can_present() && feed.present(window(1, 20)) && feed.present(window(1, 20)));
        assert_eq!(did(), ["abre"]);
        assert!(feed.present(window(1, 30)));
        feed.set_presenting(false);
        assert_eq!(did(), ["30x10", "false"]);

        // El lienzo se apaga y vuelve antes de que la ventana se entere: el de antes ya no pinta.
        feed.set_opener(None);
        feed.set_opener(opener(&log));
        assert!(did().is_empty(), "solo cierra pantallas el hilo de la ventana");
        assert!(feed.present(window(1, 30)));
        assert_eq!(did(), ["cierra", "abre"]);

        feed.present(None);
        assert_eq!(did(), ["cierra"]);
    }

    #[test]
    fn a_refusal_is_not_asked_again_until_the_canvas_changes() {
        let feed = PreviewFeed::default();
        feed.set_opener(Some(Box::new(|_| None)));
        assert!(feed.can_present());
        assert!(!feed.present(Some(NativeWindow { handle: 1, width: 1, height: 1 })));
        assert!(!feed.can_present());
        feed.set_opener(Some(Box::new(|_| None)));
        assert!(feed.can_present());
    }
}
