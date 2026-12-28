//! Vista previa en vivo y edición directa: mover, escalar y recortar.

use eframe::egui::emath::GuiRounding as _;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Ui, Vec2, pos2, vec2,
};
use tramoya_core::{Command, TransformChange};
use tramoya_engine::{NativeWindow, PreviewFeed};
use tramoya_model::{Crop, Fit, Program, Scene, Source, SourceId, Transform};

use crate::app::Workspace;
use crate::native::Child;
use crate::theme;

const HANDLE: f32 = 9.0;
/// Distancia en puntos de pantalla a la que una fuente se pega a un borde.
const SNAP: f32 = 7.0;
const MIN_SIDE: f32 = 16.0;
/// Parte del ancho que se queda como mucho el lienzo vertical.
const VERTICAL_SHARE: f32 = 0.34;

#[derive(Default)]
pub struct Canvas {
    texture: Option<TextureHandle>,
    shown: u64,
    drag: Option<Drag>,
    /// Ventana donde pinta el motor; sin ella se usa `texture`.
    native: Option<Child>,
}

struct Drag {
    source: SourceId,
    /// Lados que se mueven: -1 izquierda/arriba, 1 derecha/abajo, 0 ninguno.
    /// (0, 0) es mover la fuente entera.
    grip: (i8, i8),
    from: Transform,
    pointer: Pos2,
    /// Píxeles del lienzo por píxel de la fuente, si se está recortando.
    crop_scale: Option<Vec2>,
}

/// Paso entre píxeles del lienzo y puntos de la ventana.
#[derive(Clone, Copy)]
struct View {
    rect: Rect,
    scale: f32,
}

impl View {
    fn rect(&self, t: &Transform) -> Rect {
        let min = self.rect.min + vec2(t.x, t.y) * self.scale;
        Rect::from_min_size(min, vec2(t.width, t.height) * self.scale)
    }
}

/// El lienzo principal y, si está encendido, el vertical a su derecha.
pub fn show([main, vertical]: &mut [Canvas; 2], app: &mut Workspace, ui: &mut Ui) {
    let state = app.state.clone();
    let Some(scene) = state.project.on(Program::Vertical) else {
        vertical.close_native(&app.studio.preview(Program::Vertical));
        return main.show(app, ui, Program::Main, state.project.active());
    };
    let area = ui.available_rect_before_wrap();
    let shape = scene.canvas.width as f32 / scene.canvas.height as f32;
    let width = (area.height() * shape).min(area.width() * VERTICAL_SHARE);
    let (left, right) = area.split_left_right_at_x(area.right() - width);
    for (view, rect, program, scene) in
        [(main, left, Program::Main, state.project.active()), (vertical, right, Program::Vertical, scene)]
    {
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            let name = if program == Program::Main { "HORIZONTAL" } else { "VERTICAL" };
            let color = if app.focus == program { theme::ACCENT } else { theme::MUTED };
            let title = egui::RichText::new(format!("{name} · {}", scene.name)).small().color(color);
            ui.vertical_centered(|ui| ui.add(egui::Label::new(title).truncate()));
            view.show(app, ui, program, scene);
        });
    }
}

