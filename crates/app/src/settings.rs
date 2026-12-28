//! Ajustes: grabación, emisión, audio, atajos e información.

use eframe::egui::{self, ComboBox, Slider, TextEdit, Ui};
use tramoya_core::{Admin, Command, Secret};
use tramoya_model::{AudioKind, DeviceKind, Program, limits};

use crate::app::Workspace;
use crate::files::Purpose;
use crate::widgets::{Icon, row, symbol};
use crate::{hotkeys, theme};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Recording,
    Streaming,
    Audio,
    Shortcuts,
    About,
}

#[derive(Default)]
pub struct Panel {
    pub open: bool,
    tab: Tab,
    form: Option<Form>,
}

#[derive(Default)]
struct Form {
    id: Option<String>,
    name: String,
    server: String,
    key: String,
    canvas: Program,
    error: Option<String>,
}

impl Panel {
    pub fn show_streaming(&mut self) {
        self.open = true;
        self.tab = Tab::Streaming;
    }
}

pub fn show(app: &mut Workspace, ctx: &egui::Context) {
    let mut open = app.settings.open;
    let window = egui::Window::new("Ajustes")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(560.0)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center());
    window.show(ctx, |ui| {
        ui.set_width(560.0);
        ui.set_min_height(360.0);
        ui.horizontal(|ui| {
            for (tab, label) in [
                (Tab::Recording, "Grabación y vídeo"),
                (Tab::Streaming, "Emisión"),
                (Tab::Audio, "Audio"),
                (Tab::Shortcuts, "Atajos"),
                (Tab::About, "Acerca de"),
            ] {
                ui.selectable_value(&mut app.settings.tab, tab, label);
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().max_height(460.0).show(ui, |ui| match app.settings.tab {
            Tab::Recording => recording(app, ui),
            Tab::Streaming => streaming(app, ui),
            Tab::Audio => audio(app, ui),
            Tab::Shortcuts => shortcuts(app, ui),
            Tab::About => about(app, ui),
        });
    });
    if !open {
        // Una clave a medio escribir no debe quedarse en memoria.
        app.settings.form = None;
    }
    app.settings.open = open;
}

fn recording(app: &mut Workspace, ui: &mut Ui) {
    let state = app.state.clone();
    let dir = &state.settings.recording_dir;
    row(ui, "Carpeta", |ui| {
        ui.add(egui::Label::new(dir.display().to_string()).truncate()).on_hover_text(dir.display().to_string());
    });
    ui.horizontal(|ui| {
        if ui.button("Cambiar…").clicked() {
            let ctx = ui.ctx().clone();
            app.files.open(&ctx, Purpose::RecordingFolder, Some(dir), "");
        }
        if ui.button("Abrir carpeta").clicked() {
            let _ = std::fs::create_dir_all(dir);
            let _ = open::that_detached(dir);
        }
    });
    ui.label(theme::small("Se graba en MP4 híbrido: si el equipo se apaga a mitad, lo grabado se puede reproducir."));
    ui.add_space(8.0);

    let mut encoding = state.settings.encoding.clone();
    row(ui, "Codificador", |ui| {
        let encoders = &state.capabilities.video_encoders;
        let current = encoding.encoder.as_ref().and_then(|id| encoders.iter().find(|e| e.id == *id));
        let text = current.map_or("Automático", |e| e.name);
        ComboBox::from_id_salt("codificador").width(260.0).selected_text(text).show_ui(ui, |ui| {
            ui.selectable_value(&mut encoding.encoder, None, "Automático (el mejor disponible)");
            for e in encoders {
                ui.selectable_value(&mut encoding.encoder, Some(e.id.clone()), e.name);
            }
        });
    });
    row(ui, "Calidad", |ui| {
        // El valor interno va al revés: menor es mejor.
        let mut quality = 51 - encoding.recording_quality.min(51);
        ui.add(Slider::new(&mut quality, 15..=40).show_value(false)).accessible_name("Calidad de la grabación");
        encoding.recording_quality = 51 - quality;
        ui.label(theme::small(match quality {
            0..=22 => "Archivos pequeños",
            23..=30 => "Equilibrada",
            _ => "Alta, archivos grandes",
        }));
    });
    let busy = !state.recording.is_idle() || !state.streaming.is_idle();
    row(ui, "Fotogramas", |ui| {
        ui.add_enabled_ui(!busy, |ui| {
            for fps in limits::FPS {
                if ui.selectable_label(state.project.fps == fps, fps.to_string()).clicked() {
                    app.studio.fire(Command::UpdateProject { name: None, fps: Some(fps) });
                }
            }
        });
        ui.label(theme::small("por segundo"));
    });
    if encoding != state.settings.encoding {
        app.studio.fire_admin(Admin::SetEncoding(encoding));
    }
}

fn streaming(app: &mut Workspace, ui: &mut Ui) {
    let state = app.state.clone();
    if state.destinations.is_empty() && app.settings.form.is_none() {
        ui.label("Añade un destino con la dirección RTMP y la clave que te da tu plataforma.");
    }
    let several = state.destinations.len() > 1;
    if several {
        ui.label(theme::small("Se emite a la vez en los marcados. Cada uno recibe el lienzo que elijas en «Cambiar»."));
    }
    for d in &state.destinations {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                let mut on = d.selected;
                if !several {
                    ui.label(&d.name);
                } else if ui.checkbox(&mut on, &d.name).changed() {
                    app.studio.fire_admin(Admin::SelectDestination { id: d.id.clone(), selected: on });
                }
                ui.label(theme::small(&d.host));
                if d.canvas == Program::Vertical {
                    ui.label(theme::small("· vertical"));
                }
                if !d.encrypted {
                    ui.colored_label(theme::WARN, "sin cifrar");
                }
                if !d.has_key {
                    ui.colored_label(theme::LIVE, "falta la clave");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Eliminar").clicked() {
                        app.studio.fire_admin(Admin::DeleteDestination(d.id.clone()));
                    }
                    if ui.button("Cambiar").clicked() {
                        let server =
                            state.settings.destinations.iter().find(|x| x.id == d.id).map(|x| x.server.clone());
                        app.settings.form = Some(Form {
                            id: Some(d.id.clone()),
                            name: d.name.clone(),
                            server: server.unwrap_or_default(),
                            canvas: d.canvas,
                            ..Form::default()
                        });
                    }
                });
            });
        });
    }
    match &mut app.settings.form {
        None => {
            if ui.button("Añadir destino").clicked() {
                app.settings.form = Some(Form::default());
            }
        }
        Some(form) => {
            let mut close = false;
            ui.group(|ui| {
                row(ui, "Nombre", |ui| {
                    ui.add(
                        TextEdit::singleline(&mut form.name)
                            .hint_text("Twitch, YouTube…")
                            .char_limit(limits::NAME_CHARS),
                    );
                });
                row(ui, "Servidor", |ui| {
                    ui.add(TextEdit::singleline(&mut form.server).hint_text("rtmps://…").desired_width(340.0));
                });
                row(ui, "Clave", |ui| {
                    let hint = if form.id.is_some() { "Déjala vacía para no cambiarla" } else { "Clave de emisión" };
                    ui.add(TextEdit::singleline(&mut form.key).password(true).hint_text(hint).desired_width(340.0));
                });
                row(ui, "Recibe", |ui| {
                    ui.selectable_value(&mut form.canvas, Program::Main, "Lienzo principal");
                    ui.selectable_value(&mut form.canvas, Program::Vertical, "Lienzo vertical");
                });
                ui.label(theme::small(
                    "La clave se guarda en el almacén seguro del sistema. Los asistentes no pueden verla.",
                ));
                if let Some(e) = &form.error {
                    ui.colored_label(theme::LIVE, e);
                }
                ui.horizontal(|ui| {
                    if ui.add(theme::primary("Guardar destino")).clicked() {
                        let key = std::mem::take(&mut form.key);
                        let save = Admin::SaveDestination {
                            id: form.id.clone(),
                            name: form.name.clone(),
                            server: form.server.clone(),
                            key: (!key.is_empty()).then(|| Secret::new(key.trim())),
                            canvas: form.canvas,
                        };
                        match app.studio.admin(save) {
                            Ok(_) => close = true,
                            Err(e) => {
                                form.error = Some(e.message);
                                form.key = key;
                            }
                        }
                    }
                    close |= ui.button("Cancelar").clicked();
                });
            });
            if close {
                app.settings.form = None;
            }
        }
    }
    ui.add_space(8.0);
    let mut encoding = state.settings.encoding.clone();
    row(ui, "Vídeo", |ui| {
        let slider = Slider::new(&mut encoding.stream_bitrate_kbps, 1000..=20_000).step_by(250.0).suffix(" kbps");
        ui.add(slider).accessible_name("Tasa de bits de vídeo");
    });
    let count = state.destinations.iter().filter(|d| d.selected).count();
    if count > 1 {
        row(ui, "", |ui| {
            ui.label(theme::small(format!("Con {count} destinos hacen falta {} de subida.", encoding.upload(count))));
        });
    }
    row(ui, "Audio", |ui| {
        for rate in [96, 128, 160, 192, 256, 320] {
            ui.selectable_value(&mut encoding.audio_bitrate_kbps, rate, rate.to_string());
        }
        ui.label(theme::small("kbps"));
    });
    if encoding != state.settings.encoding {
        app.studio.fire_admin(Admin::SetEncoding(encoding));
    }
}

