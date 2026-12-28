use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Key, Layout, Margin, Modifiers, RichText, Stroke, Ui, vec2,
};
use tramoya_core::{
    Admin, Command, CommandError, Notice, NoticeLevel, OutputState, Reply, Snapshot, SourceChange, StudioHandle,
    TransformChange,
};
use tramoya_model::exchange::{Device, SourceSpec};
use tramoya_model::{DeviceKind, Program, Scene, Source, SourceId};

use crate::canvas::{self, Canvas};
use crate::files::{FilePicker, Purpose};
use crate::hotkeys::{self, Hotkeys};
use crate::widgets::{Drafts, clock, duration, item, until_next_second};
use crate::{assistants, import, inspector, live, mixer, native, pages, scenes, settings, theme};

const TOAST: Duration = Duration::from_secs(7);

struct Toast {
    notice: Notice,
    until: Instant,
}

/// La ventana con el estudio en marcha.
pub struct Workspace {
    pub studio: StudioHandle,
    pub(crate) state: Arc<Snapshot>,
    /// Lienzo que se está editando: el de la lista de fuentes y las propiedades.
    pub(crate) focus: Program,
    pub(crate) selected: Option<SourceId>,
    pub(crate) drafts: Drafts,
    pub(crate) devices: HashMap<DeviceKind, Vec<Device>>,
    asking: Vec<Receiver<Result<Reply, CommandError>>>,
    pub(crate) files: FilePicker,
    pub(crate) hotkeys: Hotkeys,
    canvases: [Canvas; 2],
    pub(crate) meters: mixer::Meters,
    /// Dónde puede pintar el motor por su cuenta. Sin ella, la imagen pasa por la interfaz.
    pub(crate) window: Option<native::Parent>,
    pub(crate) settings: settings::Panel,
    pub(crate) assistants: assistants::Panel,
    pub(crate) import: import::Panel,
    pub(crate) pages: pages::Panel,
    pub(crate) live: live::Panel,
    toasts: Vec<Toast>,
    confirm_exit: bool,
}

impl Workspace {
    /// Sin atajos globales: para pruebas y para sistemas que no los permiten.
    pub fn without_global_shortcuts(studio: StudioHandle, ctx: &egui::Context) -> Self {
        Self::new(studio, Hotkeys::disabled(), ctx)
    }

    pub(crate) fn new(studio: StudioHandle, hotkeys: Hotkeys, ctx: &egui::Context) -> Self {
        let repaint = ctx.clone();
        studio.set_waker(move || repaint.request_repaint());
        for program in [Program::Main, Program::Vertical] {
            let (repaint, preview) = (ctx.clone(), studio.preview(program));
            preview.set_waker(move || repaint.request_repaint());
            preview.set_enabled(true);
        }
        let meters = mixer::Meters::default();
        studio.set_meters(meters.sink());
        Self {
            meters,
            state: studio.snapshot(),
            studio,
            focus: Program::Main,
            selected: None,
            drafts: Drafts::default(),
            devices: HashMap::new(),
            asking: Vec::new(),
            files: FilePicker::default(),
            hotkeys,
            canvases: Default::default(),
            window: None,
            settings: settings::Panel::default(),
            assistants: assistants::Panel::default(),
            import: import::Panel::default(),
            pages: pages::Panel::default(),
            live: live::Panel::default(),
            toasts: Vec::new(),
            confirm_exit: false,
        }
    }

    /// La escena del lienzo que se está editando.
    pub(crate) fn scene(&self) -> &Scene {
        let project = &self.state.project;
        project.on(self.focus).unwrap_or_else(|| project.active())
    }

    /// Enseña una escena en su lienzo y pasa a editarla.
    pub(crate) fn go_to(&mut self, scene: &Scene) {
        let program = self.state.project.program_for(scene);
        if self.state.project.on(program).is_none_or(|s| s.id != scene.id) {
            self.studio.fire(Command::SetActiveScene { scene: scene.id.clone() });
        }
        self.focus = program;
    }

    pub(crate) fn selected_source(&self) -> Option<&Source> {
        let id = self.selected.as_ref()?;
        self.scene().sources.iter().find(|s| &s.id == id)
    }

    /// Pide los dispositivos de verdad, sin congelar la ventana mientras llegan.
    pub(crate) fn refresh_devices(&mut self, kinds: &[DeviceKind]) {
        self.asking.extend(kinds.iter().map(|&kind| self.studio.send(Command::ListDevices { kind })));
    }

    pub(crate) fn add_source(&mut self, source: SourceSpec) {
        let scene = Some(self.scene().id.clone());
        self.asking.push(self.studio.send(Command::AddSource { scene, source }));
    }

