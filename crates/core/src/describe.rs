//! Cómo se cuenta el estudio a la interfaz, a los asistentes y al registro.

use std::sync::Arc;

use tramoya_engine::SILENCE_DB;
use tramoya_model::exchange::SourceSpec;
use tramoya_model::{AudioInput, InputId, Program, Scene, SceneId, Source, SourceId, SourceKind, page_label};

use crate::command::SourceChange;
use crate::confirm::Pending;
use crate::service::Snapshot;
use crate::studio::Studio;
use crate::view::*;
use crate::{Actor, Command, CommandError};

type Result<T, E = CommandError> = std::result::Result<T, E>;

impl Studio {
    pub(crate) fn scene_view(&self, scene: &Scene) -> SceneView {
        SceneView {
            id: scene.id.clone(),
            name: scene.name.clone(),
            active: scene.id == self.project.active_scene,
            on_vertical_canvas: self.project.vertical_scene.as_ref() == Some(&scene.id),
            canvas: scene.canvas,
            sources: scene.sources.iter().map(|s| self.source_view(s)).collect(),
        }
    }

    pub(crate) fn source_view(&self, source: &Source) -> SourceView {
        SourceView {
            id: source.id.clone(),
            name: source.name.clone(),
            visible: source.visible,
            kind: without_secrets(&source.kind),
            transform: source.transform,
            problem: self.problems.get(&source.id).cloned(),
        }
    }

    pub(crate) fn audio_view(&self, input: &AudioInput) -> AudioView {
        AudioView {
            id: input.id.clone(),
            name: input.name.clone(),
            kind: input.kind,
            volume_db: input.volume_db,
            muted: input.muted,
            peak_db: self.peaks.get(&input.id).copied().unwrap_or(SILENCE_DB).round(),
        }
    }

    pub(crate) fn scene_reply(&self, id: &SceneId) -> Result<Reply> {
        self.scene(id).map(|s| Reply::Scene(self.scene_view(s)))
    }

    pub(crate) fn source_reply(&self, id: &SourceId) -> Result<Reply> {
        self.source(id).map(|(_, s)| Reply::Source(self.source_view(s)))
    }

    pub(crate) fn audio_reply(&self, id: &InputId) -> Result<Reply> {
        self.input(id).map(|a| Reply::Audio(self.audio_view(a)))
    }

    pub(crate) fn destinations(&self) -> Vec<DestinationView> {
        self.settings
            .destinations
            .iter()
            .map(|d| DestinationView {
                id: d.id.clone(),
                name: d.name.clone(),
                host: d.host().to_owned(),
                encrypted: d.is_encrypted(),
                has_key: self.with_key.contains(&d.id),
                selected: self.settings.is_selected(&d.id),
                canvas: d.canvas,
            })
            .collect()
    }

    pub(crate) fn status(&self, actor: &Actor) -> Status {
        let reference = |s: &Scene| SceneRef { id: s.id.clone(), name: s.name.clone() };
        let running = !self.recording.is_idle();
        Status {
            project: self.project.name.clone(),
            active_scene: reference(self.project.active()),
            vertical_scene: self.project.on(Program::Vertical).map(reference),
            recording: self.recording.clone(),
            recording_file: self.recording_file.clone().filter(|_| running),
            recording_limit: self.recording_limit.filter(|_| running),
            streaming: overall(&self.streams),
            streams: self.streams.clone(),
            audio: self.project.audio.iter().map(|a| self.audio_view(a)).collect(),
            destinations: self.destinations(),
            performance: self.engine.stats(),
            your_permissions: match actor {
                Actor::User => None,
                Actor::Assistant { permissions, .. } => Some(*permissions),
            },
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            project: self.project.clone(),
            project_path: self.store.path().to_owned(),
            unsaved: self.unsaved_since.is_some() || self.save_failed,
            capabilities: self.engine.capabilities().clone(),
            engine_error: self.engine_error.clone(),
            recording: self.recording.clone(),
            recording_file: self.recording_file.clone(),
            recording_limit: self.recording_limit,
            streaming: overall(&self.streams),
            streams: self.streams.clone(),
            problems: self.problems.clone(),
            sizes: self.engine.source_sizes(),
            stats: self.engine.stats(),
            confirmations: self.pending.iter().map(Pending::view).collect(),
            settings: self.settings.clone(),
            destinations: self.destinations(),
            audit: Arc::new(self.audit.recent()),
            can_undo: !self.undo.is_empty(),
            can_redo: !self.redo.is_empty(),
            bridge_error: None,
        }
    }

