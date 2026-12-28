//! Colores y medidas. Oscuro a propósito: la interfaz no debe competir con la
//! imagen que se está componiendo.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Shadow, Stroke, TextStyle, vec2,
};

pub const BG: Color32 = Color32::from_rgb(0x14, 0x14, 0x17);
pub const PANEL: Color32 = Color32::from_rgb(0x1B, 0x1B, 0x1F);
pub const RAISED: Color32 = Color32::from_rgb(0x28, 0x28, 0x2E);
pub const HOVER: Color32 = Color32::from_rgb(0x35, 0x35, 0x3D);
pub const LINE: Color32 = Color32::from_rgb(0x33, 0x33, 0x3A);
pub const TEXT: Color32 = Color32::from_rgb(0xEC, 0xEA, 0xE4);
pub const MUTED: Color32 = Color32::from_rgb(0xA9, 0xA6, 0xAF);
/// Latón: el color de los herrajes de la tramoya.
pub const ACCENT: Color32 = Color32::from_rgb(0xE9, 0xA9, 0x4B);
pub const LIVE: Color32 = Color32::from_rgb(0xEB, 0x57, 0x57);
pub const GOOD: Color32 = Color32::from_rgb(0x56, 0xBE, 0x8B);
pub const WARN: Color32 = Color32::from_rgb(0xE6, 0xC2, 0x4A);

pub fn install(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(13.5, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(18.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 5.0);
        style.spacing.interact_size.y = 26.0;
        style.spacing.menu_margin = Margin::same(6);
        style.spacing.window_margin = Margin::same(14);
        style.interaction.tooltip_delay = 0.4;

        let v = &mut style.visuals;
        v.override_text_color = None;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.window_shadow = Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(120) };
        v.popup_shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(100) };
        v.extreme_bg_color = BG;
        v.faint_bg_color = Color32::from_rgb(0x20, 0x20, 0x25);
        v.hyperlink_color = ACCENT;
        v.warn_fg_color = WARN;
        v.error_fg_color = LIVE;
        v.weak_text_color = Some(MUTED);
        v.selection.bg_fill = Color32::from_rgb(0x5A, 0x44, 0x22);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.slider_trailing_fill = true;

        let radius = CornerRadius::same(6);
        let w = &mut v.widgets;
        for (state, fill, text) in [
            (&mut w.noninteractive, PANEL, TEXT),
            (&mut w.inactive, RAISED, TEXT),
            (&mut w.hovered, HOVER, Color32::WHITE),
            (&mut w.active, HOVER, Color32::WHITE),
            (&mut w.open, HOVER, TEXT),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.fg_stroke = Stroke::new(1.0, text);
            state.bg_stroke = Stroke::NONE;
            state.corner_radius = radius;
            state.expansion = 0.0;
        }
        w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        // Casillas y deslizadores: tienen que distinguirse del fondo.
        w.inactive.bg_fill = Color32::from_rgb(0x46, 0x46, 0x50);
        w.hovered.bg_fill = Color32::from_rgb(0x58, 0x58, 0x64);
        // El foco del teclado tiene que verse siempre.
        w.active.bg_stroke = Stroke::new(1.0, ACCENT);
    });
}

pub fn section(text: &str) -> RichText {
    RichText::new(text).size(12.0).strong().color(MUTED)
}

pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.0).color(MUTED)
}

/// Acción principal de una pantalla.
pub fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).strong().color(BG)).fill(ACCENT)
}

pub fn danger(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).strong().color(Color32::WHITE)).fill(Color32::from_rgb(0xB8, 0x38, 0x38))
}
