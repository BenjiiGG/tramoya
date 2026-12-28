//! Franja inferior: mezclador, botones de grabar y emitir y estado de cada destino.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::emath::GuiRounding as _;
use eframe::egui::{
    self, Align, Color32, CornerRadius, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use parking_lot::Mutex;
use tramoya_core::{Command, Level, METER_STEPS, OutputState, StreamView, meter_step};
use tramoya_engine::SILENCE_DB;
use tramoya_model::{AudioInput, InputId, Program, limits};

use crate::app::Workspace;
use crate::native::{self, Child, MeterLook};
use crate::widgets::{Icon, duration, symbol};
use crate::{hotkeys, theme};

/// Medidores en ventanas hijas. El sonido se mueve sin parar: así solo se repinta
/// su barra y no la ventana entera.
#[derive(Default)]
pub struct Meters {
    windows: HashMap<InputId, Child>,
    /// Lo mismo, para el hilo del estudio.
    shown: Arc<Mutex<HashMap<InputId, (isize, bool)>>>,
}

impl Meters {
    /// Manda cada nivel a su ventana. Devuelve `false` si alguno no la tiene.
    pub fn sink(&self) -> impl Fn(&HashMap<InputId, f32>) -> bool + Send + Sync + 'static {
        let shown = self.shown.clone();
        move |levels| {
            let shown = shown.lock();
            levels.iter().fold(true, |all, (id, db)| match shown.get(id) {
                Some((window, muted)) => {
                    native::set_meter(*window, meter_step(*db), *muted);
                    all
                }
                None => all && meter_step(*db) == 0,
            })
        }
    }

    /// Cierra las de las entradas que ya no se ven.
    pub fn keep(&mut self, inputs: &[InputId]) {
        self.shown.lock().retain(|id, _| inputs.contains(id));
        self.windows.retain(|id, _| inputs.contains(id));
    }

    fn show(&mut self, parent: native::Parent, input: &AudioInput, level: f32, at: [i32; 4]) -> bool {
        const LOOK: MeterLook = MeterLook {
            empty: theme::BG,
            muted: MUTED,
            low: theme::GOOD,
            middle: theme::WARN,
            high: theme::LIVE,
            edges: EDGES,
        };
        if let Some(window) = self.windows.get_mut(&input.id) {
            window.place(at);
        } else {
            let Some(window) = Child::meter(parent, at, &LOOK) else { return false };
            self.windows.insert(input.id.clone(), window);
        }
        let window = self.windows[&input.id].handle();
        self.shown.lock().insert(input.id.clone(), (window, input.muted));
        native::set_meter(window, meter_step(level), input.muted);
        true
    }
}

const MUTED: Color32 = Color32::from_gray(80);
/// Dónde cambia de color: −18 y −6 dB.
const EDGES: [u8; 2] = [84, 108];

pub fn show(app: &mut Workspace, ui: &mut Ui) {
    if app.state.destinations.len() > 1 && !app.state.streaming.is_idle() {
        streams(app, ui);
        ui.separator();
    }
    ui.horizontal(|ui| {
        let buttons = 210.0;
        let width = ui.available_width() - buttons - 16.0;
        ui.allocate_ui_with_layout(vec2(width, 78.0), Layout::left_to_right(Align::Min), |ui| {
            egui::ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| {
                let levels = app.studio.levels();
                let inputs = app.state.project.audio.clone();
                if inputs.is_empty() {
                    ui.label(theme::small("Sin entradas de audio. Añádelas en Ajustes › Audio."));
                }
                let mut native = Vec::new();
                for input in &inputs {
                    if channel(app, ui, input, levels.get(&input.id).copied().unwrap_or(SILENCE_DB)) {
                        native.push(input.id.clone());
                    }
                    ui.add_space(12.0);
                }
                app.meters.keep(&native);
            });
        });
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            ui.allocate_ui_with_layout(vec2(buttons, 78.0), Layout::top_down(Align::Center), |ui| {
                outputs(app, ui, buttons)
            });
        });
    });
}

/// Con varios destinos, cada uno va por su cuenta: uno puede cortarse y los demás
/// seguir.
fn streams(app: &mut Workspace, ui: &mut Ui) {
    let state = app.state.clone();
    ui.horizontal_wrapped(|ui| {
        for stream in &state.streams {
            let loss =
                state.stats.streams.iter().find(|s| s.destination == stream.destination).map_or(0.0, |s| s.loss());
            egui::Frame::group(ui.style()).show(ui, |ui| destination(app, ui, stream, loss));
        }
        let waiting = |id: &String| !state.streams.iter().any(|s| s.destination == *id);
        if state.destinations.iter().any(|d| waiting(&d.id)) && ui.button("Emitir en más destinos…").clicked() {
            app.live.open();
        }
    });
}

fn destination(app: &Workspace, ui: &mut Ui, stream: &StreamView, loss: f32) {
    let only = || Some(vec![stream.destination.clone()]);
    let (icon, color, text) = match (&stream.state, &stream.error) {
        (OutputState::Active { reconnecting: true, .. }, _) => (Icon::Warning, theme::WARN, "reconectando…".into()),
        (OutputState::Active { .. }, _) if loss > 0.0 => {
            (Icon::Check, theme::GOOD, format!("en directo · {:.1} % perdido", 100.0 * loss))
        }
        (OutputState::Active { .. }, _) => (Icon::Check, theme::GOOD, "en directo".into()),
        (OutputState::Starting, _) => (Icon::Warning, theme::MUTED, "conectando…".into()),
        (OutputState::Stopping, _) => (Icon::Warning, theme::MUTED, "terminando…".into()),
        (OutputState::Idle, _) => (Icon::Cross, theme::LIVE, "cortado".to_owned()),
    };
    symbol(ui, icon, color);
    ui.label(&stream.name);
    if stream.canvas == Program::Vertical {
        ui.label(theme::small("vertical"));
    }
    let label = ui.label(theme::small(text));
    if let Some(error) = &stream.error {
        label.on_hover_text(error);
    }
    if stream.state.is_idle() {
        let retry = ui.small_button("Reintentar").accessible_name(format!("Reintentar en «{}»", stream.name));
        if retry.clicked() {
            app.studio.fire(Command::StartStreaming { destinations: only() });
        }
    } else if stream.state != OutputState::Stopping {
        let stop = ui.small_button("Detener").accessible_name(format!("Detener en «{}»", stream.name));
        if stop.clicked() {
            app.studio.fire(Command::StopStreaming { destinations: only() });
        }
    }
}