impl Canvas {
    fn show(&mut self, app: &mut Workspace, ui: &mut Ui, program: Program, scene: &Scene) {
        let canvas = scene.canvas;
        let (cw, ch) = (canvas.width as f32, canvas.height as f32);
        let area = ui.available_rect_before_wrap();
        // Margen para que los tiradores no queden cortados.
        let room = area.shrink(HANDLE);
        let scale = (room.width() / cw).min(room.height() / ch).max(0.01);
        let per_point = ui.ctx().pixels_per_point();
        // En píxeles enteros: el hueco de egui y la ventana del motor deben coincidir.
        let rect = Rect::from_center_size(area.center(), vec2(cw, ch) * scale).round_to_pixels(per_point);
        let view = View { rect, scale };
        let feed = app.studio.preview(program);
        feed.set_side((rect.size().max_elem() * per_point).ceil() as u32);
        if !self.show_native(app, &feed, rect * per_point) {
            self.update_texture(&feed, ui);
        }
        let name =
            if program == Program::Main { "Vista previa de la escena" } else { "Vista previa del lienzo vertical" };
        let response = ui.allocate_rect(area, Sense::click_and_drag()).accessible_name(name);
        // Pulsar en un lienzo, también en los botones que tenga encima, pasa a editarlo.
        if response.contains_pointer() && ui.input(|i| i.pointer.any_pressed()) {
            app.focus = program;
        }

        let painter = ui.painter_at(area);
        if self.is_native() {
            egui::EmbeddedView::new(egui::Id::unique(("vista previa", program as usize))).show_in(ui, view.rect);
        } else {
            painter.rect_filled(view.rect, CornerRadius::ZERO, Color32::BLACK);
        }
        if let Some(texture) = &self.texture {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(texture.id(), view.rect, uv, Color32::WHITE);
        }
        let both = app.state.project.on(Program::Vertical).is_some();
        let edge = if both && app.focus == program { theme::ACCENT } else { theme::LINE };
        painter.rect_stroke(view.rect, CornerRadius::ZERO, Stroke::new(1.0, edge), StrokeKind::Outside);
        if scene.sources.is_empty() {
            self.empty_state(app, ui, view.rect, program);
            return;
        }
        if app.focus == program {
            self.interact(app, ui, &response, view);
        }
        self.overlay(app, ui, &response, view, program, scene);
    }

    pub fn is_native(&self) -> bool {
        self.native.is_some()
    }

    /// Hace sitio al motor en `rect`, en píxeles. Si no puede ser, devuelve `false`.
    fn show_native(&mut self, app: &Workspace, feed: &PreviewFeed, rect: Rect) -> bool {
        let Some(parent) = app.window.filter(|_| feed.can_present()) else { return false };
        let at = [rect.min.x, rect.min.y, rect.width(), rect.height()].map(|v| v.round() as i32);
        match &mut self.native {
            Some(child) => child.place(at),
            None => self.native = Child::preview(parent, at),
        }
        let Some(child) = &self.native else { return false };
        let shown = feed.present(Some(NativeWindow {
            handle: child.handle(),
            width: rect.width().round() as u32,
            height: rect.height().round() as u32,
        }));
        if shown {
            self.texture = None;
        } else {
            self.close_native(feed);
        }
        shown
    }

    pub fn close_native(&mut self, feed: &PreviewFeed) {
        // Primero el motor: su pantalla vive dentro de la ventana.
        feed.present(None);
        self.native = None;
    }

    fn update_texture(&mut self, feed: &PreviewFeed, ui: &Ui) {
        let generation = feed.generation();
        if generation == self.shown {
            return;
        }
        self.shown = generation;
        let Some(frame) = feed.latest() else {
            self.texture = None;
            return;
        };
        let size = [frame.width as usize, frame.height as usize];
        // Es opaca: con o sin alfa multiplicado da lo mismo, y así no hay cuentas por píxel.
        let image = egui::ColorImage::from_rgba_premultiplied(size, &frame.rgba);
        match &mut self.texture {
            Some(texture) => texture.set(image, TextureOptions::LINEAR),
            None => self.texture = Some(ui.ctx().load_texture("vista previa", image, TextureOptions::LINEAR)),
        }
    }

    fn empty_state(&self, app: &mut Workspace, ui: &mut Ui, rect: Rect, program: Program) {
        let inner = Rect::from_center_size(rect.center(), vec2(320.0_f32.min(rect.width() - 12.0), 130.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.vertical_centered(|ui| {
                ui.heading("Esta escena está vacía");
                ui.label(theme::small("Añade una pantalla, una ventana o una cámara para empezar."));
                ui.add_space(6.0);
                if crate::scenes::add_menu(app, ui, "Añadir fuente") {
                    app.focus = program;
                }
            });
        });
    }

