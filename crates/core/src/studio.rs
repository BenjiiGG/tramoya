use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine as _;
use tramoya_engine::{EncodingSettings, Engine, EngineEvent, OutputId, SILENCE_DB, StreamTarget};
use tramoya_model::exchange::{
    self, Device, DeviceLookup, DeviceMatch, SourceSpec, SourceType, device_label, match_device,
};
use tramoya_model::{
    AudioInput, AudioKind, Canvas, DeviceKind, InputId, LoadOutcome, Program, Project, ProjectStore, Scene, SceneId,
    Source, SourceId, SourceKind, adapt_to_canvas, limits, page_address, page_label, validate_image_path,
    validate_name, validate_page_url, validate_project,
};

use crate::access::{Actor, Client, Permission, Permissions};
use crate::audit::{Audit, Outcome};
use crate::command::{Command, Level, SourceChange, StackOrder, TransformChange};
use crate::confirm::{Decision, Pending, Question, Ticket};
use crate::describe::{listed, quoted};
use crate::service::{Notice, NoticeLevel};
use crate::settings::{Destination, Paths, Settings};
use crate::view::*;
use crate::{Choice, CommandError, ErrorCode, Secret, SecretStore};

type Result<T, E = CommandError> = std::result::Result<T, E>;

const HISTORY: usize = 100;
/// Dos cambios continuos más juntos que esto cuentan como uno al deshacer.
const MERGE_WINDOW: Duration = Duration::from_millis(900);
const SAVE_DELAY: Duration = Duration::from_millis(1000);
const PREVIEW_SIDE: u32 = 1280;
const FINISHED_KEPT: usize = 32;
/// Caracteres de una dirección que se enseñan al preguntar.
const ADDRESS_SHOWN: usize = 400;

/// Lo que solo puede hacer la persona desde la aplicación. No se puede
/// serializar a propósito: no hay forma de enviarlo por el canal local.
pub enum Admin {
    SetEncoding(EncodingSettings),
    SetRecordingDir(PathBuf),
    SetGlobalShortcuts(bool),
    SaveDestination {
        id: Option<String>,
        name: String,
        server: String,
        key: Option<Secret>,
        /// Lienzo que recibe.
        canvas: Program,
    },
    /// Marca o desmarca un destino para las próximas emisiones.
    SelectDestination {
        id: String,
        selected: bool,
    },
    DeleteDestination(String),
    SetAssistantsEnabled(bool),
    AddClient {
        name: String,
        permissions: Permissions,
    },
    SetClientPermissions {
        id: String,
        permissions: Permissions,
    },
    RevokeClient(String),
    Resolve {
        confirmation: String,
        decision: Decision,
    },
    NewProject {
        name: String,
    },
    OpenProject(PathBuf),
    SaveProjectAs(PathBuf),
    ApplyImport {
        json: String,
        mode: ImportMode,
    },
    /// Deja abrir la página de esta fuente, tal como está ahora.
    AllowPage(SourceId),
    ClearAudit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    Append,
    Replace,
}

pub enum AdminReply {
    Done,
    /// Única vez que se puede ver el código.
    Token {
        client: String,
        token: String,
    },
}

pub enum Execution {
    Done(Result<Reply>),
    AwaitingUser(Ticket),
}

struct Lookup(HashMap<DeviceKind, Vec<Device>>);

impl DeviceLookup for Lookup {
    fn devices(&self, kind: DeviceKind) -> &[Device] {
        self.0.get(&kind).map_or(&[], Vec::as_slice)
    }
}

pub struct Studio {
    pub(crate) engine: Box<dyn Engine>,
    pub(crate) engine_error: Option<String>,
    pub(crate) project: Project,
    pub(crate) store: ProjectStore,
    pub(crate) settings: Settings,
    paths: Paths,
    secrets: Box<dyn SecretStore>,
    /// Claves que el sistema no pudo guardar; duran lo que dure la aplicación.
    session_keys: HashMap<String, Secret>,
    pub(crate) with_key: HashSet<String>,
    pub(crate) undo: Vec<Project>,
    pub(crate) redo: Vec<Project>,
    last_merge: Option<(String, Instant)>,
    pub(crate) problems: HashMap<SourceId, String>,
    pub(crate) recording: OutputState,
    pub(crate) recording_file: Option<PathBuf>,
    /// Segundos pedidos, y cuándo se cumplen desde que empezó de verdad.
    pub(crate) recording_limit: Option<u32>,
    recording_ends: Option<Instant>,
    /// Emisiones en marcha y las que se cortaron con un error.
    pub(crate) streams: Vec<StreamView>,
    pub(crate) peaks: HashMap<InputId, f32>,
    last_tick: Instant,
    pub(crate) pending: Vec<Pending>,
    finished: VecDeque<(String, Ticket)>,
    pub(crate) audit: Audit,
    notices: Vec<Notice>,
    pub(crate) unsaved_since: Option<Instant>,
    pub(crate) save_failed: bool,
    revision: u64,
}

