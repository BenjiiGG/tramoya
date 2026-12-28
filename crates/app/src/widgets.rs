//! Piezas pequeñas que se repiten.

use std::collections::HashMap;
use std::time::Duration;

use eframe::egui::{self, Id, Response, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, vec2};
use tramoya_model::Color;

use crate::theme;

/// Textos que se están escribiendo. El estudio confirma los cambios con un
/// instante de retraso; sin esto, el cursor saltaría mientras se teclea.
#[derive(Default)]
pub struct Drafts(HashMap<Id, String>);

impl Drafts {
    /// Campo de texto ligado a un valor externo. Devuelve el texto cuando cambia.
    pub fn text(
        &mut self,
        ui: &mut Ui,
        id: Id,
        current: &str,
        edit: impl FnOnce(&mut String, &mut Ui) -> Response,
    ) -> Option<String> {
        let mut draft = self.0.remove(&id).unwrap_or_else(|| current.to_owned());
        let response = edit(&mut draft, ui);
        let changed = response.changed().then(|| draft.clone());
        if response.has_focus() {
            self.0.insert(id, draft);
        }
        changed
    }
}

pub fn to_egui(c: Color) -> egui::Color32 {
    egui::Color32::from_rgb(c.0, c.1, c.2)
}

/// Selector de color sin transparencia. Devuelve el nuevo color si cambia.
pub fn color_button(ui: &mut Ui, current: Color) -> Option<Color> {
    let mut rgb = [current.0, current.1, current.2];
    ui.color_edit_button_srgb(&mut rgb).changed().then_some(Color(rgb[0], rgb[1], rgb[2]))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Visible,
    Hidden,
    Up,
    Down,
    Check,
    Warning,
    Cross,
    Dash,
}

/// Símbolo de estado. Decorativo: el texto que lo acompaña dice lo mismo.
pub fn symbol(ui: &mut Ui, icon: Icon, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
    paint(ui.painter(), icon, rect.center(), color);
}

/// Botón de icono dibujado, para que se vea igual en todos los sistemas. Un
/// lector de pantalla lee `name`.
pub fn icon(ui: &mut Ui, icon: Icon, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    let color = if response.hovered() || response.has_focus() { theme::TEXT } else { theme::MUTED };
    if response.has_focus() {
        ui.painter().rect_stroke(rect, 4.0, Stroke::new(1.0, theme::ACCENT), StrokeKind::Inside);
    }
    paint(ui.painter(), icon, rect.center(), color);
    response.on_hover_text(name)
}

fn paint(painter: &egui::Painter, icon: Icon, c: egui::Pos2, color: egui::Color32) {
    let stroke = Stroke::new(1.6, color);
    match icon {
        Icon::Visible => {
            painter.add(Shape::ellipse_stroke(c, vec2(7.5, 4.8), stroke));
            painter.circle_filled(c, 2.3, color);
        }
        Icon::Hidden => {
            let faint = Stroke::new(1.5, theme::HOVER);
            painter.add(Shape::ellipse_stroke(c, vec2(7.5, 4.8), faint));
            painter.line_segment([c + vec2(-6.0, 6.0), c + vec2(6.0, -6.0)], stroke);
        }
        Icon::Up | Icon::Down => {
            let y = if icon == Icon::Up { 2.5 } else { -2.5 };
            painter.line(vec![c + vec2(-4.5, y), c + vec2(0.0, -y), c + vec2(4.5, y)], stroke);
        }
        Icon::Check => {
            painter.line(vec![c + vec2(-4.5, 0.0), c + vec2(-1.0, 3.5), c + vec2(4.5, -3.5)], stroke);
        }
        Icon::Warning => {
            painter.line_segment([c + vec2(0.0, -5.0), c + vec2(0.0, 1.5)], Stroke::new(2.2, color));
            painter.circle_filled(c + vec2(0.0, 4.6), 1.3, color);
        }
        Icon::Cross => {
            painter.line_segment([c + vec2(-3.8, -3.8), c + vec2(3.8, 3.8)], stroke);
            painter.line_segment([c + vec2(-3.8, 3.8), c + vec2(3.8, -3.8)], stroke);
        }
        Icon::Dash => {
            painter.line_segment([c + vec2(-4.0, 0.0), c + vec2(4.0, 0.0)], stroke);
        }
    }
}

/// Opción de menú. Cierra el menú también cuando se activa con el teclado o un
/// lector de pantalla, no solo con el ratón.
pub fn item(ui: &mut Ui, label: &str) -> bool {
    item_enabled(ui, true, label)
}

pub fn item_enabled(ui: &mut Ui, enabled: bool, label: &str) -> bool {
    let clicked = ui.add_enabled(enabled, egui::Button::new(label).truncate()).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

pub fn row(ui: &mut Ui, label: &str, content: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(84.0, 26.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(84.0);
            ui.label(theme::small(label));
        });
        content(ui);
    });
}

pub fn duration(since: jiff::Timestamp) -> String {
    clock((jiff::Timestamp::now().as_second() - since.as_second()).max(0))
}

/// Cuándo cambia lo que enseña [`duration`]: antes no hay nada que redibujar.
pub fn until_next_second() -> Duration {
    let spent = jiff::Timestamp::now().subsec_millisecond().unsigned_abs();
    Duration::from_millis(1002 - u64::from(spent.min(999)))
}

pub fn clock(seconds: i64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}