    fn interact(&mut self, app: &mut Workspace, ui: &Ui, response: &egui::Response, view: View) {
        let hover = response.hover_pos();
        let grip = hover.and_then(|p| grip_at(app.selected_source(), view, p));
        if let Some(grip) = self.drag.as_ref().map(|d| d.grip).or(grip) {
            ui.ctx().set_cursor_icon(cursor(grip));
        }
        // Se elige al pulsar, no al soltar, para poder arrastrar de una vez.
        if response.is_pointer_button_down_on() && self.drag.is_none() && ui.input(|i| i.pointer.any_pressed()) {
            let Some(pointer) = response.interact_pointer_pos() else { return };
            ui.memory_mut(|m| m.stop_text_input());
            let grip = grip_at(app.selected_source(), view, pointer);
            if grip.is_none() {
                app.selected = top_source_at(app, view, pointer);
            }
            let sizes = app.state.sizes.clone();
            self.drag = app.selected_source().map(|s| {
                let grip = grip.unwrap_or((0, 0));
                let cropping = ui.input(|i| i.modifiers.alt) && grip != (0, 0);
                let crop_scale = cropping.then(|| crop_scale(&s.transform, *sizes.get(&s.id)?)).flatten();
                Drag { source: s.id.clone(), grip, from: s.transform, pointer, crop_scale }
            });
        }
        if response.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
            self.drag = None;
        }
        let Some(drag) = &self.drag else { return };
        let Some(pointer) = ui.input(|i| i.pointer.latest_pos()) else { return };
        let moved = pointer - drag.pointer;
        // Un clic con un leve temblor no debe descolocar nada.
        if !response.dragged() || moved.length() < 2.0 {
            return;
        }
        let delta = moved / view.scale;
        let modifiers = ui.input(|i| i.modifiers);
        let change = match (drag.grip, drag.crop_scale) {
            ((0, 0), _) => {
                let canvas = app.scene().canvas;
                let snap = if modifiers.command { 0.0 } else { SNAP / view.scale };
                let x = snapped(drag.from.x + delta.x, drag.from.width, canvas.width as f32, snap);
                let y = snapped(drag.from.y + delta.y, drag.from.height, canvas.height as f32, snap);
                TransformChange { x: Some(x), y: Some(y), ..Default::default() }
            }
            (grip, Some(scale)) => cropped(&drag.from, grip, delta, scale),
            (grip, None) => resized(&drag.from, grip, delta, !modifiers.shift),
        };
        app.studio.fire(Command::UpdateSourceTransform { source: drag.source.clone(), change });
    }

    fn overlay(
        &self,
        app: &Workspace,
        ui: &Ui,
        response: &egui::Response,
        view: View,
        program: Program,
        scene: &Scene,
    ) {
        let painter = ui.painter_at(response.rect);
        for source in scene.sources.iter().filter(|s| s.visible) {
            let rect = view.rect(&source.transform);
            let waiting = app.state.sizes.get(&source.id).is_none_or(|s| *s == (0, 0));
            let problem = app.state.problems.get(&source.id);
            if waiting || problem.is_some() {
                painter.rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0, theme::MUTED), StrokeKind::Inside);
                let text = match problem {
                    Some(p) => format!("{}\n{p}", source.name),
                    None => format!("{}\nEsperando imagen…", source.name),
                };
                painter.with_clip_rect(rect).text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    text,
                    FontId::proportional(12.0),
                    theme::MUTED,
                );
            }
        }
        let Some(source) = app.selected_source().filter(|_| app.focus == program) else { return };
        let rect = view.rect(&source.transform);
        painter.rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.5, theme::ACCENT), StrokeKind::Middle);
        for (center, _) in grips(rect) {
            let handle = Rect::from_center_size(center, Vec2::splat(HANDLE));
            painter.rect_filled(handle, CornerRadius::same(2), theme::ACCENT);
            painter.rect_stroke(handle, CornerRadius::same(2), Stroke::new(1.0, theme::BG), StrokeKind::Outside);
        }
    }
}