    /// Como `studio.fire`, pero si falla se dice.
    pub(crate) fn change_source(&mut self, source: SourceId, change: SourceChange) {
        self.asking.push(self.studio.send(Command::UpdateSource { source, change }));
    }

    pub(crate) fn toast(&mut self, notice: Notice) {
        self.toasts.push(Toast { notice, until: Instant::now() + TOAST });
    }

    pub(crate) fn fail(&mut self, e: CommandError) {
        let text = e.hint.map_or(e.message.clone(), |h| format!("{} {h}", e.message));
        self.toast(Notice::error(text));
    }

    fn receive(&mut self) {
        for notice in self.studio.take_notices() {
            self.toast(notice);
        }
        let mut answers = Vec::new();
        self.asking.retain(|rx| match rx.try_recv() {
            Ok(answer) => {
                answers.push(answer);
                false
            }
            Err(e) => e.is_empty(),
        });
        // Después de las respuestas: así incluye lo que acaban de crear.
        self.state = self.studio.snapshot();
        for answer in answers {
            match answer {
                Ok(Reply::Devices { kind, devices }) => {
                    self.devices.insert(kind, devices);
                }
                Ok(Reply::Source(source)) => self.selected = Some(source.id),
                Ok(_) => {}
                Err(e) => self.fail(e),
            }
        }
        while let Some((purpose, path)) = self.files.poll() {
            match purpose {
                Purpose::AddImage => {
                    let path = path.to_string_lossy().into_owned();
                    self.add_source(scenes::spec(tramoya_model::exchange::SourceType::Image, |s| s.path = Some(path)));
                }
                Purpose::RecordingFolder => self.studio.fire_admin(Admin::SetRecordingDir(path)),
                Purpose::OpenProject => self.studio.fire_admin(Admin::OpenProject(path)),
                Purpose::SaveProject => self.studio.fire_admin(Admin::SaveProjectAs(path)),
                Purpose::ImportScenes => match std::fs::read_to_string(&path) {
                    Ok(text) => self.import.load(text, &self.studio),
                    Err(e) => self.toast(Notice::error(format!("No se pudo leer el archivo: {e}"))),
                },
                Purpose::ExportScenes => {
                    let saved = tramoya_model::write_atomic(&path, self.import.exported().as_bytes());
                    self.toast(match saved {
                        Ok(()) => Notice::success(format!("Escenas guardadas en {}", path.display())),
                        Err(e) => Notice::error(format!("No se pudo guardar: {e}")),
                    });
                }
            }
        }
        if self.state.project.on(self.focus).is_none() {
            self.focus = Program::Main;
        }
        if self.selected_source().is_none() {
            self.selected = None;
        }
    }

