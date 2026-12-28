//! Escenas en JSON sin conector: pegar, validar, ver cómo quedarán y aplicar.

use crossbeam_channel::Receiver;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2,
};
use tramoya_core::{Admin, Command, CommandError, ImportMode, Reply, StudioHandle};
use tramoya_model::exchange::{ImportPlan, Issue};
use tramoya_model::{Scene, SourceKind};

use crate::app::Workspace;
use crate::files::Purpose;
use crate::theme;

type Answer = Receiver<Result<Reply, CommandError>>;

#[derive(Default)]
pub struct Panel {
    open: bool,
    text: String,
    exported: String,
    /// Texto al que corresponde `plan`: si cambia, hay que validar otra vez.
    checked: String,
    plan: Option<Result<ImportPlan, String>>,
    checking: Option<Answer>,
    exporting: Option<Answer>,
}

impl Panel {
    pub fn open(&mut self, studio: &StudioHandle) {
        self.open = true;
        self.exporting = Some(studio.send(Command::ExportScenes));
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn exported(&self) -> &str {
        &self.exported
    }

    pub fn load(&mut self, text: String, studio: &StudioHandle) {
        self.text = text;
        self.check(studio);
    }

    fn check(&mut self, studio: &StudioHandle) {
        self.checked = self.text.clone();
        self.plan = None;
        self.checking = Some(studio.send(Command::PlanImport { json: self.text.clone() }));
    }

    fn receive(&mut self) {
        if let Some(Ok(answer)) = self.checking.as_ref().map(Receiver::try_recv) {
            self.checking = None;
            self.plan = match answer {
                Ok(Reply::Import(plan)) => Some(Ok(plan)),
                Ok(_) => None,
                Err(e) => Some(Err(e.message)),
            };
        }
        if let Some(Ok(answer)) = self.exporting.as_ref().map(Receiver::try_recv) {
            self.exporting = None;
            if let Ok(Reply::Exported { json }) = answer {
                self.exported = json;
            }
        }
    }
}

pub fn show(app: &mut Workspace, ctx: &egui::Context) {
    app.import.receive();
    let mut open = app.import.open;
    let window = egui::Window::new("Escenas en JSON")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center());
    let mut applied = false;
    window.show(ctx, |ui| {
        ui.set_width(640.0);
        ui.label(theme::small(
            "Pide a cualquier asistente un JSON «tramoya-scenes» (el formato está en la documentación), pégalo y \
             comprueba el resultado. Importar solo crea escenas: no ejecuta nada ni empieza a grabar o a emitir.",
        ));
        let editor =
            TextEdit::multiline(&mut app.import.text).code_editor().desired_rows(9).desired_width(f32::INFINITY);
        egui::ScrollArea::vertical().id_salt("json").max_height(190.0).show(ui, |ui| {
            ui.add(editor.hint_text("Pega aquí el JSON")).accessible_name("JSON de escenas");
        });
        ui.horizontal(|ui| {
            let ready = !app.import.text.trim().is_empty();
            if ui.add_enabled(ready, theme::primary("Validar y previsualizar")).clicked() {
                app.import.check(&app.studio);
            }
            if ui.button("Abrir archivo…").clicked() {
                app.files.open(ui.ctx(), Purpose::ImportScenes, None, "");
            }
            ui.separator();
            let has_export = !app.import.exported.is_empty();
            if ui.add_enabled(has_export, egui::Button::new("Copiar mis escenas")).clicked() {
                ui.ctx().copy_text(app.import.exported.clone());
            }
            if ui.add_enabled(has_export, egui::Button::new("Exportar…")).clicked() {
                app.files.open(ui.ctx(), Purpose::ExportScenes, None, "escenas.json");
            }
        });
        let sources = app.state.project.scenes.iter().flat_map(|s| &s.sources);
        if sources.into_iter().any(|s| s.kind.page().is_some()) {
            ui.label(theme::small(
                "Al copiar o exportar, tus páginas web van con su dirección entera, que puede llevar una clave.",
            ));
        }
        if app.import.text == app.import.checked {
            applied = result(app, ui);
        }
    });
    app.import.open = open && !applied;
    if applied {
        app.import.text.clear();
        app.import.plan = None;
    }
}