    /// Frase para el registro. Nunca incluye textos, claves ni rutas.
    pub(crate) fn describe(&self, command: &Command) -> String {
        let scene = |id: &SceneId| self.scene(id).map_or_else(|_| "?".into(), |s| s.name.clone());
        let source = |id: &SourceId| self.source(id).map_or_else(|_| "?".into(), |(_, s)| s.name.clone());
        let to = |wanted: &Option<Vec<String>>| {
            let names = wanted.iter().flatten().map(|w| self.destination(w).map_or_else(|_| "?".into(), |d| d.name));
            let names: Vec<String> = names.collect();
            if names.is_empty() { String::new() } else { format!(" en {}", quoted(&names)) }
        };
        let input = |id: &InputId| self.input(id).map_or_else(|_| "?".into(), |a| a.name.clone());
        match command {
            Command::CapturePreview { .. } => "Ver una imagen de la escena".into(),
            Command::CreateScene { name, .. } => format!("Crear la escena «{name}»"),
            Command::DuplicateScene { scene: id, .. } => format!("Duplicar la escena «{}»", scene(id)),
            Command::RenameScene { scene: id, .. } => format!("Cambiar el nombre de la escena «{}»", scene(id)),
            Command::MoveScene { scene: id, .. } => format!("Mover la escena «{}»", scene(id)),
            Command::DeleteScene { scene: id } => format!("Eliminar la escena «{}»", scene(id)),
            Command::SetActiveScene { scene: id } => format!("Activar la escena «{}»", scene(id)),
            Command::SetVerticalCanvas { on: true, .. } => "Encender el lienzo vertical".into(),
            Command::SetVerticalCanvas { on: false, .. } => "Apagar el lienzo vertical".into(),
            Command::AddSource { source: SourceSpec { url: Some(url), .. }, .. } => {
                format!("Añadir una página web ({})", page_label(url))
            }
            Command::UpdateSource { source: id, change: SourceChange { url: Some(url), .. } } => {
                format!("Cambiar la página de «{}» ({})", source(id), page_label(url))
            }
            Command::ReloadPage { source: id } => format!("Volver a cargar «{}»", source(id)),
            Command::AddSource { source: spec, .. } => {
                let kind = serde_json::to_value(spec.kind).expect("siempre serializable");
                format!("Añadir una fuente ({})", kind.as_str().unwrap_or_default())
            }
            Command::UpdateSource { source: id, .. } => format!("Cambiar la fuente «{}»", source(id)),
            Command::UpdateSourceTransform { source: id, .. } => format!("Colocar la fuente «{}»", source(id)),
            Command::SetSourceVisibility { source: id, visible } => {
                format!("{} la fuente «{}»", if *visible { "Mostrar" } else { "Ocultar" }, source(id))
            }
            Command::RemoveSource { source: id } => format!("Quitar la fuente «{}»", source(id)),
            Command::SetAudioLevel { input: id, .. } => format!("Cambiar el volumen de «{}»", input(id)),
            Command::SetAudioMute { input: id, muted } => {
                format!("{} «{}»", if *muted { "Silenciar" } else { "Activar el sonido de" }, input(id))
            }
            Command::AddAudioInput { .. } => "Añadir una entrada de audio".into(),
            Command::UpdateAudioInput { input: id, .. } => format!("Cambiar la entrada «{}»", input(id)),
            Command::RemoveAudioInput { input: id } => format!("Quitar la entrada «{}»", input(id)),
            Command::UpdateProject { .. } => "Cambiar el proyecto".into(),
            Command::StartRecording { seconds: Some(s), .. } => format!("Grabar durante {s} s"),
            Command::StartRecording { .. } => "Empezar a grabar".into(),
            Command::StopRecording => "Detener la grabación".into(),
            Command::StartStreaming { destinations } => format!("Empezar a emitir{}", to(destinations)),
            Command::StopStreaming { destinations } => format!("Detener la emisión{}", to(destinations)),
            Command::Undo => "Deshacer".into(),
            Command::Redo => "Rehacer".into(),
            _ => "Consultar".into(),
        }
    }
}

/// La dirección de una página puede llevar una clave: se cuenta solo de qué sitio es.
fn without_secrets(kind: &SourceKind) -> SourceKind {
    match kind {
        SourceKind::Web { url, page_size } => SourceKind::Web { url: page_label(url), page_size: *page_size },
        other => other.clone(),
    }
}

/// «A», «B» y «C».
pub fn quoted(names: &[String]) -> String {
    listed(&names.iter().map(|n| format!("«{n}»")).collect::<Vec<_>>())
}

pub(crate) fn listed(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} y {last}", first.join(", ")),
    }
}
