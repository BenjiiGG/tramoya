//! Ventanas hijas para lo que no para de moverse: la vista previa, que pinta el
//! motor, y los medidores de sonido. Así la interfaz solo se redibuja si cambia.
//!
//! Están debajo de lo que dibuja egui, que deja un hueco transparente: los
//! tiradores, los menús y los diálogos se siguen viendo por encima.

#[cfg(not(windows))]
pub use other::*;
#[cfg(windows)]
pub use windows::*;

use eframe::egui::Color32;

/// Colores de un medidor y los pasos en los que cambia de uno a otro.
pub struct MeterLook {
    pub empty: Color32,
    pub muted: Color32,
    pub low: Color32,
    pub middle: Color32,
    pub high: Color32,
    pub edges: [u8; 2],
}

#[cfg(windows)]
mod windows {
    use std::ptr::{null, null_mut};
    use std::sync::{Once, OnceLock};

    use eframe::egui::Color32;

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use tramoya_core::METER_STEPS;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, DC_BRUSH, EndPaint, FillRect, GetStockObject, InvalidateRect, PAINTSTRUCT, SetDCBrushColor,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetClientRect, GetWindowLongPtrW, PostMessageW,
        RegisterClassW, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WM_APP,
        WM_PAINT, WNDCLASSW, WNDPROC, WS_CHILD, WS_CLIPSIBLINGS, WS_DISABLED, WS_EX_NOACTIVATE, WS_EX_NOPARENTNOTIFY,
        WS_VISIBLE,
    };
    use windows_sys::w;

    use super::MeterLook;

    /// La ventana de Tramoya.
    #[derive(Clone, Copy)]
    pub struct Parent(HWND);

    impl Parent {
        /// `None` si egui no puede dibujarse encima de una ventana hija: solo sabe con DirectX 12.
        pub fn of(cc: &eframe::CreationContext<'_>) -> Option<Self> {
            let backend = cc.wgpu_render_state.as_ref()?.adapter.get_info().backend;
            let RawWindowHandle::Win32(handle) = cc.window_handle().ok()?.as_raw() else { return None };
            (backend == eframe::wgpu::Backend::Dx12).then_some(Self(handle.hwnd.get() as HWND))
        }
    }

    /// `WPARAM`: el nivel, y [`MUTED`] si está silenciado.
    const WM_LEVEL: u32 = WM_APP + 1;
    const MUTED: usize = 0x100;

    static LOOK: OnceLock<&'static MeterLook> = OnceLock::new();

    /// Cambia el nivel de un [`Child::meter`]. Vale desde cualquier hilo y no espera.
    pub fn set_meter(window: isize, step: u8, muted: bool) {
        let value = usize::from(step) | if muted { MUTED } else { 0 };
        // SAFETY: si la ventana ya no existe, falla sin más.
        unsafe { PostMessageW(window as HWND, WM_LEVEL, value, 0) };
    }

    unsafe extern "system" fn meter_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: la llama Windows en el hilo de la ventana, con un `window` válido.
        unsafe {
            match message {
                WM_LEVEL => {
                    if SetWindowLongPtrW(window, GWLP_USERDATA, w as isize) != w as isize {
                        InvalidateRect(window, null(), 0);
                    }
                    0
                }
                WM_PAINT => {
                    paint_meter(window, GetWindowLongPtrW(window, GWLP_USERDATA) as usize);
                    0
                }
                _ => DefWindowProcW(window, message, w, l),
            }
        }
    }

    /// # Safety
    /// Dentro de `WM_PAINT` y con una ventana válida.
    unsafe fn paint_meter(window: HWND, value: usize) {
        let mut paint = PAINTSTRUCT::default();
        let mut area = RECT::default();
        // SAFETY: lo garantiza quien llama; `BeginPaint` y `EndPaint` van emparejadas.
        unsafe {
            let context = BeginPaint(window, &mut paint);
            GetClientRect(window, &mut area);
            if let Some(look) = LOOK.get() {
                let (end, muted) = ((value & 0xff) as u8, value & MUTED != 0);
                for (from, to, color) in bars(look, end, muted) {
                    let at = |step: u8| area.right * i32::from(step) / i32::from(METER_STEPS);
                    SetDCBrushColor(context, colorref(color));
                    let bar = RECT { left: at(from), right: at(to), ..area };
                    FillRect(context, &bar, GetStockObject(DC_BRUSH));
                }
            }
            EndPaint(window, &paint);
        }
    }

    /// Tramos que cubren la barra entera sin pisarse: así no parpadea.
    fn bars(look: &MeterLook, end: u8, muted: bool) -> [(u8, u8, Color32); 4] {
        let end = end.min(METER_STEPS);
        let [middle, high] = look.edges;
        let color = |color| if muted { look.muted } else { color };
        [
            (0, end.min(middle), color(look.low)),
            (end.min(middle), end.min(high), color(look.middle)),
            (end.min(high), end, color(look.high)),
            (end, METER_STEPS, look.empty),
        ]
    }

    fn colorref(color: Color32) -> u32 {
        u32::from_le_bytes([color.r(), color.g(), color.b(), 0])
    }

    /// Ventana sin ratón ni teclado. Está deshabilitado para que el ratón llegue a la ventana de Tramoya.
    pub struct Child {
        window: HWND,
        at: [i32; 4],
    }

    impl Child {
        /// Hueco para que pinte el motor.
        pub fn preview(parent: Parent, at: [i32; 4]) -> Option<Self> {
            static CLASS: Once = Once::new();
            Self::new(parent, at, w!("TramoyaVistaPrevia"), &CLASS, Some(DefWindowProcW))
        }

        /// Barra de nivel: véase [`set_meter`]. Todas comparten aspecto.
        pub fn meter(parent: Parent, at: [i32; 4], look: &'static MeterLook) -> Option<Self> {
            static CLASS: Once = Once::new();
            LOOK.get_or_init(|| look);
            Self::new(parent, at, w!("TramoyaMedidor"), &CLASS, Some(meter_proc))
        }

        fn new(
            parent: Parent,
            at: [i32; 4],
            name: *const u16,
            registered: &'static Once,
            procedure: WNDPROC,
        ) -> Option<Self> {
            let [x, y, width, height] = at;
            // SAFETY: las cadenas son constantes, la clase se registra antes de usarla y
            // `parent` es la ventana principal, de este mismo hilo.
            let window = unsafe {
                let module = GetModuleHandleW(null());
                registered.call_once(|| {
                    let class = WNDCLASSW {
                        lpfnWndProc: procedure,
                        hInstance: module,
                        lpszClassName: name,
                        ..Default::default()
                    };
                    RegisterClassW(&class);
                });
                let style = WS_CHILD | WS_VISIBLE | WS_DISABLED | WS_CLIPSIBLINGS;
                let extended = WS_EX_NOACTIVATE | WS_EX_NOPARENTNOTIFY;
                CreateWindowExW(
                    extended,
                    name,
                    null(),
                    style,
                    x,
                    y,
                    width,
                    height,
                    parent.0,
                    null_mut(),
                    module,
                    null(),
                )
            };
            (!window.is_null()).then_some(Self { window, at })
        }

        pub fn handle(&self) -> isize {
            self.window as isize
        }

        /// Posición y tamaño en píxeles, desde la esquina de la ventana de Tramoya.
        pub fn place(&mut self, at: [i32; 4]) {
            if std::mem::replace(&mut self.at, at) == at {
                return;
            }
            let [x, y, width, height] = at;
            // SAFETY: ventana propia, de este hilo.
            unsafe {
                SetWindowPos(
                    self.window,
                    null_mut(),
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOCOPYBITS,
                );
            }
        }
    }

    impl Drop for Child {
        fn drop(&mut self) {
            // SAFETY: ventana propia, de este hilo. Si ya la destruyó su madre, falla sin más.
            unsafe { DestroyWindow(self.window) };
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn meter_bars_cover_everything_once() {
            let gray = |v| Color32::from_gray(v);
            let look = MeterLook {
                empty: gray(0),
                muted: gray(1),
                low: gray(2),
                middle: gray(3),
                high: gray(4),
                edges: [84, 108],
            };
            for (end, muted) in [(0, false), (40, false), (90, true), (120, false), (255, false)] {
                let bars = bars(&look, end, muted);
                assert_eq!((bars[0].0, bars[3].1), (0, METER_STEPS));
                assert!(bars.windows(2).all(|b| b[0].1 == b[1].0 && b[0].0 <= b[0].1), "{end}");
            }
            assert_eq!(bars(&look, 90, false)[1], (84, 90, look.middle));
            assert_eq!(bars(&look, 90, true)[1], (84, 90, look.muted));
            assert_eq!(colorref(Color32::from_rgb(1, 2, 3)), 0x0003_0201);
        }
    }
}

#[cfg(not(windows))]
mod other {
    use super::MeterLook;

    pub fn set_meter(_: isize, _: u8, _: bool) {}

    /// De momento, fuera de Windows la imagen siempre pasa por la interfaz.
    #[derive(Clone, Copy)]
    pub enum Parent {}

    impl Parent {
        pub fn of(_: &eframe::CreationContext<'_>) -> Option<Self> {
            None
        }
    }

    pub enum Child {}

    impl Child {
        pub fn preview(parent: Parent, _: [i32; 4]) -> Option<Self> {
            match parent {}
        }

        pub fn meter(parent: Parent, _: [i32; 4], _: &'static MeterLook) -> Option<Self> {
            match parent {}
        }

        pub fn handle(&self) -> isize {
            match *self {}
        }

        pub fn place(&mut self, _: [i32; 4]) {
            match *self {}
        }
    }
}