fn grips(r: Rect) -> [(Pos2, (i8, i8)); 8] {
    let c = r.center();
    [
        (r.left_top(), (-1, -1)),
        (r.right_top(), (1, -1)),
        (r.left_bottom(), (-1, 1)),
        (r.right_bottom(), (1, 1)),
        (pos2(c.x, r.top()), (0, -1)),
        (pos2(c.x, r.bottom()), (0, 1)),
        (pos2(r.left(), c.y), (-1, 0)),
        (pos2(r.right(), c.y), (1, 0)),
    ]
}

fn grip_at(source: Option<&Source>, view: View, p: Pos2) -> Option<(i8, i8)> {
    let rect = view.rect(&source?.transform);
    grips(rect).into_iter().find(|(c, _)| c.distance(p) <= HANDLE).map(|(_, g)| g)
}

/// Si la seleccionada está bajo el puntero se conserva: así se puede arrastrar
/// una fuente que está debajo de otra.
fn top_source_at(app: &Workspace, view: View, p: Pos2) -> Option<SourceId> {
    if let Some(current) = app.selected_source()
        && current.visible
        && view.rect(&current.transform).contains(p)
    {
        return Some(current.id.clone());
    }
    let mut sources = app.scene().sources.iter().rev().filter(|s| s.visible);
    sources.find(|s| view.rect(&s.transform).contains(p)).map(|s| s.id.clone())
}

fn cursor(grip: (i8, i8)) -> CursorIcon {
    match grip {
        (0, 0) => CursorIcon::Grabbing,
        (0, _) => CursorIcon::ResizeVertical,
        (_, 0) => CursorIcon::ResizeHorizontal,
        (x, y) if x == y => CursorIcon::ResizeNwSe,
        _ => CursorIcon::ResizeNeSw,
    }
}

/// Pega un lado o el centro al lienzo si está cerca.
fn snapped(position: f32, size: f32, canvas: f32, distance: f32) -> f32 {
    [0.0, canvas - size, (canvas - size) / 2.0]
        .into_iter()
        .filter(|target| (position - target).abs() <= distance)
        .min_by(|a, b| (position - a).abs().total_cmp(&(position - b).abs()))
        .unwrap_or(position)
        .round()
}

fn resized(from: &Transform, (gx, gy): (i8, i8), delta: Vec2, keep_ratio: bool) -> TransformChange {
    let mut width = (from.width + delta.x * f32::from(gx)).max(MIN_SIDE);
    let mut height = (from.height + delta.y * f32::from(gy)).max(MIN_SIDE);
    if keep_ratio && gx != 0 && gy != 0 {
        let scale = (width / from.width).max(height / from.height);
        (width, height) = (from.width * scale, from.height * scale);
    }
    let (width, height) = (width.round(), height.round());
    TransformChange {
        x: Some(if gx < 0 { from.x + from.width - width } else { from.x }.round()),
        y: Some(if gy < 0 { from.y + from.height - height } else { from.y }.round()),
        width: Some(width),
        height: Some(height),
        ..Default::default()
    }
}

/// Cuántos píxeles del lienzo ocupa cada píxel de la fuente.
fn crop_scale(t: &Transform, (w, h): (u32, u32)) -> Option<Vec2> {
    let visible = |total: u32, a: u32, b: u32| total.checked_sub(a + b).filter(|v| *v > 0).map(|v| v as f32);
    let ratio =
        vec2(t.width / visible(w, t.crop.left, t.crop.right)?, t.height / visible(h, t.crop.top, t.crop.bottom)?);
    Some(match t.fit {
        Fit::Contain => Vec2::splat(ratio.x.min(ratio.y)),
        Fit::Cover => Vec2::splat(ratio.x.max(ratio.y)),
        Fit::Stretch => ratio,
    })
}