fn audio(app: &mut Workspace, ui: &mut Ui) {
    let state = app.state.clone();
    ui.label(theme::small("El mezclador es del proyecto: no cambia al cambiar de escena."));
    for input in &state.project.audio {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label(&input.name);
                let devices = app.devices.get(&input.kind.device_kind()).cloned().unwrap_or_default();
                let name = match &input.device {
                    None => "Predeterminado del sistema".to_owned(),
                    Some(id) => devices.iter().find(|d| d.id == *id).map_or("No conectado".into(), |d| d.name.clone()),
                };
                let mut chosen = None;
                ComboBox::from_id_salt(&input.id).width(260.0).truncate().selected_text(name).show_ui(ui, |ui| {
                    if ui.selectable_label(input.device.is_none(), "Predeterminado del sistema").clicked() {
                        chosen = Some(None);
                    }
                    for d in &devices {
                        if ui.selectable_label(input.device.as_ref() == Some(&d.id), &d.name).clicked() {
                            chosen = Some(Some(d.id.clone()));
                        }
                    }
                });
                if chosen.is_some() {
                    app.studio.fire(Command::UpdateAudioInput { input: input.id.clone(), name: None, device: chosen });
                }
                if ui.button("Quitar").clicked() {
                    app.studio.fire(Command::RemoveAudioInput { input: input.id.clone() });
                }
            });
        });
    }
    ui.horizontal(|ui| {
        let room = state.project.audio.len() < limits::AUDIO_INPUTS;
        for (kind, label) in
            [(AudioKind::Microphone, "Añadir micrófono"), (AudioKind::SystemAudio, "Añadir audio del sistema")]
        {
            if ui.add_enabled(room, egui::Button::new(label)).clicked() {
                app.studio.fire(Command::AddAudioInput { kind, device: None });
            }
        }
        if ui.button("Actualizar lista").clicked() {
            app.refresh_devices(&[DeviceKind::Microphone, DeviceKind::SystemAudio]);
        }
    });
    ui.label(theme::small(
        "Con altavoces, el micrófono puede recoger el audio del sistema: usa auriculares para evitar el eco.",
    ));
}

