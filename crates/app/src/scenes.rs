//! Columna izquierda: escenas y fuentes de la que se está editando.

use eframe::egui::{self, Align, Layout, RichText, ScrollArea, Ui};
use tramoya_core::{CanvasChoice, Command, StackOrder, TransformChange};
use tramoya_model::exchange::{SourceSpec, SourceType};
use tramoya_model::{DeviceKind, Placement, Program};

use crate::app::Workspace;
use crate::files::Purpose;
use crate::theme;
use crate::widgets::{Icon, icon, item, item_enabled};

pub fn spec(kind: SourceType, fill: impl FnOnce(&mut SourceSpec)) -> SourceSpec {
    let mut spec = SourceSpec {
        name: None,
        kind,
        device: None,
        path: None,
        url: None,
        page_size: None,
        text: None,
        size: None,
        color: None,
        placement: None,
        transform: None,
        fit: None,
        visible: true,
    };
    fill(&mut spec);
    spec
}

pub fn show(app: &mut Workspace, ui: &mut Ui) {
    let half = (ui.available_height() * 0.42).max(140.0);
    ui.allocate_ui(egui::vec2(ui.available_width(), half), |ui| {
        ui.set_min_height(half);
        scene_list(app, ui);
    });
    ui.separator();
    source_list(app, ui);
}

fn scene_list(app: &mut Workspace, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.label(theme::section("ESCENAS"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.menu_button("+ Escena", |ui| {
                for (label, canvas) in [
                    ("Horizontal (1920×1080)", CanvasChoice::Horizontal),
                    ("Vertical (1080×1920)", CanvasChoice::Vertical),
                ] {
                    if item(ui, label) {
                        app.studio.fire(Command::CreateScene { name: "Escena".into(), canvas, activate: true });
                        follow(app, canvas);
                    }
                }
            });
        });
    });
    let state = app.state.clone();
    vertical_switch(app, ui);
    ScrollArea::vertical().id_salt("escenas").auto_shrink([false, false]).show(ui, |ui| {
        for (i, scene) in state.project.scenes.iter().enumerate() {
            let on = |program| state.project.on(program).is_some_and(|s| s.id == scene.id);
            let active = on(Program::Main) || on(Program::Vertical);
            let mut text = RichText::new(&scene.name);
            if active {
                text = text.strong();
            }
            // Con dos lienzos hay dos escenas a la vista: se dice cuál es cada una.
            let place = match state.project.vertical_scene {
                Some(_) if on(Program::Main) => "horizontal",
                Some(_) if active => "vertical",
                _ => "",
            };
            let button = egui::Button::selectable(active, (text, egui::Atom::grow(), theme::small(place)))
                .min_size(egui::vec2(ui.available_width(), 28.0));
            let response = ui.add(button.truncate());
            let shortcut = if i < 9 { format!("Ctrl+{} · ", i + 1) } else { String::new() };
            let response = response.on_hover_text(format!(
                "{shortcut}{}×{} · clic derecho para más opciones",
                scene.canvas.width, scene.canvas.height
            ));
            if response.clicked() {
                app.go_to(scene);
            }
            response.context_menu(|ui| {
                let duplicate =
                    |canvas| Command::DuplicateScene { scene: scene.id.clone(), name: None, canvas, activate: true };
                if item(ui, "Duplicar") {
                    app.studio.fire(duplicate(None));
                    follow(app, CanvasChoice::Custom(scene.canvas));
                }
                let (label, other) = if scene.canvas.is_vertical() {
                    ("Crear versión horizontal", CanvasChoice::Horizontal)
                } else {
                    ("Crear versión vertical", CanvasChoice::Vertical)
                };
                if item(ui, label) {
                    app.studio.fire(duplicate(Some(other)));
                    follow(app, other);
                }
                ui.separator();
                if item_enabled(ui, i > 0, "Subir") {
                    app.studio.fire(Command::MoveScene { scene: scene.id.clone(), index: i - 1 });
                }
                if item_enabled(ui, i + 1 < state.project.scenes.len(), "Bajar") {
                    app.studio.fire(Command::MoveScene { scene: scene.id.clone(), index: i + 1 });
                }
                ui.separator();
                if item_enabled(ui, state.project.scenes.len() > 1, "Eliminar") {
                    app.studio.fire(Command::DeleteScene { scene: scene.id.clone() });
                }
            });
        }
    });
}

/// Pasa a editar el lienzo donde va a aparecer una escena nueva.
fn follow(app: &mut Workspace, canvas: CanvasChoice) {
    let dual = app.state.project.vertical_scene.is_some();
    app.focus = if dual && canvas.canvas().is_vertical() { Program::Vertical } else { Program::Main };
}

pub fn vertical_switch(app: &mut Workspace, ui: &mut Ui) {
    let state = app.state.clone();
    let feature = state.capabilities.features.iter().find(|f| f.id == "dual_canvas");
    let mut on = state.project.vertical_scene.is_some();
    let response = ui
        .add_enabled(
            on || feature.is_some_and(|f| f.available),
            egui::Checkbox::new(&mut on, "Lienzo vertical a la vez"),
        )
        .on_hover_text(
            "Compone una escena vertical además de la horizontal, para emitir cada una en destinos distintos. \
             Se graba la horizontal.",
        )
        .on_disabled_hover_text("No está disponible en este equipo.");
    if response.changed() {
        // Si hay varias se empieza por la primera: cambiarla es un clic en la lista.
        let project = &state.project;
        let first = project.scenes.iter().find(|s| s.canvas.is_vertical());
        let scene = first.filter(|_| on && !project.active().canvas.is_vertical()).map(|s| s.id.clone());
        app.studio.fire(Command::SetVerticalCanvas { on, scene });
    }
}