impl Studio {
    pub fn open(
        engine: Box<dyn Engine>,
        engine_error: Option<String>,
        secrets: Box<dyn SecretStore>,
        paths: Paths,
    ) -> Self {
        if let Err(e) = std::fs::create_dir_all(paths.projects()) {
            log::error!("no se pudo crear {}: {e}", paths.projects().display());
        }
        let (settings, settings_notice) = Settings::load(&paths.settings());
        let mut notices: Vec<Notice> = settings_notice.map(Notice::warning).into_iter().collect();
        let (store, project) = open_project(&settings, &paths, &mut notices);
        let mut studio = Self {
            engine,
            engine_error,
            project,
            store,
            settings,
            secrets,
            session_keys: HashMap::new(),
            with_key: HashSet::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            last_merge: None,
            problems: HashMap::new(),
            recording: OutputState::Idle,
            recording_file: None,
            recording_limit: None,
            recording_ends: None,
            streams: Vec::new(),
            peaks: HashMap::new(),
            last_tick: Instant::now(),
            pending: Vec::new(),
            finished: VecDeque::new(),
            audit: Audit::open(paths.audit()),
            notices,
            unsaved_since: None,
            save_failed: false,
            revision: 0,
            paths,
        };
        for destination in &studio.settings.destinations {
            if let Ok(Some(_)) = studio.secrets.get(&destination.id) {
                studio.with_key.insert(destination.id.clone());
            }
        }
        if studio.settings.project.as_deref() != Some(studio.store.path()) {
            studio.settings.project = Some(studio.store.path().to_owned());
            studio.save_settings();
        }
        if let Err(e) = studio.sync(&studio.project.clone()) {
            studio.notices.push(Notice::error(e.message));
        }
        studio
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    fn touch(&mut self) {
        self.revision += 1;
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    // ---- Órdenes -------------------------------------------------------------

    /// Identifica a un asistente por su código.
    pub fn authenticate(&mut self, token: &str) -> Result<Actor> {
        if !self.settings.assistants_enabled {
            return Err(CommandError::new(
                ErrorCode::AssistantAccessOff,
                "El acceso de asistentes está desactivado en Tramoya.",
            )
            .hint("La persona puede activarlo en Tramoya, en «Asistentes»."));
        }
        let Some(client) = self.settings.clients.iter_mut().find(|c| c.matches(token)) else {
            return Err(CommandError::new(
                ErrorCode::Unauthorized,
                "El código de acceso no es válido o se ha revocado.",
            )
            .hint("Conecta el asistente de nuevo desde Tramoya, en «Asistentes»."));
        };
        let now = jiff::Timestamp::now();
        let stale = client.last_used.is_none_or(|t| now.as_second() - t.as_second() > 60);
        client.last_used = Some(now);
        let actor =
            Actor::Assistant { id: client.id.clone(), name: client.name.clone(), permissions: client.permissions };
        if stale {
            self.save_settings();
        }
        Ok(actor)
    }

    pub fn execute(&mut self, actor: &Actor, command: Command) -> Execution {
        if let Actor::Assistant { id, name, permissions } = actor {
            if let Err(e) = self.allowed(*permissions, &command) {
                let action = self.describe(&command);
                self.audit.record(name, action, Outcome::Denied, Some(e.message.clone()));
                self.touch();
                return Execution::Done(Err(e));
            }
            if let Command::CheckConfirmation { id: wanted } = &command {
                return self.find_ticket(id, wanted);
            }
            match self.question(*permissions, &command) {
                Err(e) => return Execution::Done(Err(e)),
                Ok(None) => {}
                Ok(Some((question, title, detail))) => {
                    let command = self.pinned(command);
                    self.audit.record(name, self.describe(&command), Outcome::Asked, None);
                    let pending = Pending::new(id, name, question, title, detail, command);
                    let ticket = pending.ticket.clone();
                    self.pending.push(pending);
                    self.touch();
                    return Execution::AwaitingUser(ticket);
                }
            }
        }
        Execution::Done(self.run_audited(actor, command))
    }

    /// De la persona solo se anota lo que sale del equipo o crea archivos; de un
    /// asistente, todo lo que cambia algo.
    fn run_audited(&mut self, actor: &Actor, command: Command) -> Result<Reply> {
        let output = matches!(command.permission(), Permission::Record | Permission::Stream);
        let action = (output || (actor.is_assistant() && command.is_audited())).then(|| self.describe(&command));
        let result = self.run(actor, command);
        if let Some(action) = action {
            let (outcome, detail) = match &result {
                Ok(_) => (Outcome::Done, None),
                Err(e) => (Outcome::Failed, Some(e.message.clone())),
            };
            self.audit.record(actor.label(), action, outcome, detail);
            self.touch();
        }
        result
    }

    fn allowed(&self, permissions: Permissions, command: &Command) -> Result<()> {
        let needed = command.permission();
        let denied = |p: Permission, why: &str| {
            Err(CommandError::new(ErrorCode::PermissionDenied, format!("{why} («{}»).", p.label()))
                .hint("La persona puede concederlo en Tramoya, en «Asistentes»."))
        };
        if !permissions.allows(needed) {
            return denied(needed, "Este asistente no tiene el permiso necesario");
        }
        // Con el directo en marcha, editar es cambiar lo que ve el público.
        if needed == Permission::Edit && self.any_live() && !permissions.stream {
            return denied(Permission::Stream, "Hay una emisión en marcha y cambiarla necesita otro permiso");
        }
        Ok(())
    }

    /// Qué hay que preguntar a la persona antes de obedecer a un asistente. Los
    /// errores se detectan aquí para no preguntar por algo que no puede salir bien.
    fn question(&mut self, permissions: Permissions, command: &Command) -> Result<Option<(Question, String, String)>> {
        Ok(match command {
            Command::StartStreaming { destinations } => {
                let destinations = self.ready_to_stream(destinations.as_deref())?;
                let audience = if destinations.len() > 1 { "esos canales podrá" } else { "el canal podrá" };
                let mut what = Vec::new();
                for program in [Program::Main, Program::Vertical] {
                    let receives = |d: &&Destination| self.project.provides(d.canvas) == Some(program);
                    let names = destinations.iter().filter(receives).map(|d| format!("«{}» ({})", d.name, d.host()));
                    let names: Vec<String> = names.collect();
                    if let Some(scene) = self.project.on(program).filter(|_| !names.is_empty()) {
                        what.push(format!("la escena «{}» en {}", scene.name, listed(&names)));
                    }
                }
                let detail = format!("Se emitirá {}. Cualquiera que siga {audience} verlo.", what.join(" y "));
                Some((Question::Stream, "Empezar a emitir en directo".into(), detail))
            }
            Command::CapturePreview { scene } if !permissions.share_preview => {
                let scene = self.scene_or_active(scene.as_ref())?;
                let detail = format!("Recibirá una imagen de la escena «{}» tal como está ahora.", scene.name);
                Some((Question::Preview, "Ver una imagen de la escena".into(), detail))
            }
            Command::DeleteScene { scene } => {
                let scene = self.scene(scene)?;
                let detail = format!("Se eliminará «{}» con sus {} fuentes.", scene.name, scene.sources.len());
                Some((Question::Destructive, "Eliminar una escena".into(), detail))
            }
            Command::RemoveSource { source } => {
                let (scene, source) = self.source(source)?;
                let detail = format!("Se quitará «{}» de la escena «{}».", source.name, scene.name);
                Some((Question::Destructive, "Quitar una fuente".into(), detail))
            }
            Command::RemoveAudioInput { input } => {
                let detail = format!("Se quitará «{}» del mezclador.", self.input(input)?.name);
                Some((Question::Destructive, "Quitar una entrada de audio".into(), detail))
            }
            Command::AddSource { scene, source: SourceSpec { kind: SourceType::Web, url: Some(url), .. } } => {
                self.question_page(url, self.scene_or_active(scene.as_ref())?)?
            }
            Command::UpdateSource { source, change: SourceChange { url: Some(url), .. } } => {
                self.question_page(url, self.source(source)?.0)?
            }
            Command::AddSource { source, .. } if source.kind == SourceType::Image => {
                self.question_file(source.path.as_deref())?
            }
            Command::UpdateSource { change, .. } if change.path.is_some() => {
                self.question_file(change.path.as_deref())?
            }
            _ => None,
        })
    }

    /// Una página es código de otro sitio: no se abre ninguna que la persona no haya
    /// visto antes, con su dirección entera.
    fn question_page(&self, url: &str, scene: &Scene) -> Result<Option<(Question, String, String)>> {
        self.check_page(url)?;
        if self.settings.allows_page(url) {
            return Ok(None);
        }
        let address = page_address(url);
        let mut shown: String = address.chars().take(ADDRESS_SHOWN).collect();
        if shown.len() < address.len() {
            shown.push_str("… (sigue)");
        }
        let detail = format!(
            "En la escena «{}» se verá {shown}\nPodrá mostrar lo que quiera y sonar. Acéptala solo si la reconoces.",
            scene.name
        );
        Ok(Some((Question::Page, "Abrir una página web".into(), detail)))
    }

    /// Las imágenes de la carpeta de imágenes se pueden usar sin preguntar; el
    /// resto del disco, no.
    fn question_file(&self, path: Option<&str>) -> Result<Option<(Question, String, String)>> {
        let path = path.ok_or_else(|| CommandError::new(ErrorCode::Invalid, "Falta la ruta de la imagen («path»)."))?;
        validate_image_path(path)?;
        let pictures = directories::UserDirs::new().and_then(|d| d.picture_dir().map(Path::to_owned));
        // Rutas reales: un enlace dentro de la carpeta puede apuntar fuera.
        let inside = pictures
            .and_then(|p| p.canonicalize().ok())
            .is_some_and(|p| Path::new(path).canonicalize().is_ok_and(|f| f.starts_with(p)));
        let ask = (Question::File, "Usar un archivo de imagen".to_owned(), format!("Mostrará {path}"));
        Ok((!inside).then_some(ask))
    }

    fn find_ticket(&self, client: &str, id: &str) -> Execution {
        let waiting = self.pending.iter().filter(|p| p.client == client).map(|p| &p.ticket);
        let finished = self.finished.iter().filter(|(c, _)| c == client).map(|(_, t)| t);
        match waiting.chain(finished).find(|t| t.id == id) {
            Some(ticket) => Execution::AwaitingUser(ticket.clone()),
            None => Execution::Done(Err(CommandError::new(
                ErrorCode::NotFound,
                "No hay ninguna confirmación con ese identificador.",
            ))),
        }
    }

    fn finish(&mut self, pending: Pending, answer: Result<Reply>) {
        pending.ticket.slot.fill(answer);
        self.finished.push_back((pending.client, pending.ticket));
        if self.finished.len() > FINISHED_KEPT {
            self.finished.pop_front();
        }
        self.touch();
    }

    fn resolve(&mut self, id: &str, decision: Decision) -> Result<()> {
        let Some(at) = self.pending.iter().position(|p| p.ticket.id == id) else {
            return Err(CommandError::new(ErrorCode::NotFound, "Esa pregunta ya no está pendiente."));
        };
        let pending = self.pending.remove(at);
        if decision == Decision::Deny {
            let action = self.describe(&pending.command);
            self.audit.record(&pending.assistant, action, Outcome::Denied, Some("Lo rechazaste.".into()));
            let error = CommandError::new(ErrorCode::Declined, "La persona ha dicho que no en Tramoya.")
                .hint("No insistas; pregunta qué prefiere.");
            self.finish(pending, Err(error));
            return Ok(());
        }
        // Los permisos pueden haber cambiado mientras esperaba.
        let Some(client) = self.settings.clients.iter_mut().find(|c| c.id == pending.client) else {
            self.finish(pending, Err(CommandError::new(ErrorCode::Unauthorized, "El acceso se ha revocado.")));
            return Ok(());
        };
        if decision == Decision::AllowAlways && pending.question == Question::Preview {
            client.permissions.share_preview = true;
        }
        let permissions = client.permissions;
        let actor = Actor::Assistant { id: client.id.clone(), name: client.name.clone(), permissions };
        if decision == Decision::AllowAlways {
            self.save_settings();
        }
        let result = match self.allowed(permissions, &pending.command) {
            Ok(()) => self.run_audited(&actor, pending.command.clone()),
            Err(e) => Err(e),
        };
        if let Err(e) = &result {
            self.notices.push(Notice::error(e.message.clone()));
        }
        self.finish(pending, result);
        Ok(())
    }

    fn drop_pending(&mut self, code: ErrorCode, message: &str, matches: impl Fn(&Pending) -> bool) {
        let (gone, kept) = std::mem::take(&mut self.pending).into_iter().partition(|p| matches(p));
        self.pending = kept;
        for pending in gone {
            self.finish(pending, Err(CommandError::new(code, message)));
        }
    }

    fn run(&mut self, actor: &Actor, command: Command) -> Result<Reply> {
        let merge = command.merge_key();
        match command {
            Command::GetCapabilities => Ok(Reply::Capabilities(self.engine.capabilities().clone())),
            Command::GetStatus => Ok(Reply::Status(Box::new(self.status(actor)))),
            Command::ListScenes => {
                Ok(Reply::Scenes { scenes: self.project.scenes.iter().map(|s| self.scene_view(s)).collect() })
            }
            Command::ListSources { scene } => {
                let view = self.scene_view(self.scene_or_active(scene.as_ref())?);
                Ok(Reply::Sources { scene: SceneRef { id: view.id, name: view.name }, sources: view.sources })
            }
            Command::ListDevices { kind } => Ok(Reply::Devices { kind, devices: self.engine.devices(kind) }),
            Command::ValidateSetup { purpose } => Ok(Reply::Report(self.validate_setup(purpose))),
            Command::CapturePreview { scene } => self.capture_preview(scene.as_ref()),
            Command::CheckConfirmation { .. } => {
                Err(CommandError::new(ErrorCode::Invalid, "Solo tiene sentido para un asistente."))
            }
            Command::ExportScenes => {
                let mut file = exchange::export(&self.project);
                if actor.is_assistant() {
                    let pages = file.scenes.iter_mut().flat_map(|s| &mut s.sources).filter_map(|s| s.url.as_mut());
                    pages.for_each(|url| *url = page_label(url));
                }
                let json = serde_json::to_string_pretty(&file).expect("siempre serializable");
                Ok(Reply::Exported { json })
            }
            Command::PlanImport { json } => {
                let lookup = self.all_devices();
                exchange::plan_import(&json, &lookup)
                    .map(Reply::Import)
                    .map_err(|m| CommandError::new(ErrorCode::Invalid, m))
            }

            Command::CreateScene { name, canvas, activate } => {
                validate_name(&name)?;
                let mut next = self.project.clone();
                let scene = Scene::new(next.free_scene_name(name.trim()), canvas.canvas());
                self.insert_scene(next_with(&mut next, scene, None), next, activate)
            }
            Command::DuplicateScene { scene, name, canvas, activate } => {
                let original = self.scene(&scene)?.clone();
                let copy = self.copy_scene(&original, name.as_deref(), canvas.map(|c| c.canvas()))?;
                let mut next = self.project.clone();
                self.insert_scene(next_with(&mut next, copy, Some(&original.id)), next, activate)
            }
            Command::RenameScene { scene, name } => {
                let id = self.scene(&scene)?.id.clone();
                let mut next = self.project.clone();
                next.scene_mut(&id).expect("existe").name = name.trim().to_owned();
                self.commit(next, merge)?;
                self.scene_reply(&id)
            }
            Command::MoveScene { scene, index } => {
                let id = self.scene(&scene)?.id.clone();
                let mut next = self.project.clone();
                let from = next.scenes.iter().position(|s| s.id == id).expect("existe");
                let moved = next.scenes.remove(from);
                next.scenes.insert(index.min(next.scenes.len()), moved);
                self.commit(next, None)?;
                self.scene_reply(&id)
            }
            Command::DeleteScene { scene } => {
                let id = self.scene(&scene)?.id.clone();
                let mut next = self.project.clone();
                if next.scenes.len() == 1 {
                    return Err(CommandError::new(ErrorCode::Invalid, "No se puede eliminar la única escena."));
                }
                let at = next.scenes.iter().position(|s| s.id == id).expect("existe");
                let removed = next.scenes.remove(at);
                let on_vertical = next.vertical_scene.as_ref() == Some(&id);
                if on_vertical || next.active_scene == id {
                    // La sustituye la más cercana que quepa en el mismo lienzo.
                    let dual = next.vertical_scene.is_some();
                    let fits = |s: &&Scene| !dual || s.canvas.is_vertical() == on_vertical;
                    let near = next.scenes[at..].iter().chain(next.scenes[..at].iter().rev()).find(fits);
                    let near = near.map(|s| s.id.clone());
                    if on_vertical {
                        next.vertical_scene = near;
                    } else {
                        next.active_scene = near.ok_or_else(|| {
                            CommandError::new(ErrorCode::Invalid, "Es la única escena para el lienzo principal.")
                                .hint("Crea antes otra horizontal o apaga el lienzo vertical.")
                        })?;
                    }
                }
                self.commit(next, None)?;
                done(format!("Escena «{}» eliminada.", removed.name))
            }
            Command::SetActiveScene { scene } => {
                let id = self.scene(&scene)?.id.clone();
                let mut next = self.project.clone();
                next.show(&id);
                self.commit(next, None)?;
                self.scene_reply(&id)
            }
            Command::SetVerticalCanvas { on: false, .. } => {
                let next = Project { vertical_scene: None, ..self.project.clone() };
                self.commit(next, None)?;
                done("Lienzo vertical apagado.")
            }
            Command::SetVerticalCanvas { on: true, scene } => self.turn_on_vertical(scene.as_ref()),

            Command::AddSource { scene, source: spec } => {
                let scene = self.scene_or_active(scene.as_ref())?;
                let id = scene.id.clone();
                let kind = match spec.kind {
                    SourceType::Display => Some(DeviceKind::Display),
                    SourceType::Window => Some(DeviceKind::Window),
                    SourceType::Camera => Some(DeviceKind::Camera),
                    _ => None,
                };
                let lookup = Lookup(kind.map(|k| (k, self.engine.devices(k))).into_iter().collect());
                let scene = self.scene(&id)?;
                let source = exchange::plan_source(&spec, scene, &lookup)?;
                if let Some(url) = source.kind.page() {
                    self.check_page(url)?;
                }
                self.allow_page(source.kind.page());
                let source_id = source.id.clone();
                let mut next = self.project.clone();
                next.scene_mut(&id).expect("existe").sources.push(source);
                self.commit(next, None)?;
                self.source_reply(&source_id)
            }
            Command::UpdateSource { source, change } => {
                let id = self.source(&source)?.1.id.clone();
                let mut updated = self.source(&id)?.1.clone();
                let url = change.url.clone();
                self.change_source(&mut updated, change)?;
                self.allow_page(url.as_deref());
                let mut next = self.project.clone();
                *next.source_mut(&id).expect("existe") = updated;
                self.commit(next, merge)?;
                self.source_reply(&id)
            }
            Command::ReloadPage { source } => {
                let (id, name) = self.source(&source).map(|(_, s)| (s.id.clone(), s.name.clone()))?;
                self.engine.reload_page(&id)?;
                done(format!("Página «{name}» cargada de nuevo."))
            }
            Command::UpdateSourceTransform { source, change } => {
                let (scene, current) = self.source(&source)?;
                let (scene_id, id, canvas) = (scene.id.clone(), current.id.clone(), scene.canvas);
                if change == TransformChange::default() {
                    return Err(CommandError::new(ErrorCode::Invalid, "No se ha indicado ningún cambio."));
                }
                let mut next = self.project.clone();
                let scene = next.scene_mut(&scene_id).expect("existe");
                let at = scene.sources.iter().position(|s| s.id == id).expect("existe");
                change.apply(&mut scene.sources[at].transform, canvas);
                if let Some(order) = change.order {
                    let last = scene.sources.len() - 1;
                    let to = match order {
                        StackOrder::Front => last,
                        StackOrder::Back => 0,
                        StackOrder::Forward => (at + 1).min(last),
                        StackOrder::Backward => at.saturating_sub(1),
                    };
                    let moved = scene.sources.remove(at);
                    scene.sources.insert(to, moved);
                }
                self.commit(next, merge)?;
                self.source_reply(&id)
            }
            Command::SetSourceVisibility { source, visible } => {
                let id = self.source(&source)?.1.id.clone();
                let mut next = self.project.clone();
                next.source_mut(&id).expect("existe").visible = visible;
                self.commit(next, None)?;
                self.source_reply(&id)
            }
            Command::RemoveSource { source } => {
                let (scene, found) = self.source(&source)?;
                let (scene_id, id, name) = (scene.id.clone(), found.id.clone(), found.name.clone());
                let mut next = self.project.clone();
                next.scene_mut(&scene_id).expect("existe").sources.retain(|s| s.id != id);
                self.commit(next, None)?;
                done(format!("Fuente «{name}» quitada."))
            }

            Command::SetAudioLevel { input, level } => {
                let current = self.input(&input)?;
                let id = current.id.clone();
                let volume = match level {
                    Level::Db(db) => db,
                    Level::ChangeDb(change) if change.is_finite() => {
                        (current.volume_db + change).clamp(*limits::VOLUME_DB.start(), *limits::VOLUME_DB.end())
                    }
                    Level::ChangeDb(_) => return Err(tramoya_model::ModelError::Volume.into()),
                };
                let mut next = self.project.clone();
                next.input_mut(&id).expect("existe").volume_db = volume;
                self.commit(next, merge)?;
                self.audio_reply(&id)
            }
            Command::SetAudioMute { input, muted } => {
                let id = self.input(&input)?.id.clone();
                let mut next = self.project.clone();
                next.input_mut(&id).expect("existe").muted = muted;
                self.commit(next, None)?;
                self.audio_reply(&id)
            }
            Command::AddAudioInput { kind, device } => {
                let device = self.audio_device(kind, device.as_deref())?;
                let mut next = self.project.clone();
                let name = match (&device, kind) {
                    (Some(d), _) => d.name.chars().take(limits::NAME_CHARS).collect(),
                    (None, AudioKind::Microphone) => "Micrófono".to_owned(),
                    (None, AudioKind::SystemAudio) => "Audio del sistema".to_owned(),
                };
                let input = AudioInput::new(name, kind, device.map(|d| d.id));
                let id = input.id.clone();
                next.audio.push(input);
                self.commit(next, None)?;
                self.audio_reply(&id)
            }
            Command::UpdateAudioInput { input, name, device } => {
                let current = self.input(&input)?;
                let (id, kind) = (current.id.clone(), current.kind);
                let device = match device {
                    Some(d) => Some(self.audio_device(kind, d.as_deref())?.map(|d| d.id)),
                    None => None,
                };
                let mut next = self.project.clone();
                let target = next.input_mut(&id).expect("existe");
                if let Some(name) = name {
                    target.name = name.trim().to_owned();
                }
                if let Some(device) = device {
                    target.device = device;
                }
                self.commit(next, None)?;
                self.audio_reply(&id)
            }
            Command::RemoveAudioInput { input } => {
                let (id, name) = self.input(&input).map(|i| (i.id.clone(), i.name.clone()))?;
                let mut next = self.project.clone();
                next.audio.retain(|a| a.id != id);
                self.commit(next, None)?;
                done(format!("Entrada «{name}» quitada."))
            }
            Command::UpdateProject { name, fps } => {
                let mut next = self.project.clone();
                if let Some(name) = name {
                    next.name = name.trim().to_owned();
                }
                next.fps = fps.unwrap_or(next.fps);
                self.commit(next, None)?;
                done("Proyecto actualizado.")
            }

            Command::StartRecording { name, seconds } => self.start_recording(name.as_deref(), seconds),
            Command::StopRecording => {
                if self.recording.is_idle() {
                    return Err(CommandError::new(ErrorCode::Busy, "No se está grabando."));
                }
                let early = self.recording_limit.zip(self.recording_ends).map(|(limit, ends)| {
                    let left = ends.saturating_duration_since(Instant::now()).as_secs_f32();
                    format!("Grabación detenida a los {:.1} s; se habían pedido {limit} s.", limit as f32 - left)
                });
                self.stop_recording()?;
                let message = early.unwrap_or_else(|| "Grabación detenida; el archivo se está cerrando.".to_owned());
                Ok(Reply::Done(Done { message, file: self.recording_file.clone() }))
            }
            Command::StartStreaming { destinations } => self.start_streaming(destinations.as_deref()),
            Command::StopStreaming { destinations } => self.stop_streaming(destinations.as_deref()),

            Command::Undo => self.travel(true),
            Command::Redo => self.travel(false),
        }
    }

    // ---- Consultas internas --------------------------------------------------

    /// Por identificador o, si no coincide ninguno, por nombre único.
    pub(crate) fn scene(&self, wanted: &SceneId) -> Result<&Scene> {
        if let Some(scene) = self.project.scene(wanted) {
            return Ok(scene);
        }
        let named = self.project.scenes.iter().filter(|s| same_name(&s.name, wanted.as_str()));
        let all = self.project.scenes.iter().map(|s| Choice { id: s.id.to_string(), name: s.name.clone() });
        only(named.collect(), all.collect(), "escena", wanted.as_str())
    }

    fn scene_or_active(&self, wanted: Option<&SceneId>) -> Result<&Scene> {
        wanted.map_or(Ok(self.project.active()), |id| self.scene(id))
    }

    pub(crate) fn source(&self, wanted: &SourceId) -> Result<(&Scene, &Source)> {
        if let Some((scene, at)) = self.project.find_source(wanted) {
            return Ok((scene, &scene.sources[at]));
        }
        // Por nombre, solo en la escena activa: en las demás sería adivinar.
        let scene = self.project.active();
        let named = scene.sources.iter().filter(|s| same_name(&s.name, wanted.as_str()));
        let all = scene.sources.iter().map(|s| Choice { id: s.id.to_string(), name: s.name.clone() });
        only(named.collect(), all.collect(), "fuente", wanted.as_str()).map(|s| (scene, s))
    }

    pub(crate) fn input(&self, wanted: &InputId) -> Result<&AudioInput> {
        if let Some(input) = self.project.audio.iter().find(|a| &a.id == wanted) {
            return Ok(input);
        }
        let named = self.project.audio.iter().filter(|a| same_name(&a.name, wanted.as_str()));
        let all = self.project.audio.iter().map(|a| Choice { id: a.id.to_string(), name: a.name.clone() });
        only(named.collect(), all.collect(), "entrada de audio", wanted.as_str())
    }

    fn all_devices(&mut self) -> Lookup {
        use DeviceKind::*;
        Lookup([Display, Window, Camera, Microphone, SystemAudio].map(|k| (k, self.engine.devices(k))).into())
    }

    fn audio_device(&mut self, kind: AudioKind, wanted: Option<&str>) -> Result<Option<Device>> {
        match wanted {
            None => Ok(None),
            wanted => self.pick_device(kind.device_kind(), wanted).map(Some),
        }
    }

    fn pick_device(&mut self, kind: DeviceKind, wanted: Option<&str>) -> Result<Device> {
        let label = device_label(kind);
        let (message, options) = match match_device(&self.engine.devices(kind), wanted) {
            DeviceMatch::Found(device) => return Ok(device),
            DeviceMatch::Ambiguous(options) => (format!("Hay varias opciones de {label}."), options),
            DeviceMatch::NotFound(options) => (format!("No se encontró esa opción de {label}."), options),
        };
        let code = if options.is_empty() { ErrorCode::NotFound } else { ErrorCode::Ambiguous };
        Err(CommandError::new(code, message).options(options.into_iter().map(|d| Choice { id: d.id, name: d.name })))
    }

    fn change_source(&mut self, source: &mut Source, change: SourceChange) -> Result<()> {
        let mismatch = |field: &str| {
            CommandError::new(ErrorCode::Invalid, format!("«{field}» no corresponde a este tipo de fuente."))
        };
        if let Some(name) = change.name {
            source.name = name.trim().to_owned();
        }
        if let Some(wanted) = change.device {
            let kind = source.kind.device_kind().ok_or_else(|| mismatch("device"))?;
            let device_id = self.pick_device(kind, Some(&wanted))?.id;
            match &mut source.kind {
                SourceKind::Display { device } | SourceKind::Window { device } | SourceKind::Camera { device } => {
                    *device = device_id;
                }
                _ => return Err(mismatch("device")),
            }
        }
        if let Some(new) = change.path {
            let SourceKind::Image { path } = &mut source.kind else { return Err(mismatch("path")) };
            validate_image_path(&new)?;
            if !Path::new(&new).is_file() {
                return Err(CommandError::new(ErrorCode::NotFound, "La imagen no existe en este equipo."));
            }
            *path = new;
        }
        if let Some(new) = change.url {
            let SourceKind::Web { url, .. } = &mut source.kind else { return Err(mismatch("url")) };
            self.check_page(&new)?;
            *url = new;
        }
        if let Some(new) = change.page_size {
            let SourceKind::Web { page_size, .. } = &mut source.kind else { return Err(mismatch("page_size")) };
            *page_size = new;
        }
        if let Some(new) = change.text {
            let SourceKind::Text { text, .. } = &mut source.kind else { return Err(mismatch("text")) };
            *text = new;
        }
        if let Some(new) = change.size {
            let SourceKind::Text { size, .. } = &mut source.kind else { return Err(mismatch("size")) };
            *size = new;
        }
        if let Some(new) = change.color {
            match &mut source.kind {
                SourceKind::Text { color, .. } | SourceKind::Color { color } => *color = new,
                _ => return Err(mismatch("color")),
            }
        }
        Ok(())
    }

    // ---- Cambios del proyecto ------------------------------------------------

    /// Lleva el motor a un proyecto, sin las páginas que nadie ha permitido: con solo
    /// abrirse, una página ya sabe desde dónde y puede sonar en directo.
    fn sync(&mut self, project: &Project) -> Result<()> {
        let sources = project.scenes.iter().flat_map(|s| &s.sources);
        let blocked: HashSet<SourceId> = sources
            .filter(|s| s.kind.page().is_some_and(|url| !self.settings.allows_page(url)))
            .map(|s| s.id.clone())
            .collect();
        let mut problems = if blocked.is_empty() {
            self.engine.sync(project)?
        } else {
            let mut open = project.clone();
            open.scenes.iter_mut().for_each(|s| s.sources.retain(|s| !blocked.contains(&s.id)));
            self.engine.sync(&open)?
        };
        let why = "La página no se ha abierto: falta tu permiso.";
        problems.extend(blocked.into_iter().map(|id| (id, why.to_owned())));
        self.problems = problems;
        Ok(())
    }

    /// Antes de aceptar una página: que la dirección valga y que se pueda abrir.
    fn check_page(&self, url: &str) -> Result<()> {
        validate_page_url(url)?;
        if self.engine.capabilities().supports("web_overlays") {
            return Ok(());
        }
        Err(CommandError::new(ErrorCode::Unavailable, "Este equipo no puede mostrar páginas web.")
            .hint("El motivo está en las capacidades."))
    }

    /// Lo que llega hasta aquí lo ha escrito o aceptado la persona.
    fn allow_page(&mut self, url: Option<&str>) {
        if url.is_some_and(|url| self.settings.allow_page(url)) {
            self.save_settings();
        }
    }

    /// Único camino para cambiar el proyecto: valida, aplica en el motor y, solo
    /// si ambos aceptan, lo da por bueno y lo guarda en el historial.
    fn commit(&mut self, next: Project, merge: Option<String>) -> Result<()> {
        if next == self.project {
            return Ok(());
        }
        validate_project(&next)?;
        self.sync(&next)?;
        let previous = std::mem::replace(&mut self.project, next);
        let now = Instant::now();
        let merged = matches!((&merge, &self.last_merge), (Some(k), Some((last, at)))
            if k == last && now.duration_since(*at) < MERGE_WINDOW);
        if !merged {
            self.undo.push(previous);
            if self.undo.len() > HISTORY {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_merge = merge.map(|k| (k, now));
        self.changed();
        Ok(())
    }

    fn changed(&mut self) {
        self.unsaved_since.get_or_insert_with(Instant::now);
        self.touch();
    }

    fn travel(&mut self, back: bool) -> Result<Reply> {
        let (from, nothing) = if back {
            (&mut self.undo, "No hay nada que deshacer.")
        } else {
            (&mut self.redo, "No hay nada que rehacer.")
        };
        let Some(target) = from.last().cloned() else { return Err(CommandError::new(ErrorCode::Invalid, nothing)) };
        self.sync(&target)?;
        let current = std::mem::replace(&mut self.project, target);
        if back {
            self.undo.pop();
            self.redo.push(current);
        } else {
            self.redo.pop();
            self.undo.push(current);
        }
        self.last_merge = None;
        self.changed();
        done(if back { "Cambio deshecho." } else { "Cambio rehecho." })
    }

    /// Copia con identificadores propios. Si cambia de lienzo, las fuentes se
    /// reparten de nuevo.
    fn copy_scene(&self, original: &Scene, name: Option<&str>, canvas: Option<Canvas>) -> Result<Scene> {
        let canvas = canvas.filter(|c| *c != original.canvas);
        let base = match (name, canvas) {
            (Some(name), _) => name.trim().to_owned(),
            (None, Some(c)) if c.is_vertical() => format!("{} (vertical)", original.name),
            (None, _) => format!("{} (copia)", original.name),
        };
        validate_name(&base)?;
        let mut copy = Scene { id: SceneId::new(), name: self.project.free_scene_name(&base), ..original.clone() };
        for source in &mut copy.sources {
            source.id = SourceId::new();
        }
        if let Some(canvas) = canvas {
            canvas.validate()?;
            adapt_to_canvas(&mut copy, canvas);
        }
        Ok(copy)
    }

    fn turn_on_vertical(&mut self, wanted: Option<&SceneId>) -> Result<Reply> {
        if !self.engine.capabilities().supports("dual_canvas") {
            return Err(CommandError::new(
                ErrorCode::Unavailable,
                "Este equipo no puede componer el lienzo vertical a la vez.",
            ));
        }
        let mut next = self.project.clone();
        let active = self.project.active();
        let candidates: Vec<&Scene> = self.project.scenes.iter().filter(|s| s.canvas.is_vertical()).collect();
        let id = match (wanted, self.project.on(Program::Vertical)) {
            (Some(id), _) => {
                let scene = self.scene(id)?;
                if !scene.canvas.is_vertical() {
                    return Err(CommandError::new(ErrorCode::Invalid, format!("«{}» no es vertical.", scene.name))
                        .hint("Duplícala antes con el lienzo «vertical»."));
                }
                scene.id.clone()
            }
            (None, Some(current)) => current.id.clone(),
            (None, None) if active.canvas.is_vertical() => active.id.clone(),
            (None, None) => match candidates[..] {
                [] => {
                    let copy = self.copy_scene(active, None, Some(Canvas::VERTICAL))?;
                    let id = copy.id.clone();
                    next_with(&mut next, copy, Some(&active.id));
                    id
                }
                [only] => only.id.clone(),
                _ => {
                    let options = candidates.iter().map(|s| Choice { id: s.id.to_string(), name: s.name.clone() });
                    return Err(
                        CommandError::new(ErrorCode::Ambiguous, "Hay varias escenas verticales.").options(options)
                    );
                }
            },
        };
        if active.canvas.is_vertical() {
            // El principal se queda con otra: una escena no va en los dos.
            let other = next.scenes.iter().find(|s| !s.canvas.is_vertical()).ok_or_else(|| {
                CommandError::new(ErrorCode::Invalid, "Falta una escena horizontal para el lienzo principal.")
                    .hint("Crea una, o duplica la vertical con el lienzo «horizontal».")
            })?;
            next.active_scene = other.id.clone();
        }
        next.vertical_scene = Some(id.clone());
        self.commit(next, None)?;
        self.scene_reply(&id)
    }

    fn insert_scene(&mut self, id: SceneId, mut next: Project, activate: bool) -> Result<Reply> {
        if activate {
            next.show(&id);
        }
        self.commit(next, None)?;
        self.scene_reply(&id)
    }

    // ---- Salidas -------------------------------------------------------------

    fn stop_recording(&mut self) -> Result<()> {
        self.recording_ends = None;
        self.engine.stop_recording()?;
        self.recording = OutputState::Stopping;
        self.touch();
        Ok(())
    }

    fn start_recording(&mut self, name: Option<&str>, seconds: Option<u32>) -> Result<Reply> {
        if !self.recording.is_idle() {
            return Err(CommandError::new(ErrorCode::Busy, "Ya se está grabando."));
        }
        let range = limits::RECORDING_SECONDS;
        if seconds.is_some_and(|s| !range.contains(&s)) {
            let message = format!("La duración va de {} a {} segundos.", range.start(), range.end());
            return Err(CommandError::new(ErrorCode::Invalid, message));
        }
        self.require_content(Program::Main)?;
        let dir = self.settings.recording_dir.clone();
        std::fs::create_dir_all(&dir).map_err(|e| {
            CommandError::new(ErrorCode::Unavailable, format!("No se pudo usar la carpeta {}: {e}", dir.display()))
                .hint("Elige otra carpeta en los ajustes de Tramoya.")
        })?;
        let file = free_file(&dir, name.unwrap_or(&self.project.name));
        let encoder = self.engine.start_recording(&file, &self.settings.encoding)?;
        self.recording = OutputState::Starting;
        self.recording_file = Some(file.clone());
        self.recording_limit = seconds;
        self.recording_ends = None;
        self.touch();
        let mut message = format!("Grabando con {}.", encoder.name);
        if let Some(s) = seconds {
            message += &format!(" Se detendrá sola a los {s} s; no hay que detenerla.");
        }
        Ok(Reply::Done(Done { message, file: Some(file) }))
    }

    fn require_content(&self, program: Program) -> Result<()> {
        let Some(scene) = self.project.on(program) else { return Ok(()) };
        if scene.sources.iter().any(|s| s.visible) {
            return Ok(());
        }
        Err(CommandError::new(ErrorCode::Invalid, format!("La escena «{}» no muestra nada.", scene.name))
            .hint("Añade o muestra una fuente antes de empezar."))
    }

    pub(crate) fn is_live(&self, destination: &str) -> bool {
        self.streams.iter().any(|s| s.destination == destination && !s.state.is_idle())
    }

    fn any_live(&self) -> bool {
        self.streams.iter().any(|s| !s.state.is_idle())
    }

    /// Por identificador o, si no coincide ninguno, por nombre único.
    pub(crate) fn destination(&self, wanted: &str) -> Result<Destination> {
        let all = &self.settings.destinations;
        if let Some(destination) = all.iter().find(|d| d.id == wanted) {
            return Ok(destination.clone());
        }
        let named = all.iter().filter(|d| same_name(&d.name, wanted)).collect();
        only(named, self.destination_choices(), DESTINATION, wanted).cloned()
    }

    fn destination_choices(&self) -> Vec<Choice> {
        self.settings.destinations.iter().map(|d| Choice { id: d.id.clone(), name: d.name.clone() }).collect()
    }

    /// Los destinos pedidos, sin repetir.
    fn wanted_destinations(&self, wanted: &[String]) -> Result<Vec<Destination>> {
        if wanted.is_empty() {
            return Err(CommandError::new(ErrorCode::Invalid, "La lista de destinos está vacía.")
                .hint("Indica al menos uno u omite «destinations»."));
        }
        let mut found: Vec<Destination> = Vec::new();
        for destination in wanted.iter().map(|w| self.destination(w)) {
            let destination = destination?;
            if !found.iter().any(|d| d.id == destination.id) {
                found.push(destination);
            }
        }
        Ok(found)
    }

    /// Los destinos en los que se va a empezar, si de verdad se puede en todos.
    fn ready_to_stream(&self, wanted: Option<&[String]>) -> Result<Vec<Destination>> {
        let all = &self.settings.destinations;
        if all.is_empty() {
            return Err(CommandError::new(ErrorCode::NotFound, "No hay ningún destino de emisión configurado.")
                .hint("La persona debe añadirlo en Tramoya, en Ajustes › Emisión, con su clave."));
        }
        let destinations = match wanted {
            Some(wanted) => {
                let destinations = self.wanted_destinations(wanted)?;
                if let Some(d) = destinations.iter().find(|d| self.is_live(&d.id)) {
                    let message = format!("Ya se está emitiendo en «{}».", d.name);
                    return Err(CommandError::new(ErrorCode::Busy, message));
                }
                destinations
            }
            None => {
                let selected: Vec<_> = all.iter().filter(|d| self.settings.is_selected(&d.id)).collect();
                if selected.is_empty() {
                    return Err(CommandError::new(ErrorCode::Ambiguous, "Hay que indicar a qué destinos emitir.")
                        .options(self.destination_choices()));
                }
                let new: Vec<_> = selected.into_iter().filter(|d| !self.is_live(&d.id)).cloned().collect();
                if new.is_empty() {
                    return Err(CommandError::new(
                        ErrorCode::Busy,
                        "Ya se está emitiendo en todos los destinos marcados.",
                    ));
                }
                new
            }
        };
        if let Some(d) = destinations.iter().find(|d| !self.with_key.contains(&d.id)) {
            return Err(CommandError::new(ErrorCode::NotFound, format!("Falta la clave de emisión de «{}».", d.name))
                .hint("La persona debe escribirla en Tramoya, en Ajustes › Emisión. No la pidas en el chat."));
        }
        for d in &destinations {
            self.require_content(self.program_of(d)?)?;
        }
        Ok(destinations)
    }

    /// Lienzo que va a recibir de verdad.
    fn program_of(&self, destination: &Destination) -> Result<Program> {
        self.project.provides(destination.canvas).ok_or_else(|| {
            let message = format!("«{}» recibe el lienzo vertical, que está apagado.", destination.name);
            CommandError::new(ErrorCode::Invalid, message)
                .hint("Enciende el lienzo vertical, o cambia en Ajustes › Emisión lo que recibe ese destino.")
        })
    }

    /// Fija los destinos por los que se pregunta: lo que se acepta es exactamente
    /// lo que se leyó, aunque entretanto se marquen otros.
    fn pinned(&self, command: Command) -> Command {
        match command {
            Command::StartStreaming { destinations } => match self.ready_to_stream(destinations.as_deref()) {
                Ok(ready) => Command::StartStreaming { destinations: Some(ready.into_iter().map(|d| d.id).collect()) },
                Err(_) => Command::StartStreaming { destinations },
            },
            other => other,
        }
    }

    /// Que un destino falle no impide emitir en los demás.
    fn start_streaming(&mut self, wanted: Option<&[String]>) -> Result<Reply> {
        let destinations = self.ready_to_stream(wanted)?;
        if !self.any_live() {
            // Los errores de la emisión anterior ya no vienen a cuento.
            self.streams.clear();
        }
        let mut connecting = Vec::new();
        let mut encoder = "";
        let mut failures: Vec<(String, CommandError)> = Vec::new();
        for destination in destinations {
            let canvas = self.program_of(&destination)?;
            let started = self.connect(&destination, canvas);
            let (state, error) = match &started {
                Ok(_) => (OutputState::Starting, None),
                Err(e) => (OutputState::Idle, Some(e.message.clone())),
            };
            self.streams.retain(|s| s.destination != destination.id);
            let name = destination.name;
            self.streams.push(StreamView { destination: destination.id, name: name.clone(), canvas, state, error });
            match started {
                Ok(name_of_encoder) => {
                    encoder = name_of_encoder;
                    connecting.push(name);
                }
                Err(e) => failures.push((name, e)),
            }
        }
        self.touch();
        let failed: Vec<String> = failures.iter().map(|(name, e)| format!("«{name}»: {}", e.message)).collect();
        if connecting.is_empty() {
            let (_, first) = failures.remove(0);
            return Err(CommandError { message: failed.join(" "), ..first });
        }
        let mut message = format!("Conectando con {} usando {encoder}.", quoted(&connecting));
        if !failed.is_empty() {
            let failed = format!("No se pudo empezar en {}", failed.join(" "));
            message = format!("{message} {failed}");
            self.notices.push(Notice::error(failed));
        }
        done(message)
    }

    fn connect(&mut self, destination: &Destination, program: Program) -> Result<&'static str> {
        let key = match self.session_keys.get(&destination.id) {
            Some(key) => key.clone(),
            None => self
                .secrets
                .get(&destination.id)
                .map_err(|e| CommandError::new(ErrorCode::Unavailable, e))?
                .ok_or_else(|| CommandError::new(ErrorCode::NotFound, "Falta la clave de emisión."))?,
        };
        let target = StreamTarget {
            id: destination.id.clone(),
            server: destination.server.clone(),
            key: key.expose().to_owned(),
            program,
        };
        Ok(self.engine.start_streaming(&target, &self.settings.encoding)?.name)
    }

    fn stop_streaming(&mut self, wanted: Option<&[String]>) -> Result<Reply> {
        let busy = |message: String| Err(CommandError::new(ErrorCode::Busy, message));
        let targets: Vec<(String, String)> = match wanted {
            Some(wanted) => self.wanted_destinations(wanted)?.into_iter().map(|d| (d.id, d.name)).collect(),
            None => {
                let live = self.streams.iter().filter(|s| !s.state.is_idle());
                live.map(|s| (s.destination.clone(), s.name.clone())).collect()
            }
        };
        if targets.is_empty() {
            return busy("No se está emitiendo.".into());
        }
        if let Some((_, name)) = targets.iter().find(|(id, _)| !self.is_live(id)) {
            return busy(format!("No se está emitiendo en «{name}»."));
        }
        for (id, _) in &targets {
            self.engine.stop_streaming(id)?;
            if let Some(stream) = self.streams.iter_mut().find(|s| s.destination == *id) {
                stream.state = OutputState::Stopping;
            }
        }
        self.touch();
        let names: Vec<String> = targets.into_iter().map(|(_, name)| name).collect();
        done(format!("Emisión detenida en {}.", quoted(&names)))
    }

    fn capture_preview(&mut self, scene: Option<&SceneId>) -> Result<Reply> {
        let scene = self.scene_or_active(scene)?;
        let (reference, canvas) = (SceneRef { id: scene.id.clone(), name: scene.name.clone() }, scene.canvas);
        let frame = self.engine.render_scene(&reference.id, canvas, PREVIEW_SIDE)?;
        let png_base64 = base64::engine::general_purpose::STANDARD.encode(frame.to_png());
        Ok(Reply::Image(Image { scene: reference, width: frame.width, height: frame.height, png_base64 }))
    }

    // ---- Lo que solo hace la persona -----------------------------------------

    pub fn admin(&mut self, request: Admin) -> Result<AdminReply> {
        let audit = |studio: &mut Self, action: String| {
            studio.audit.record("Tú", action, Outcome::Done, None);
        };
        match request {
            Admin::SetEncoding(encoding) => self.settings.encoding = encoding,
            Admin::SetRecordingDir(dir) => self.settings.recording_dir = dir,
            Admin::SetGlobalShortcuts(on) => self.settings.global_shortcuts = on,
            Admin::SaveDestination { id, name, server, key, canvas } => {
                self.save_destination(id, name, server, key, canvas)?;
            }
            Admin::SelectDestination { id, selected } => {
                self.settings.selected_destinations.retain(|d| *d != id);
                if selected && self.settings.destinations.iter().any(|d| d.id == id) {
                    self.settings.selected_destinations.push(id);
                }
            }
            Admin::DeleteDestination(id) => {
                if self.is_live(&id) {
                    return Err(CommandError::new(
                        ErrorCode::Busy,
                        "Detén la emisión en ese destino antes de eliminarlo.",
                    ));
                }
                self.secrets.delete(&id).map_err(|e| CommandError::new(ErrorCode::Unavailable, e))?;
                self.session_keys.remove(&id);
                self.with_key.remove(&id);
                self.settings.destinations.retain(|d| d.id != id);
                self.settings.selected_destinations.retain(|d| *d != id);
                self.streams.retain(|s| s.destination != id);
            }
            Admin::SetAssistantsEnabled(on) => {
                self.settings.assistants_enabled = on;
                if !on {
                    self.drop_pending(
                        ErrorCode::AssistantAccessOff,
                        "La persona ha desactivado los asistentes.",
                        |_| true,
                    );
                }
                audit(self, if on { "Activar asistentes" } else { "Desactivar asistentes" }.into());
            }
            Admin::AddClient { name, permissions } => {
                validate_name(&name)?;
                let (client, token) = Client::new(name.trim().to_owned(), permissions);
                audit(self, format!("Conectar el asistente «{}»", client.name));
                let id = client.id.clone();
                self.settings.clients.push(client);
                self.settings.assistants_enabled = true;
                self.save_settings();
                return Ok(AdminReply::Token { client: id, token });
            }
            Admin::SetClientPermissions { id, permissions } => {
                if let Some(client) = self.settings.clients.iter_mut().find(|c| c.id == id) {
                    client.permissions = permissions;
                    let name = client.name.clone();
                    audit(self, format!("Cambiar los permisos de «{name}»"));
                }
            }
            Admin::RevokeClient(id) => {
                let name = self.settings.clients.iter().find(|c| c.id == id).map(|c| c.name.clone());
                self.settings.clients.retain(|c| c.id != id);
                self.drop_pending(ErrorCode::Unauthorized, "El acceso se ha revocado.", |p| p.client == id);
                audit(self, format!("Revocar el acceso de «{}»", name.unwrap_or_default()));
            }
            Admin::Resolve { confirmation, decision } => {
                self.resolve(&confirmation, decision)?;
                return Ok(AdminReply::Done);
            }
            Admin::NewProject { name } => {
                validate_name(&name)?;
                let path = free_project(&self.paths.projects(), name.trim());
                self.switch_project(Project::new(name.trim()), ProjectStore::new(path))?;
            }
            Admin::OpenProject(path) => {
                let store = ProjectStore::new(path);
                let project = match store.load() {
                    Ok(LoadOutcome::Loaded(p)) => p,
                    Ok(LoadOutcome::Recovered { project, .. }) => {
                        self.notices.push(Notice::warning("El archivo estaba dañado: se abrió la copia anterior."));
                        project
                    }
                    Ok(LoadOutcome::Missing) => {
                        return Err(CommandError::new(ErrorCode::NotFound, "El archivo ya no existe."));
                    }
                    Err(e) => return Err(CommandError::new(ErrorCode::Invalid, e.to_string())),
                };
                self.switch_project(project, store)?;
            }
            Admin::SaveProjectAs(path) => {
                let store = ProjectStore::new(path);
                store.save(&self.project).map_err(|e| CommandError::new(ErrorCode::Unavailable, e.to_string()))?;
                self.settings.project = Some(store.path().to_owned());
                self.store = store;
                self.unsaved_since = None;
            }
            Admin::ApplyImport { json, mode } => {
                self.import(&json, mode)?;
                audit(self, "Importar escenas".into());
            }
            Admin::AllowPage(source) => {
                let (_, source) = self.source(&source)?;
                let (name, url) = (source.name.clone(), source.kind.page().map(str::to_owned));
                if let Some(url) = url.filter(|url| self.settings.allow_page(url)) {
                    self.sync(&self.project.clone())?;
                    audit(self, format!("Permitir la página «{name}» ({})", page_label(&url)));
                }
            }
            Admin::ClearAudit => self.audit.clear(),
        }
        self.save_settings();
        self.touch();
        Ok(AdminReply::Done)
    }

    fn save_destination(
        &mut self,
        id: Option<String>,
        name: String,
        server: String,
        key: Option<Secret>,
        canvas: Program,
    ) -> Result<()> {
        let mut destination = Destination::new(name.trim().to_owned(), server.trim().to_owned(), canvas);
        if let Some(id) = id {
            destination.id = id;
        }
        destination.validate()?;
        if let Some(key) = key.filter(|k| !k.is_empty()) {
            tramoya_engine::obs::redact_in_logs(key.expose());
            if let Err(e) = self.secrets.set(&destination.id, &key) {
                self.notices.push(Notice::warning(format!("{e} La clave servirá solo hasta cerrar Tramoya.")));
                self.session_keys.insert(destination.id.clone(), key);
            } else {
                self.session_keys.remove(&destination.id);
            }
            self.with_key.insert(destination.id.clone());
        }
        match self.settings.destinations.iter_mut().find(|d| d.id == destination.id) {
            Some(existing) => *existing = destination,
            None => {
                // El primero se marca solo; los siguientes no, para no emitir donde
                // nadie lo ha pedido.
                if self.settings.destinations.is_empty() {
                    self.settings.selected_destinations = vec![destination.id.clone()];
                }
                self.settings.destinations.push(destination);
            }
        }
        Ok(())
    }

    fn switch_project(&mut self, project: Project, store: ProjectStore) -> Result<()> {
        if !self.recording.is_idle() || self.any_live() {
            return Err(CommandError::new(
                ErrorCode::Busy,
                "Detén la grabación o la emisión antes de cambiar de proyecto.",
            ));
        }
        self.save_now();
        self.sync(&project)?;
        self.project = project;
        self.settings.project = Some(store.path().to_owned());
        self.store = store;
        self.undo.clear();
        self.redo.clear();
        self.last_merge = None;
        self.changed();
        Ok(())
    }

    fn import(&mut self, json: &str, mode: ImportMode) -> Result<()> {
        let lookup = self.all_devices();
        let plan = exchange::plan_import(json, &lookup).map_err(|m| CommandError::new(ErrorCode::Invalid, m))?;
        if !plan.errors.is_empty() {
            return Err(plan.errors.into());
        }
        let mut next = self.project.clone();
        let first = plan.scenes[0].id.clone();
        if mode == ImportMode::Replace {
            next.scenes.clear();
            next.vertical_scene = None;
        }
        for mut scene in plan.scenes {
            scene.name = next.free_scene_name(&scene.name);
            next.scenes.push(scene);
        }
        if mode == ImportMode::Replace {
            next.active_scene = first;
            if let Some(audio) = plan.audio {
                next.audio = audio;
            }
        }
        self.commit(next, None)
    }

    // ---- Paso del tiempo -----------------------------------------------------

    pub fn tick(&mut self) {
        for event in self.engine.poll() {
            self.on_event(event);
        }
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_tick).as_secs_f32();
        self.last_tick = now;
        let levels = self.engine.levels();
        self.peaks.retain(|id, _| levels.contains_key(id));
        for (id, level) in levels {
            // Sube al instante y baja despacio: así un pico corto se llega a ver.
            let peak = self.peaks.entry(id).or_insert(SILENCE_DB);
            *peak = level.max(*peak - 24.0 * elapsed).max(SILENCE_DB);
        }
        if self.pending.iter().any(|p| p.expires <= now) {
            self.drop_pending(ErrorCode::Expired, "Nadie respondió a tiempo en Tramoya.", |p| p.expires <= now);
        }
        if self.recording_ends.is_some_and(|t| t <= now)
            && let Err(e) = self.stop_recording()
        {
            self.notices.push(Notice::error(format!("No se pudo detener la grabación: {}", e.message)));
        }
        if self.unsaved_since.is_some_and(|t| now.duration_since(t) >= SAVE_DELAY) {
            self.save_now();
        }
    }

    fn reconnecting(&mut self, id: &str, now: bool) {
        if let Some(stream) = self.streams.iter_mut().find(|s| s.destination == id)
            && let OutputState::Active { reconnecting, .. } = &mut stream.state
        {
            *reconnecting = now;
        }
    }

    fn stream_ended(&mut self, id: &str, error: Option<String>) {
        let Some(index) = self.streams.iter().position(|s| s.destination == id) else { return };
        let name = self.streams[index].name.clone();
        if error.is_some() {
            self.streams[index] =
                StreamView { state: OutputState::Idle, error: error.clone(), ..self.streams[index].clone() };
        } else {
            self.streams.remove(index);
        }
        let others = self.streams.iter().any(|s| !matches!(s.state, OutputState::Idle | OutputState::Stopping));
        let notice = match error {
            Some(e) if others => Notice::error(format!("Se cortó la emisión en «{name}»: {e} Sigues en los demás.")),
            Some(e) => Notice::error(format!("Se cortó la emisión en «{name}»: {e}")),
            None if others => Notice::success(format!("Ya no emites en «{name}». Sigues en los demás.")),
            None => Notice::success(format!("Ha terminado la emisión en «{name}».")),
        };
        self.audit_end(&format!("Fin de la emisión en «{name}»"), &notice);
        self.notices.push(notice);
    }

    fn on_event(&mut self, event: EngineEvent) {
        let active = || OutputState::Active { since: jiff::Timestamp::now(), reconnecting: false };
        match event {
            EngineEvent::Started(OutputId::Recording) => {
                self.recording = active();
                let limit = self.recording_limit.map(|s| Duration::from_secs(s.into()));
                self.recording_ends = limit.map(|limit| Instant::now() + limit);
            }
            EngineEvent::Started(OutputId::Stream(id)) => {
                if let Some(stream) = self.streams.iter_mut().find(|s| s.destination == id) {
                    stream.state = active();
                    self.notices.push(Notice::info(format!("En directo en «{}».", stream.name)));
                }
            }
            EngineEvent::Stopped { output: OutputId::Recording, error } => {
                self.recording = OutputState::Idle;
                self.recording_ends = None;
                let file = self.recording_file.as_ref().map(|f| f.display().to_string()).unwrap_or_default();
                let notice = match error {
                    None => Notice::success(format!("Grabación guardada: {file}")),
                    Some(e) => Notice::error(format!("La grabación se detuvo: {e}")),
                };
                self.audit_end("Fin de la grabación", &notice);
                self.notices.push(notice);
            }
            EngineEvent::Stopped { output: OutputId::Stream(id), error } => self.stream_ended(&id, error),
            EngineEvent::Reconnecting(OutputId::Stream(id)) => self.reconnecting(&id, true),
            EngineEvent::Reconnected(OutputId::Stream(id)) => self.reconnecting(&id, false),
            EngineEvent::Reconnecting(OutputId::Recording) | EngineEvent::Reconnected(OutputId::Recording) => {}
        }
        self.touch();
    }

    fn audit_end(&mut self, action: &str, notice: &Notice) {
        let failed = notice.level == NoticeLevel::Error;
        let outcome = if failed { Outcome::Failed } else { Outcome::Done };
        self.audit.record("Tramoya", action.into(), outcome, failed.then(|| notice.text.clone()));
    }

    pub fn save_now(&mut self) {
        if self.unsaved_since.take().is_none() {
            return;
        }
        match self.store.save(&self.project) {
            Ok(()) => self.save_failed = false,
            Err(e) => {
                // Se reintenta con el siguiente cambio; se avisa una sola vez.
                if !std::mem::replace(&mut self.save_failed, true) {
                    self.notices.push(Notice::error(format!("No se pudo guardar el proyecto: {e}")));
                }
            }
        }
        self.touch();
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save(&self.paths.settings()) {
            self.notices.push(Notice::error(format!("No se pudieron guardar los ajustes: {e}")));
        }
    }
}

fn done(message: impl Into<String>) -> Result<Reply> {
    Ok(Reply::Done(Done { message: message.into(), file: None }))
}

/// Añade la escena detrás de `after` (o al final) y devuelve su identificador.
fn next_with(next: &mut Project, scene: Scene, after: Option<&SceneId>) -> SceneId {
    let id = scene.id.clone();
    let at = after.and_then(|a| next.scenes.iter().position(|s| &s.id == a)).map_or(next.scenes.len(), |i| i + 1);
    next.scenes.insert(at, scene);
    id
}

fn same_name(name: &str, wanted: &str) -> bool {
    name.to_lowercase() == wanted.trim().to_lowercase()
}

const DESTINATION: &str = "destino";

fn only<'a, T>(mut found: Vec<&'a T>, all: Vec<Choice>, what: &str, wanted: &str) -> Result<&'a T> {
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(CommandError::new(
            ErrorCode::NotFound,
            format!("No existe {} {what} «{wanted}».", if what == DESTINATION { "ningún" } else { "ninguna" }),
        )
        .hint("Usa uno de los «id» de «options».")
        .options(all)),
        _ => Err(CommandError::new(
            ErrorCode::Ambiguous,
            format!("Hay más de {} {what} «{wanted}».", if what == DESTINATION { "un" } else { "una" }),
        )
        .hint("Usa el «id» en lugar del nombre.")
        .options(all.into_iter().filter(|c| same_name(&c.name, wanted)))),
    }
}