fn shortcuts(app: &mut Workspace, ui: &mut Ui) {
    let mut global = app.state.settings.global_shortcuts;
    if ui.checkbox(&mut global, "Atajos globales, aunque Tramoya no esté delante").changed() {
        app.studio.fire_admin(Admin::SetGlobalShortcuts(global));
    }
    if let Some(problem) = &app.hotkeys.problem {
        ui.colored_label(theme::WARN, problem);
    }
    ui.add_space(6.0);
    egui::Grid::new("atajos").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
        for (keys, action) in [
            (hotkeys::RECORD, "Empezar o detener la grabación (global)"),
            (hotkeys::MUTE, "Silenciar o activar los micrófonos (global)"),
            ("Ctrl+R / Ctrl+M", "Lo mismo, con la ventana delante"),
            ("Ctrl+1 … Ctrl+9", "Cambiar de escena"),
            ("Ctrl+Z / Ctrl+Y", "Deshacer y rehacer"),
            ("Flechas / Mayús+flechas", "Mover la fuente 1 o 10 píxeles"),
            ("Ctrl+H", "Mostrar u ocultar la fuente"),
            ("Supr", "Quitar la fuente"),
        ] {
            ui.monospace(keys);
            ui.label(action);
            ui.end_row();
        }
    });
}

fn about(app: &mut Workspace, ui: &mut Ui) {
    let c = &app.state.capabilities;
    ui.heading(format!("Tramoya {}", env!("CARGO_PKG_VERSION")));
    ui.label("Software libre con licencia GPL-3.0-or-later. Usa libobs, el motor de OBS Studio (GPL-2.0-or-later).");
    ui.label(theme::small("No es un producto de OBS Project ni de Midulive, ni está respaldado por ellos."));
    ui.add_space(6.0);
    ui.label(format!("Motor: {} · {} · {}", c.engine, c.platform, c.graphics.as_deref().unwrap_or("sin gráficos")));
    ui.add_space(6.0);
    ui.label(theme::section("EN ESTE EQUIPO"));
    for f in &c.features {
        ui.horizontal_wrapped(|ui| {
            let (icon, color) = if f.available { (Icon::Check, theme::GOOD) } else { (Icon::Dash, theme::MUTED) };
            symbol(ui, icon, color);
            ui.label(f.label);
            if let Some(note) = &f.note {
                ui.label(theme::small(note));
            }
        });
    }
}
