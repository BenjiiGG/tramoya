//! Última comprobación antes de salir en directo.

use crossbeam_channel::Receiver;
use eframe::egui::{self, Ui};
use tramoya_core::{Admin, Check, CheckLevel, Command, CommandError, Purpose, Reply, Report, StudioHandle, quoted};

use tramoya_model::{Program, SceneId};

use crate::app::Workspace;
use crate::widgets::{Icon, symbol};
use crate::{scenes, theme};

#[derive(Default)]
pub struct Panel {
    open: bool,
    asking: Option<Receiver<Result<Reply, CommandError>>>,
    report: Option<Report>,
    /// Destinos y escenas a los que se refiere la comprobación.
    checked: Option<(Vec<String>, SceneId, Option<SceneId>)>,
}

impl Panel {
    pub fn open(&mut self) {
        *self = Self { open: true, ..Self::default() };
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    fn check(&mut self, studio: &StudioHandle) {
        self.report = None;
        self.asking = Some(studio.send(Command::ValidateSetup { purpose: Purpose::Streaming }));
    }
}

pub fn checks(ui: &mut Ui, checks: &[Check]) {
    for check in checks {
        let (icon, color) = match check.level {
            CheckLevel::Ok => (Icon::Check, theme::GOOD),
            CheckLevel::Warning => (Icon::Warning, theme::WARN),
            CheckLevel::Error => (Icon::Cross, theme::LIVE),
        };
        ui.horizontal_wrapped(|ui| {
            symbol(ui, icon, color);
            ui.label(&check.label);
            if let Some(detail) = &check.detail {
                ui.label(theme::small(detail));
            }
        });
    }
}

pub fn show(app: &mut Workspace, ctx: &egui::Context) {
    if !app.live.open {
        return;
    }
    if let Some(Ok(answer)) = app.live.asking.as_ref().map(Receiver::try_recv) {
        app.live.asking = None;
        match answer {
            Ok(Reply::Report(report)) => app.live.report = Some(report),
            Ok(_) => {}
            Err(e) => app.fail(e),
        }
    }
    let state = app.state.clone();
    let is_live = |id: &str| state.streams.iter().any(|s| s.destination == id && !s.state.is_idle());
    let chosen: Vec<_> = state.destinations.iter().filter(|d| d.selected && !is_live(&d.id)).collect();
    let ids: Vec<String> = chosen.iter().map(|d| d.id.clone()).collect();
    let project = &state.project;
    let subject = (ids.clone(), project.active_scene.clone(), project.vertical_scene.clone());
    if app.live.checked.as_ref() != Some(&subject) {
        app.live.checked = Some(subject);
        app.live.check(&app.studio);
    }
    let mut close = false;
    let response = egui::Modal::new(egui::Id::unique("emitir")).show(ctx, |ui| {
        ui.set_width(460.0);
        ui.heading("Emitir en directo");
        // Con muchos destinos no cabe todo: los botones se quedan siempre a la vista.
        let height = (ctx.content_rect().height() - 150.0).max(120.0);
        let ready = egui::ScrollArea::vertical()
            .max_height(height)
            .show(ui, |ui| {
                if state.destinations.len() > 1 {
                    for d in &state.destinations {
                        ui.horizontal(|ui| {
                            let live = is_live(&d.id);
                            let mut on = d.selected || live;
                            if ui.add_enabled(!live, egui::Checkbox::new(&mut on, &d.name)).changed() {
                                app.studio.fire_admin(Admin::SelectDestination { id: d.id.clone(), selected: on });
                            }
                            ui.label(theme::small(if live { "ya en directo" } else { &d.host }));
                            if d.canvas == Program::Vertical {
                                ui.label(theme::small("· vertical"));
                            }
                        });
                    }
                    ui.add_space(4.0);
                }
                for program in [Program::Main, Program::Vertical] {
                    let receives = chosen.iter().filter(|d| project.provides(d.canvas) == Some(program));
                    let names: Vec<String> = receives.map(|d| d.name.clone()).collect();
                    if let Some(scene) = project.on(program).filter(|_| !names.is_empty()) {
                        ui.label(format!("La escena «{}» se verá públicamente en {}.", scene.name, quoted(&names)));
                    }
                }
                if chosen.iter().any(|d| project.provides(d.canvas).is_none()) {
                    scenes::vertical_switch(app, ui);
                }
                ui.add_space(6.0);
                match &app.live.report {
                    Some(report) => {
                        checks(ui, &report.checks);
                        report.ready
                    }
                    None => {
                        ui.spinner();
                        false
                    }
                }
            })
            .inner;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(ready && !chosen.is_empty(), theme::danger("Emitir ahora")).clicked() {
                app.studio.fire(Command::StartStreaming { destinations: Some(ids.clone()) });
                close = true;
            }
            if ui.button("Cancelar").clicked() {
                close = true;
            }
            if ui.button("Comprobar otra vez").clicked() {
                app.live.check(&app.studio);
            }
            if ui.button("Destinos…").clicked() {
                app.settings.show_streaming();
                close = true;
            }
        });
    });
    if close || response.should_close() {
        app.live.open = false;
    }
}
