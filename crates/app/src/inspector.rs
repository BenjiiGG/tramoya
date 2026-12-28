//! Columna derecha: propiedades de lo seleccionado.

use eframe::egui::{self, DragValue, ScrollArea, TextEdit, Ui};
use tramoya_core::{Command, SourceChange, TransformChange};
use tramoya_model::{Crop, DeviceKind, Fit, Placement, SourceKind, limits};

use crate::app::Workspace;
use crate::widgets::{color_button, row};
use crate::{pages, theme};

pub fn show(app: &mut Workspace, ui: &mut Ui) {
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match app.selected_source().cloned() {
        Some(source) => source_panel(app, ui, &source),
        None => scene_panel(app, ui),
    });
}

fn scene_panel(app: &mut Workspace, ui: &mut Ui) {
    let scene = app.scene().clone();
    ui.label(theme::section("ESCENA"));
    let id = egui::Id::unique(("nombre", &scene.id));
    let edited = app.drafts.text(ui, id, &scene.name, |text, ui| {
        ui.add(TextEdit::singleline(text).id(id).desired_width(f32::INFINITY).char_limit(limits::NAME_CHARS))
            .accessible_name("Nombre de la escena")
    });
    if let Some(name) = edited.filter(|n| !n.trim().is_empty()) {
        app.studio.fire(Command::RenameScene { scene: scene.id.clone(), name });
    }
    row(ui, "Lienzo", |ui| {
        ui.label(format!("{}×{}", scene.canvas.width, scene.canvas.height));
    });
    ui.add_space(8.0);
    ui.label(theme::small("Selecciona una fuente en la lista o en la vista previa para cambiarla."));
    ui.add_space(8.0);
    ui.label(theme::small(
        "En la vista previa: arrastra para mover, usa las esquinas para escalar (Mayús deforma), \
         mantén Alt en un borde para recortar y Ctrl para no pegarte a los bordes.",
    ));
}