/// Nombre de archivo sin caracteres problemáticos en Windows ni en Linux.
fn file_stem(name: &str) -> String {
    let clean: String =
        name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).take(60).collect();
    let clean = clean.trim().trim_end_matches('.').trim();
    if clean.is_empty() { "Grabación".into() } else { clean.to_owned() }
}

/// Nunca devuelve un archivo que ya exista: grabar no sobrescribe nada.
fn free_file(dir: &Path, name: &str) -> PathBuf {
    let base = format!("{} {}", file_stem(name), jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H-%M-%S"));
    let numbered = (2..).map(|n| dir.join(format!("{base} ({n}).mp4")));
    std::iter::once(dir.join(format!("{base}.mp4"))).chain(numbered).find(|p| !p.exists()).expect("rango infinito")
}

fn free_project(dir: &Path, name: &str) -> PathBuf {
    let base = file_stem(name);
    let numbered = (2..).map(|n| dir.join(format!("{base} {n}.json")));
    std::iter::once(dir.join(format!("{base}.json"))).chain(numbered).find(|p| !p.exists()).expect("rango infinito")
}

fn open_project(settings: &Settings, paths: &Paths, notices: &mut Vec<Notice>) -> (ProjectStore, Project) {
    const NAME: &str = "Mi proyecto";
    let path = settings.project.clone().unwrap_or_else(|| paths.projects().join(format!("{NAME}.json")));
    let store = ProjectStore::new(path);
    let problem = match store.load() {
        Ok(LoadOutcome::Loaded(project)) => return (store, project),
        Ok(LoadOutcome::Recovered { project, damaged }) => {
            notices.push(Notice::warning(format!(
                "El proyecto estaba dañado y se ha recuperado la copia anterior. El archivo dañado está en {}.",
                damaged.display()
            )));
            return (store, project);
        }
        Ok(LoadOutcome::Missing) if settings.project.is_none() => return (store, Project::new(NAME)),
        Ok(LoadOutcome::Missing) => format!("No se encontró {}.", store.path().display()),
        Err(e) => e.to_string(),
    };
    // El archivo con problemas no se toca: se empieza en uno nuevo.
    notices.push(Notice::error(format!("{problem} Se ha creado un proyecto nuevo.")));
    (ProjectStore::new(free_project(&paths.projects(), NAME)), Project::new(NAME))
}