/// Recorta por el lado arrastrado sin cambiar el tamaño de lo que se sigue viendo.
fn cropped(from: &Transform, (gx, gy): (i8, i8), delta: Vec2, scale: Vec2) -> TransformChange {
    // `inward` es cuánto entra el borde; negativo devuelve lo recortado antes.
    let side = |inward: f32, current: u32, length: f32, scale: f32| {
        let inward = inward.clamp(-(current as f32) * scale, length - MIN_SIDE);
        let pixels = (inward / scale).round();
        ((current as f32 + pixels).max(0.0) as u32, pixels * scale)
    };
    let mut crop: Crop = from.crop;
    let (mut x, mut y, mut width, mut height) = (from.x, from.y, from.width, from.height);
    match gx {
        -1 => {
            let (left, inward) = side(delta.x, crop.left, width, scale.x);
            crop.left = left;
            x += inward;
            width -= inward;
        }
        1 => {
            let (right, inward) = side(-delta.x, crop.right, width, scale.x);
            crop.right = right;
            width -= inward;
        }
        _ => {}
    }
    match gy {
        -1 => {
            let (top, inward) = side(delta.y, crop.top, height, scale.y);
            crop.top = top;
            y += inward;
            height -= inward;
        }
        1 => {
            let (bottom, inward) = side(-delta.y, crop.bottom, height, scale.y);
            crop.bottom = bottom;
            height -= inward;
        }
        _ => {}
    }
    TransformChange {
        x: Some(x),
        y: Some(y),
        width: Some(width),
        height: Some(height),
        crop: Some(crop),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transform() -> Transform {
        Transform { x: 100.0, y: 100.0, width: 400.0, height: 200.0, crop: Crop::default(), fit: Fit::Contain }
    }

    #[test]
    fn corners_keep_the_ratio_and_the_opposite_corner() {
        let c = resized(&transform(), (-1, -1), vec2(-100.0, 0.0), true);
        assert_eq!((c.width, c.height), (Some(500.0), Some(250.0)));
        assert_eq!((c.x, c.y), (Some(0.0), Some(50.0)));
        let c = resized(&transform(), (1, 1), vec2(-9999.0, -9999.0), true);
        assert!(c.width.unwrap() >= MIN_SIDE && c.height.unwrap() > 0.0);
    }

    #[test]
    fn snapping_prefers_the_nearest_line() {
        assert_eq!(snapped(4.0, 400.0, 1920.0, 8.0), 0.0);
        assert_eq!(snapped(1517.0, 400.0, 1920.0, 8.0), 1520.0);
        assert_eq!(snapped(757.0, 400.0, 1920.0, 8.0), 760.0);
        assert_eq!(snapped(300.0, 400.0, 1920.0, 8.0), 300.0);
    }

    #[test]
    fn cropping_keeps_the_scale_and_can_be_undone() {
        // Fuente de 800×400 dibujada a la mitad.
        let scale = crop_scale(&transform(), (800, 400)).unwrap();
        assert_eq!(scale, vec2(0.5, 0.5));
        let c = cropped(&transform(), (-1, 0), vec2(50.0, 0.0), scale);
        assert_eq!((c.x, c.width, c.crop.unwrap().left), (Some(150.0), Some(350.0), 100));
        let after = Transform { x: 150.0, width: 350.0, crop: c.crop.unwrap(), ..transform() };
        assert_eq!(crop_scale(&after, (800, 400)).unwrap(), scale);
        let back = cropped(&after, (-1, 0), vec2(-500.0, 0.0), scale);
        assert_eq!((back.x, back.width, back.crop.unwrap().left), (Some(100.0), Some(400.0), 0));
    }
}