/// Devuelve si su medidor está en una ventana hija.
fn channel(app: &mut Workspace, ui: &mut Ui, input: &AudioInput, level: f32) -> bool {
    const WIDTH: f32 = 230.0;
    ui.allocate_ui_with_layout(vec2(WIDTH, 78.0), Layout::top_down(Align::Min), |ui| {
        ui.set_width(WIDTH);
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(&input.name).truncate());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(theme::small(format!("{:+.0} dB", input.volume_db)));
            });
        });
        let native = meter(app, ui, input, level);
        ui.horizontal(|ui| {
            let label = if input.muted { "Activar" } else { "Silenciar" };
            let mut text = RichText::new(label);
            if input.muted {
                text = text.color(theme::LIVE);
            }
            let button = egui::Button::new(text).min_size(vec2(74.0, 0.0));
            let response = ui.add(button).accessible_name(format!("{label} {}", input.name));
            if response.clicked() {
                app.studio.fire(Command::SetAudioMute { input: input.id.clone(), muted: !input.muted });
            }
            let mut db = input.volume_db;
            ui.spacing_mut().slider_width = ui.available_width() - 4.0;
            let slider = egui::Slider::new(&mut db, limits::VOLUME_DB).show_value(false).step_by(0.5);
            let slider = ui.add(slider).accessible_name(format!("Volumen de {}", input.name));
            if slider.double_clicked() {
                db = 0.0;
            }
            if db != input.volume_db {
                app.studio.fire(Command::SetAudioLevel { input: input.id.clone(), level: Level::Db(db) });
            }
        });
        native
    })
    .inner
}

fn meter(app: &mut Workspace, ui: &mut Ui, input: &AudioInput, level: f32) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 7.0), Sense::hover());
    let per_point = ui.ctx().pixels_per_point();
    let rect = rect.round_to_pixels(per_point);
    let painter = ui.painter();
    // A medio desplazar no cabe en su ventana: se pinta aquí.
    if let Some(parent) = app.window.filter(|_| ui.clip_rect().contains_rect(rect)) {
        let pixels = rect * per_point;
        let at = [pixels.min.x, pixels.min.y, pixels.width(), pixels.height()].map(|v| v.round() as i32);
        if app.meters.show(parent, input, level, at) {
            egui::EmbeddedView::new(egui::Id::unique(("medidor", &input.id))).show_in(ui, rect);
            // Redondea las esquinas tapándolas con el color del fondo.
            painter.rect_stroke(rect, CornerRadius::same(3), Stroke::new(2.0, theme::PANEL), StrokeKind::Outside);
            return true;
        }
    }
    painter.rect_filled(rect, CornerRadius::same(3), theme::BG);
    let at = |step: u8| egui::lerp(rect.left()..=rect.right(), f32::from(step) / f32::from(METER_STEPS));
    let end = meter_step(level);
    let [middle, high] = EDGES;
    for (from, to, color) in [(0, middle, theme::GOOD), (middle, high, theme::WARN), (high, METER_STEPS, theme::LIVE)] {
        if end > from {
            let bar = Rect::from_min_max(pos2(at(from), rect.top()), pos2(at(to.min(end)), rect.bottom()));
            painter.rect_filled(bar, CornerRadius::same(3), if input.muted { MUTED } else { color });
        }
    }
    false
}

fn outputs(app: &mut Workspace, ui: &mut Ui, width: f32) {
    let size = vec2(width, 34.0);
    let state = app.state.clone();
    let supported = |feature: &str| state.capabilities.supports(feature);

    let (text, stop) = match &state.recording {
        OutputState::Idle => ("Grabar".to_owned(), false),
        OutputState::Starting => ("Empezando…".into(), true),
        OutputState::Active { since, .. } => (format!("Detener grabación · {}", duration(*since)), true),
        OutputState::Stopping => ("Cerrando archivo…".into(), true),
    };
    let button = if stop { theme::danger(&text) } else { theme::primary(&text) };
    let enabled = supported("recording") && state.recording != OutputState::Stopping;
    let response =
        ui.add_enabled(enabled, button.min_size(size)).on_hover_text("Ctrl+R, o Ctrl+Alt+R desde cualquier aplicación");
    if response.clicked() {
        hotkeys::toggle_recording(&app.studio);
    }

    let (text, stop) = match &state.streaming {
        OutputState::Idle => ("Emitir…".to_owned(), false),
        OutputState::Starting => ("Conectando… (cancelar)".into(), true),
        OutputState::Active { since, .. } => (format!("Detener emisión · {}", duration(*since)), true),
        OutputState::Stopping => ("Terminando…".into(), true),
    };
    let button = if stop { theme::danger(&text) } else { egui::Button::new(RichText::new(text).strong()) };
    let enabled = supported("streaming") && state.streaming != OutputState::Stopping;
    if ui.add_enabled(enabled, button.min_size(size)).clicked() {
        if stop {
            app.studio.fire(Command::StopStreaming { destinations: None });
        } else {
            app.live.open();
        }
    }
}