fn source_panel(app: &mut Workspace, ui: &mut Ui, source: &tramoya_model::Source) {
    ui.label(theme::section("FUENTE"));
    let fire = |app: &Workspace, change: SourceChange| {
        app.studio.fire(Command::UpdateSource { source: source.id.clone(), change });
    };
    let id = egui::Id::unique(("nombre", &source.id));
    let edited = app.drafts.text(ui, id, &source.name, |text, ui| {
        ui.add(TextEdit::singleline(text).id(id).desired_width(f32::INFINITY).char_limit(limits::NAME_CHARS))
            .accessible_name("Nombre de la fuente")
    });
    if let Some(name) = edited.filter(|n| !n.trim().is_empty()) {
        fire(app, SourceChange { name: Some(name), ..Default::default() });
    }
    if let Some(problem) = app.state.problems.get(&source.id) {
        ui.colored_label(theme::LIVE, problem);
    }

    match &source.kind {
        SourceKind::Display { device } | SourceKind::Window { device } | SourceKind::Camera { device } => {
            let kind = source.kind.device_kind().unwrap_or(DeviceKind::Display);
            device_picker(app, ui, kind, device, source);
        }
        SourceKind::Image { path } => {
            let name = std::path::Path::new(path).file_name().unwrap_or_default().to_string_lossy();
            row(ui, "Archivo", |ui| {
                ui.add(egui::Label::new(name.as_ref()).truncate()).on_hover_text(path);
            });
        }
        SourceKind::Text { text, size, color } => {
            let id = egui::Id::unique(("texto", &source.id));
            let edited = app.drafts.text(ui, id, text, |draft, ui| {
                let edit = TextEdit::multiline(draft).id(id).desired_width(f32::INFINITY).desired_rows(3);
                ui.add(edit.char_limit(limits::TEXT_CHARS)).accessible_name("Texto")
            });
            if let Some(text) = edited {
                fire(app, SourceChange { text: Some(text), ..Default::default() });
            }
            row(ui, "Tamaño", |ui| {
                let mut size = *size;
                if ui.add(DragValue::new(&mut size).range(limits::TEXT_SIZE)).changed() {
                    fire(app, SourceChange { size: Some(size), ..Default::default() });
                }
                if let Some(color) = color_button(ui, *color) {
                    fire(app, SourceChange { color: Some(color), ..Default::default() });
                }
            });
        }
        SourceKind::Color { color } => row(ui, "Color", |ui| {
            if let Some(color) = color_button(ui, *color) {
                fire(app, SourceChange { color: Some(color), ..Default::default() });
            }
        }),
        SourceKind::Web { .. } => pages::properties(app, ui, source),
    }

    ui.add_space(8.0);
    ui.label(theme::section("POSICIÓN Y TAMAÑO"));
    let t = source.transform;
    let place = |change: TransformChange| {
        app.studio.fire(Command::UpdateSourceTransform { source: source.id.clone(), change });
    };
    row(ui, "Colocar", |ui| {
        egui::ComboBox::from_id_salt("colocar").selected_text("Elegir…").width(150.0).show_ui(ui, |ui| {
            for p in Placement::ALL {
                if ui.selectable_label(false, p.label()).clicked() {
                    place(TransformChange { placement: Some(p), ..Default::default() });
                }
            }
        });
    });
    let pixels = |ui: &mut Ui, value: f32, min: f32, name: &str| {
        let mut v = value;
        let drag = DragValue::new(&mut v).speed(1.0).max_decimals(0).range(min..=limits::COORDINATE).suffix(" px");
        ui.add(drag).accessible_name(name).changed().then_some(v)
    };
    row(ui, "Posición", |ui| {
        if let Some(x) = pixels(ui, t.x, -limits::COORDINATE, "Posición horizontal") {
            place(TransformChange { x: Some(x), ..Default::default() });
        }
        if let Some(y) = pixels(ui, t.y, -limits::COORDINATE, "Posición vertical") {
            place(TransformChange { y: Some(y), ..Default::default() });
        }
    });
    row(ui, "Tamaño", |ui| {
        if let Some(width) = pixels(ui, t.width, 1.0, "Ancho") {
            place(TransformChange { width: Some(width), ..Default::default() });
        }
        if let Some(height) = pixels(ui, t.height, 1.0, "Alto") {
            place(TransformChange { height: Some(height), ..Default::default() });
        }
    });
    row(ui, "Ajuste", |ui| {
        let options = [(Fit::Contain, "Entera"), (Fit::Cover, "Llenar"), (Fit::Stretch, "Deformar")];
        for (fit, label) in options {
            if ui.selectable_label(t.fit == fit, label).clicked() && t.fit != fit {
                place(TransformChange { fit: Some(fit), ..Default::default() });
            }
        }
    });

    ui.add_space(8.0);
    ui.label(theme::section("RECORTE"));
    let mut crop = t.crop;
    let mut changed = false;
    for (label, values) in [
        ("Izq. y der.", [(&mut crop.left, "Recorte izquierdo"), (&mut crop.right, "Recorte derecho")]),
        ("Arriba y abajo", [(&mut crop.top, "Recorte superior"), (&mut crop.bottom, "Recorte inferior")]),
    ] {
        row(ui, label, |ui| {
            for (value, name) in values {
                let drag = DragValue::new(value).range(0..=limits::COORDINATE as u32).suffix(" px");
                changed |= ui.add(drag).accessible_name(name).changed();
            }
        });
    }
    if changed {
        place(TransformChange { crop: Some(crop), ..Default::default() });
    }
    if t.crop != Crop::default() && ui.button("Quitar recorte").clicked() {
        place(TransformChange { crop: Some(Crop::default()), ..Default::default() });
    }
    ui.add_space(12.0);
    if ui.button("Quitar de la escena").on_hover_text("Supr").clicked() {
        app.studio.fire(Command::RemoveSource { source: source.id.clone() });
    }
}

fn device_picker(app: &mut Workspace, ui: &mut Ui, kind: DeviceKind, current: &str, source: &tramoya_model::Source) {
    let devices = app.devices.get(&kind).cloned();
    let name = devices.iter().flatten().find(|d| d.id == current).map(|d| d.name.clone());
    let mut refresh = devices.is_none();
    row(ui, "Dispositivo", |ui| {
        let text = name.unwrap_or_else(|| "Cambiar…".into());
        let combo = egui::ComboBox::from_id_salt("dispositivo").width(150.0).truncate().selected_text(text);
        let response = combo.show_ui(ui, |ui| {
            for device in devices.iter().flatten() {
                if ui.selectable_label(device.id == current, &device.name).clicked() {
                    let change = SourceChange { device: Some(device.id.clone()), ..Default::default() };
                    app.studio.fire(Command::UpdateSource { source: source.id.clone(), change });
                }
            }
        });
        refresh |= response.response.clicked();
    });
    if refresh {
        app.devices.entry(kind).or_default();
        app.refresh_devices(&[kind]);
    }
}