fn source_list(app: &mut Workspace, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.label(theme::section("FUENTES"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            add_menu(app, ui, "+ Fuente");
        });
    });
    if app.scene().sources.is_empty() {
        ui.label(theme::small(
            "Aquí aparecerán la pantalla, la cámara, los textos… La primera de la lista queda por encima.",
        ));
        return;
    }
    let state = app.state.clone();
    ScrollArea::vertical().id_salt("fuentes").auto_shrink([false, false]).show(ui, |ui| {
        // De delante hacia atrás, como se ven.
        for source in state.project.on(app.focus).unwrap_or(state.project.active()).sources.iter().rev() {
            ui.horizontal(|ui| {
                let (symbol, name) = if source.visible {
                    (Icon::Visible, format!("Ocultar {}", source.name))
                } else {
                    (Icon::Hidden, format!("Mostrar {}", source.name))
                };
                if icon(ui, symbol, &name).clicked() {
                    let command = Command::SetSourceVisibility { source: source.id.clone(), visible: !source.visible };
                    app.studio.fire(command);
                }
                let selected = app.selected.as_ref() == Some(&source.id);
                let mut text = RichText::new(&source.name);
                if !source.visible {
                    text = text.color(theme::MUTED);
                }
                if state.problems.contains_key(&source.id) {
                    text = text.color(theme::LIVE);
                }
                let row = egui::Button::selectable(selected, (text, egui::Atom::grow()))
                    .min_size(egui::vec2(ui.available_width() - 64.0, 26.0))
                    .truncate();
                let mut response = ui.add(row);
                if let Some(problem) = state.problems.get(&source.id) {
                    response = response.on_hover_text(problem);
                }
                if response.clicked() {
                    app.selected = Some(source.id.clone());
                }
                let order = |ui: &mut Ui, symbol, name: String, order| {
                    if icon(ui, symbol, &name).clicked() {
                        let change = TransformChange { order: Some(order), ..Default::default() };
                        app.studio.fire(Command::UpdateSourceTransform { source: source.id.clone(), change });
                    }
                };
                order(ui, Icon::Up, format!("Traer {} hacia delante", source.name), StackOrder::Forward);
                order(ui, Icon::Down, format!("Enviar {} hacia atrás", source.name), StackOrder::Backward);
            });
        }
    });
}

/// Si este equipo no puede con algo, lo deja en el menú apagado y dice por qué.
fn available(app: &Workspace, ui: &mut Ui, label: &str, feature: &str) -> bool {
    let capabilities = &app.state.capabilities;
    if capabilities.supports(feature) {
        return true;
    }
    let note = capabilities.features.iter().find(|f| f.id == feature).and_then(|f| f.note.clone());
    ui.add_enabled(false, egui::Button::new(label))
        .on_disabled_hover_text(note.unwrap_or_else(|| "No disponible en este equipo.".into()));
    false
}

/// Devuelve si se acaba de abrir.
pub fn add_menu(app: &mut Workspace, ui: &mut Ui, label: &str) -> bool {
    let menu = ui.menu_button(label, |ui| {
        ui.set_min_width(190.0);
        let screen = [
            (SourceType::Display, DeviceKind::Display, "Pantalla", "display_capture"),
            (SourceType::Window, DeviceKind::Window, "Ventana", "window_capture"),
            (SourceType::Camera, DeviceKind::Camera, "Cámara", "camera"),
        ];
        for (kind, device_kind, label, feature) in screen {
            if !available(app, ui, label, feature) {
                continue;
            }
            ui.menu_button(label, |ui| device_menu(app, ui, kind, device_kind));
        }
        ui.separator();
        if item(ui, "Imagen…") {
            let ctx = ui.ctx().clone();
            app.files.open(&ctx, Purpose::AddImage, None, "");
        }
        if item(ui, "Texto") {
            app.add_source(spec(SourceType::Text, |s| {
                s.text = Some("Escribe aquí".into());
                s.placement = Some(Placement::LowerThird);
            }));
        }
        if item(ui, "Color") {
            app.add_source(spec(SourceType::Color, |s| s.color = Some(tramoya_model::Color(40, 40, 48))));
        }
        if available(app, ui, "Página web…", "web_overlays") && item(ui, "Página web…") {
            app.pages.add();
        }
    });
    let opened = menu.response.clicked();
    if opened {
        app.refresh_devices(&[DeviceKind::Display, DeviceKind::Window, DeviceKind::Camera]);
    }
    opened
}

fn device_menu(app: &mut Workspace, ui: &mut Ui, kind: SourceType, device_kind: DeviceKind) {
    ui.set_max_width(360.0);
    let Some(devices) = app.devices.get(&device_kind).cloned() else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Buscando…");
        });
        return;
    };
    if devices.is_empty() {
        ui.label(theme::small("No se ha encontrado ninguna."));
        return;
    }
    ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
        for device in devices {
            if item(ui, &device.name) {
                // La cámara suele ir encima de lo que ya hay.
                let corner = kind == SourceType::Camera && !app.scene().sources.is_empty();
                app.add_source(spec(kind, |s| {
                    s.device = Some(device.id);
                    s.placement = corner.then_some(Placement::BottomRight);
                }));
            }
        }
    });
}
