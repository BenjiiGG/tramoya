//! Lo que el estudio cuenta de sí mismo.

use std::path::PathBuf;

use serde::Serialize;
use tramoya_engine::{Capabilities, Stats};
use tramoya_model::exchange::{Device, ImportPlan};
use tramoya_model::{AudioKind, Canvas, DeviceKind, InputId, Program, SceneId, SourceId, SourceKind, Transform};

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum OutputState {
    #[default]
    Idle,
    Starting,
    Active {
        since: jiff::Timestamp,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        reconnecting: bool,
    },
    Stopping,
}

impl OutputState {
    pub fn is_idle(&self) -> bool {
        *self == Self::Idle
    }
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Active { .. })
    }
}

/// Emisión a un destino.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StreamView {
    /// Identificador del destino.
    pub destination: String,
    pub name: String,
    /// Lienzo que está recibiendo.
    pub canvas: Program,
    #[serde(flatten)]
    pub state: OutputState,
    /// Por qué se cortó. Se conserva hasta volver a emitir en él.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Las emisiones vistas como una sola: en directo si alguna lo está, y
/// reconectando solo si ninguna llega al público.
pub(crate) fn overall(streams: &[StreamView]) -> OutputState {
    let active = streams.iter().filter_map(|s| match s.state {
        OutputState::Active { since, reconnecting } => Some((since, reconnecting)),
        _ => None,
    });
    if let Some((since, reconnecting)) = active.reduce(|a, b| (a.0.min(b.0), a.1 && b.1)) {
        return OutputState::Active { since, reconnecting };
    }
    let any = |state| streams.iter().any(|s| s.state == state);
    if any(OutputState::Starting) {
        OutputState::Starting
    } else if any(OutputState::Stopping) {
        OutputState::Stopping
    } else {
        OutputState::Idle
    }
}

/// Respuesta de una orden. Se serializa sin envoltorio.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum Reply {
    Done(Done),
    Capabilities(Capabilities),
    Status(Box<Status>),
    Scenes { scenes: Vec<SceneView> },
    Scene(SceneView),
    Source(SourceView),
    Sources { scene: SceneRef, sources: Vec<SourceView> },
    Devices { kind: DeviceKind, devices: Vec<Device> },
    Report(Report),
    Image(Image),
    Import(ImportPlan),
    Exported { json: String },
    Audio(AudioView),
}

#[derive(Debug, Clone, Serialize)]
pub struct Done {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Image {
    pub scene: SceneRef,
    pub width: u32,
    pub height: u32,
    pub png_base64: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SceneRef {
    pub id: SceneId,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SceneView {
    pub id: SceneId,
    pub name: String,
    /// Se ve en el lienzo principal.
    pub active: bool,
    /// Se ve en el lienzo vertical.
    pub on_vertical_canvas: bool,
    pub canvas: Canvas,
    /// De atrás hacia delante.
    pub sources: Vec<SourceView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceView {
    pub id: SourceId,
    pub name: String,
    pub visible: bool,
    #[serde(flatten)]
    pub kind: SourceKind,
    pub transform: Transform,
    /// Por qué no se ve, si se sabe.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AudioView {
    pub id: InputId,
    pub name: String,
    pub kind: AudioKind,
    pub volume_db: f32,
    pub muted: bool,
    /// Pico reciente en dB; -96 es silencio.
    pub peak_db: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub project: String,
    pub active_scene: SceneRef,
    /// La del lienzo vertical; nula si está apagado.
    pub vertical_scene: Option<SceneRef>,
    pub recording: OutputState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording_file: Option<PathBuf>,
    /// Segundos a los que se detendrá sola; ausente si no tiene límite.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording_limit: Option<u32>,
    /// En conjunto; el detalle de cada destino está en `streams`.
    pub streaming: OutputState,
    pub streams: Vec<StreamView>,
    pub audio: Vec<AudioView>,
    pub destinations: Vec<DestinationView>,
    pub performance: Stats,
    /// Lo que este asistente puede hacer; ausente cuando pregunta la persona.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub your_permissions: Option<crate::Permissions>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DestinationView {
    pub id: String,
    pub name: String,
    pub host: String,
    pub encrypted: bool,
    pub has_key: bool,
    pub selected: bool,
    /// Lienzo que recibe.
    pub canvas: Program,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckLevel {
    Ok,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    pub level: CheckLevel,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Resultado de comprobar si se puede grabar o emitir.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub ready: bool,
    pub summary: String,
    pub checks: Vec<Check>,
}