fn result(app: &mut Workspace, ui: &mut Ui) -> bool {
    let plan = match &app.import.plan {
        None => return false,
        Some(Err(e)) => {
            ui.colored_label(theme::LIVE, e);
            return false;
        }
        Some(Ok(plan)) => plan.clone(),
    };
    egui::ScrollArea::vertical().id_salt("resultado").max_height(260.0).show(ui, |ui| {
        issues(ui, &plan.errors, theme::LIVE);
        issues(ui, &plan.warnings, theme::WARN);
        ui.horizontal_wrapped(|ui| {
            for scene in &plan.scenes {
                ui.vertical(|ui| {
                    sketch(ui, scene);
                    ui.label(theme::small(&scene.name));
                });
            }
        });
    });
    let mut applied = false;
    ui.horizontal(|ui| {
        let valid = plan.errors.is_empty();
        let mut apply = |ui: &mut Ui, button: egui::Button, mode| {
            if ui.add_enabled(valid, button).clicked() {
                match app.studio.admin(Admin::ApplyImport { json: app.import.checked.clone(), mode }) {
                    Ok(_) => applied = true,
                    Err(e) => app.fail(e),
                }
            }
        };
        apply(ui, theme::primary("Añadir a mi proyecto"), ImportMode::Append);
        apply(ui, egui::Button::new("Sustituir mis escenas"), ImportMode::Replace);
        if valid {
            ui.label(theme::small("Se puede deshacer con Ctrl+Z."));
        }
    });
    applied
}

fn issues(ui: &mut Ui, issues: &[Issue], color: Color32) {
    for issue in issues {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(color, &issue.message);
            ui.monospace(&issue.path);
        });
        for option in &issue.options {
            ui.label(theme::small(format!("   · {}", option.name)));
        }
    }
}

/// Esquema de la escena. No abre dispositivos ni archivos: todavía no es nada.
fn sketch(ui: &mut Ui, scene: &Scene) {
    let (w, h) = (scene.canvas.width as f32, scene.canvas.height as f32);
    let scale = (190.0 / w).min(130.0 / h);
    let (rect, _) = ui.allocate_exact_size(vec2(w, h) * scale, Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, Color32::BLACK);
    for source in scene.sources.iter().filter(|s| s.visible) {
        let t = source.transform;
        let min = rect.min + vec2(t.x, t.y) * scale;
        let area = Rect::from_min_size(min, vec2(t.width, t.height) * scale);
        let fill = match &source.kind {
            SourceKind::Display { .. } | SourceKind::Window { .. } => Color32::from_rgb(0x2C, 0x3E, 0x57),
            SourceKind::Camera { .. } => Color32::from_rgb(0x4F, 0x3A, 0x57),
            SourceKind::Image { .. } => Color32::from_rgb(0x2F, 0x4F, 0x43),
            SourceKind::Text { .. } => Color32::from_rgb(0x57, 0x4A, 0x2C),
            SourceKind::Color { color } => crate::widgets::to_egui(*color),
            SourceKind::Web { .. } => Color32::from_rgb(0x2B, 0x50, 0x57),
        };
        painter.rect_filled(area, CornerRadius::ZERO, fill);
        painter.rect_stroke(area, CornerRadius::ZERO, Stroke::new(1.0, theme::LINE), StrokeKind::Inside);
        let at = pos2(area.left() + 4.0, area.top() + 3.0);
        painter.with_clip_rect(area.intersect(rect)).text(
            at,
            Align2::LEFT_TOP,
            &source.name,
            FontId::proportional(10.0),
            theme::TEXT,
        );
    }
}