    /// Antes de cerrar el motor y la ventana, que los dos tienen parte en ellas.
    pub(crate) fn close_previews(&mut self) {
        for program in [Program::Main, Program::Vertical] {
            self.canvases[program as usize].close_native(&self.studio.preview(program));
        }
        self.meters.keep(&[]);
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        self.receive();
        self.hotkeys.set_enabled(self.state.settings.global_shortcuts);
        let ctx = ui.ctx().clone();
        // Minimizada no hay nadie mirando: se ahorra leer la imagen de la GPU.
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        for program in [Program::Main, Program::Vertical] {
            let feed = self.studio.preview(program);
            feed.set_enabled(!minimized && !self.canvases[program as usize].is_native());
            feed.set_presenting(!minimized);
        }
        let running = !self.state.recording.is_idle() || !self.state.streaming.is_idle();
        if !self.toasts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        } else if running {
            ctx.request_repaint_after(until_next_second());
        }
        if running && ctx.input(|i| i.viewport().close_requested()) && !self.confirm_exit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_exit = true;
        }
        self.shortcuts(&ctx);

        let bar = Frame::new().fill(theme::PANEL).inner_margin(Margin::symmetric(12, 8));
        egui::Panel::top("barra").frame(bar).show(ui, |ui| self.top_bar(ui));
        let mixer = egui::Panel::bottom("mezclador").frame(bar).show(ui, |ui| mixer::show(self, ui)).response.rect;
        let side = Frame::new().fill(theme::PANEL).inner_margin(Margin::same(12));
        egui::Panel::left("escenas")
            .frame(side)
            .default_size(230.0)
            .size_range(200.0..=340.0)
            .show(ui, |ui| scenes::show(self, ui));
        egui::Panel::right("propiedades")
            .frame(side)
            .default_size(270.0)
            .size_range(250.0..=380.0)
            .show(ui, |ui| inspector::show(self, ui));
        egui::CentralPanel::default().frame(Frame::new().fill(theme::BG).inner_margin(Margin::same(16))).show(
            ui,
            |ui| {
                let mut canvases = std::mem::take(&mut self.canvases);
                canvas::show(&mut canvases, self, ui);
                self.canvases = canvases;
            },
        );

        settings::show(self, &ctx);
        assistants::show(self, &ctx);
        import::show(self, &ctx);
        pages::show(self, &ctx);
        live::show(self, &ctx);
        self.exit_dialog(&ctx);
        // La última: es la que no puede quedar tapada.
        assistants::show_question(self, &ctx);
        self.show_toasts(&ctx, mixer.height());
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Tramoya").size(16.0).strong().color(theme::ACCENT));
            ui.add_space(4.0);
            ui.menu_button("Proyecto", |ui| self.project_menu(ui));
            let title = RichText::new(&self.state.project.name).color(theme::MUTED);
            ui.label(title).on_hover_text(self.state.project_path.display().to_string());
            let saved = if self.state.unsaved { "Guardando…" } else { "Guardado" };
            ui.label(RichText::new(saved).small().color(theme::MUTED));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Ajustes").clicked() {
                    self.settings.open = true;
                    self.refresh_devices(&[DeviceKind::Microphone, DeviceKind::SystemAudio]);
                }
                let on = self.state.settings.assistants_enabled;
                let label = if on { "Asistentes: activos" } else { "Asistentes" };
                if ui.button(label).clicked() {
                    self.assistants.open = true;
                }
                if ui.add_enabled(self.state.can_redo, egui::Button::new("Rehacer")).on_hover_text("Ctrl+Y").clicked() {
                    self.studio.fire(Command::Redo);
                }
                if ui.add_enabled(self.state.can_undo, egui::Button::new("Deshacer")).on_hover_text("Ctrl+Z").clicked()
                {
                    self.studio.fire(Command::Undo);
                }
                ui.add_space(8.0);
                self.output_state(ui);
            });
        });
        if let Some(e) = &self.state.engine_error {
            ui.colored_label(theme::LIVE, format!("El motor de vídeo no está disponible: {e}"));
        }
    }

    fn output_state(&self, ui: &mut Ui) {
        let pill = |ui: &mut Ui, text: String, color| {
            Frame::new()
                .fill(theme::BG)
                .stroke(Stroke::new(1.0, color))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(9, 3))
                .show(ui, |ui| ui.label(RichText::new(text).strong().color(color)));
        };
        if let OutputState::Active { since, .. } = &self.state.recording {
            let limit = self.state.recording_limit.map(|s| format!(" de {}", clock(s.into()))).unwrap_or_default();
            pill(ui, format!("REC {}{limit}", duration(*since)), theme::LIVE);
        }
        if let OutputState::Active { since, reconnecting } = &self.state.streaming {
            if *reconnecting {
                pill(ui, "Reconectando…".into(), theme::WARN);
            } else {
                pill(ui, format!("EN DIRECTO {}", duration(*since)), theme::LIVE);
            }
        }
        let lost = self.state.stats.streams.iter().map(|s| s.loss()).fold(0.0, f32::max);
        if lost > 0.0 {
            ui.label(theme::small(format!("{:.1} % perdido en la red", 100.0 * lost)));
        }
        let skipped = self.state.stats.skipped();
        let running = !self.state.recording.is_idle() || !self.state.streaming.is_idle();
        if running && skipped >= 0.005 {
            ui.colored_label(theme::WARN, format!("{:.1} % de fotogramas saltados", 100.0 * skipped)).on_hover_text(
                "El equipo no da abasto y el vídeo irá a tirones. Prueba con menos fotogramas por segundo, \
                 apaga el lienzo vertical o elige un codificador de la tarjeta gráfica.",
            );
        }
    }

    fn project_menu(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let current = self.state.project_path.parent().map(ToOwned::to_owned);
        if item(ui, "Nuevo") {
            self.studio.fire_admin(Admin::NewProject { name: "Proyecto nuevo".into() });
        }
        if item(ui, "Abrir…") {
            self.files.open(&ctx, Purpose::OpenProject, current.as_deref(), "");
        }
        if item(ui, "Guardar como…") {
            let name = format!("{}.json", self.state.project.name);
            self.files.open(&ctx, Purpose::SaveProject, current.as_deref(), &name);
        }
        ui.separator();
        if item(ui, "Importar o exportar escenas (JSON)…") {
            self.import.open(&self.studio);
        }
        ui.separator();
        let id = ui.make_persistent_id("nombre del proyecto");
        let name = self.state.project.name.clone();
        ui.label(theme::small("Nombre"));
        let edited = self.drafts.text(ui, id, &name, |text, ui| {
            ui.add(egui::TextEdit::singleline(text).id(id).desired_width(200.0).char_limit(80))
        });
        if let Some(name) = edited.filter(|n| !n.trim().is_empty()) {
            self.studio.fire(Command::UpdateProject { name: Some(name), fps: None });
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        const DIGITS: [Key; 9] =
            [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if pressed(Modifiers::COMMAND, Key::R) {
            hotkeys::toggle_recording(&self.studio);
        }
        if pressed(Modifiers::COMMAND, Key::M) {
            hotkeys::toggle_microphones(&self.studio);
        }
        let state = self.state.clone();
        for (key, scene) in DIGITS.into_iter().zip(&state.project.scenes) {
            if pressed(Modifiers::COMMAND, key) {
                self.go_to(scene);
            }
        }
        // Mientras se escribe, Supr y las flechas son del texto.
        if ctx.egui_wants_keyboard_input() || self.dialog_open() {
            return;
        }
        if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || pressed(Modifiers::COMMAND, Key::Y) {
            self.studio.fire(Command::Redo);
        }
        if pressed(Modifiers::COMMAND, Key::Z) {
            self.studio.fire(Command::Undo);
        }
        let Some(source) = self.selected_source() else { return };
        let (id, visible, t) = (source.id.clone(), source.visible, source.transform);
        if pressed(Modifiers::NONE, Key::Delete) {
            self.studio.fire(Command::RemoveSource { source: id });
            return;
        }
        if pressed(Modifiers::COMMAND, Key::H) {
            self.studio.fire(Command::SetSourceVisibility { source: id, visible: !visible });
            return;
        }
        // Con el foco en un botón, las flechas mueven el foco; solo se mueve la
        // fuente si no hay nada enfocado.
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        for (modifiers, step) in [(Modifiers::SHIFT, 10.0), (Modifiers::NONE, 1.0)] {
            for (key, x, y) in [
                (Key::ArrowLeft, -1.0, 0.0),
                (Key::ArrowRight, 1.0, 0.0),
                (Key::ArrowUp, 0.0, -1.0),
                (Key::ArrowDown, 0.0, 1.0),
            ] {
                if pressed(modifiers, key) {
                    let change =
                        TransformChange { x: Some(t.x + x * step), y: Some(t.y + y * step), ..Default::default() };
                    self.studio.fire(Command::UpdateSourceTransform { source: id.clone(), change });
                }
            }
        }
    }

    fn dialog_open(&self) -> bool {
        self.settings.open
            || self.assistants.open
            || self.import.is_open()
            || self.pages.is_open()
            || self.live.is_open()
            || self.confirm_exit
            || !self.state.confirmations.is_empty()
    }

    fn exit_dialog(&mut self, ctx: &egui::Context) {
        if !self.confirm_exit {
            return;
        }
        let response = egui::Modal::new(egui::Id::unique("salir")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.heading("¿Cerrar Tramoya?");
            ui.label("Hay una grabación o una emisión en marcha. Se detendrá y el archivo se guardará.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(theme::danger("Detener y cerrar")).clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if ui.button("Seguir").clicked() {
                    self.confirm_exit = false;
                }
            });
        });
        if response.should_close() {
            self.confirm_exit = false;
        }
    }

    /// `below` es el alto del mezclador, que crece con las emisiones en marcha.
    fn show_toasts(&mut self, ctx: &egui::Context, below: f32) {
        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);
        if self.toasts.is_empty() {
            return;
        }
        let mut dismissed = None;
        let area = egui::Area::new(egui::Id::unique("avisos")).order(egui::Order::Foreground);
        // Encima del mezclador: no debe tapar los botones de grabar y emitir.
        area.anchor(Align2::CENTER_BOTTOM, vec2(0.0, -below - 12.0)).show(ctx, |ui| {
            for (i, toast) in self.toasts.iter().enumerate().rev().take(4) {
                let color = match toast.notice.level {
                    NoticeLevel::Info => theme::MUTED,
                    NoticeLevel::Success => theme::GOOD,
                    NoticeLevel::Warning => theme::WARN,
                    NoticeLevel::Error => theme::LIVE,
                };
                let frame = Frame::new()
                    .fill(theme::RAISED)
                    .stroke(Stroke::new(1.0, color))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 9));
                frame.show(ui, |ui| {
                    ui.set_width(340.0);
                    ui.horizontal_top(|ui| {
                        ui.add(egui::Label::new(&toast.notice.text).wrap());
                    });
                    ui.horizontal(|ui| {
                        if ui.small_button("Cerrar").clicked() {
                            dismissed = Some(i);
                        }
                        let saved = toast.notice.level == NoticeLevel::Success && self.state.recording_file.is_some();
                        if saved && ui.small_button("Abrir carpeta").clicked() {
                            let _ = open::that_detached(&self.state.settings.recording_dir);
                        }
                    });
                });
            }
        });
        if let Some(i) = dismissed {
            self.toasts.remove(i);
        }
    }
}
