use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tramoya_model::exchange::SourceSpec;
use tramoya_model::{
    AudioKind, Canvas, Color, Crop, DeviceKind, Fit, InputId, PageSize, Placement, SceneId, SourceId, Transform,
};

use crate::access::Permission;

/// Todo lo que se puede pedir al estudio. La interfaz y el servidor MCP usan
/// estas mismas órdenes y pasan por la misma validación.
///
/// Lo que solo puede hacer la persona (claves, permisos, abrir archivos) no está
/// aquí sino en [`crate::Admin`], que no se puede serializar: así es imposible
/// que llegue por el canal de los asistentes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    GetCapabilities,
    GetStatus,
    ListScenes,
    ListSources {
        /// Por defecto, la escena activa.
        #[serde(default)]
        scene: Option<SceneId>,
    },
    ListDevices {
        kind: DeviceKind,
    },
    ValidateSetup {
        purpose: Purpose,
    },
    CapturePreview {
        #[serde(default)]
        scene: Option<SceneId>,
    },
    CheckConfirmation {
        id: String,
    },
    ExportScenes,
    PlanImport {
        json: String,
    },

    CreateScene {
        name: String,
        #[serde(default)]
        canvas: CanvasChoice,
        #[serde(default)]
        activate: bool,
    },
    DuplicateScene {
        scene: SceneId,
        #[serde(default)]
        name: Option<String>,
        /// Si cambia la orientación, las fuentes se reparten de nuevo.
        #[serde(default)]
        canvas: Option<CanvasChoice>,
        #[serde(default)]
        activate: bool,
    },
    RenameScene {
        scene: SceneId,
        name: String,
    },
    MoveScene {
        scene: SceneId,
        index: usize,
    },
    DeleteScene {
        scene: SceneId,
    },
    /// Con el lienzo vertical encendido, una escena vertical va a ese lienzo y
    /// las demás al principal.
    SetActiveScene {
        scene: SceneId,
    },
    /// Enciende o apaga el lienzo vertical que se compone a la vez que el principal.
    SetVerticalCanvas {
        on: bool,
        /// Escena vertical que mostrar. Por defecto, la que haya; si no hay
        /// ninguna, se crea a partir de la activa.
        #[serde(default)]
        scene: Option<SceneId>,
    },

    AddSource {
        #[serde(default)]
        scene: Option<SceneId>,
        source: SourceSpec,
    },
    UpdateSource {
        source: SourceId,
        change: SourceChange,
    },
    UpdateSourceTransform {
        source: SourceId,
        change: TransformChange,
    },
    SetSourceVisibility {
        source: SourceId,
        visible: bool,
    },
    RemoveSource {
        source: SourceId,
    },
    /// Vuelve a cargar una página web desde el servidor.
    ReloadPage {
        source: SourceId,
    },

    SetAudioLevel {
        input: InputId,
        level: Level,
    },
    SetAudioMute {
        input: InputId,
        muted: bool,
    },
    AddAudioInput {
        kind: AudioKind,
        /// `None` es el dispositivo predeterminado.
        #[serde(default)]
        device: Option<String>,
    },
    UpdateAudioInput {
        input: InputId,
        #[serde(default)]
        name: Option<String>,
        /// Ausente, no cambia; `null`, el predeterminado del sistema.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        device: Option<Option<String>>,
    },
    RemoveAudioInput {
        input: InputId,
    },

    UpdateProject {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        fps: Option<u32>,
    },

    StartRecording {
        #[serde(default)]
        name: Option<String>,
        /// Se detiene sola al cumplirse. Por defecto, sigue hasta que alguien la detenga.
        #[serde(default)]
        seconds: Option<u32>,
    },
    StopRecording,
    StartStreaming {
        /// Identificadores o nombres. Por defecto, los marcados en la aplicación.
        #[serde(default)]
        destinations: Option<Vec<String>>,
    },
    StopStreaming {
        /// Identificadores o nombres. Por defecto, todos.
        #[serde(default)]
        destinations: Option<Vec<String>>,
    },

    Undo,
    Redo,
}

fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Recording,
    Streaming,
}

/// `horizontal`, `vertical` o un tamaño exacto.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CanvasChoice {
    /// 1920×1080.
    #[default]
    Horizontal,
    /// 1080×1920.
    Vertical,
    /// Tamaño exacto en píxeles (pares, de 128 a 4096).
    Custom(Canvas),
}

impl CanvasChoice {
    pub fn canvas(self) -> Canvas {
        match self {
            Self::Horizontal => Canvas::HORIZONTAL,
            Self::Vertical => Canvas::VERTICAL,
            Self::Custom(canvas) => canvas,
        }
    }
}

/// Volumen absoluto o relativo; relativo es lo que se pide al decir «baja un poco».
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// De -60 a +12; 0 deja el sonido como llega.
    Db(f32),
    /// Se suma al actual: -6 lo baja un poco, +6 lo sube un poco.
    ChangeDb(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StackOrder {
    /// Por encima de todas.
    Front,
    /// Por debajo de todas.
    Back,
    Forward,
    Backward,
}

/// Lo que no se indica no cambia.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct TransformChange {
    /// Colocación con nombre. Si también hay x, y, width o height, mandan estos.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    /// Píxeles del lienzo, desde la esquina superior izquierda.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// Píxeles que se recortan de cada lado de la imagen original.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop: Option<Crop>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<Fit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<StackOrder>,
}

impl TransformChange {
    pub fn apply(&self, transform: &mut Transform, canvas: Canvas) {
        if let Some(placement) = self.placement {
            let placed = Transform::placed(placement, canvas);
            *transform = Transform { crop: transform.crop, fit: transform.fit, ..placed };
        }
        transform.x = self.x.unwrap_or(transform.x);
        transform.y = self.y.unwrap_or(transform.y);
        transform.width = self.width.unwrap_or(transform.width);
        transform.height = self.height.unwrap_or(transform.height);
        transform.crop = self.crop.unwrap_or(transform.crop);
        transform.fit = self.fit.unwrap_or(transform.fit);
    }
}

/// Lo que no se indica no cambia.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct SourceChange {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Para pantalla, ventana y cámara.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Para imágenes: ruta absoluta de un archivo local.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Para páginas web: dirección completa.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Para páginas web: ventana en la que se dibuja.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_size: Option<PageSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

impl Command {
    /// Permiso que necesita un asistente.
    pub fn permission(&self) -> Permission {
        match self {
            Self::GetCapabilities
            | Self::GetStatus
            | Self::ListScenes
            | Self::ListSources { .. }
            | Self::ListDevices { .. }
            | Self::ValidateSetup { .. }
            | Self::CapturePreview { .. }
            | Self::CheckConfirmation { .. }
            | Self::ExportScenes
            | Self::PlanImport { .. } => Permission::Read,
            Self::StartRecording { .. } | Self::StopRecording => Permission::Record,
            Self::StartStreaming { .. } | Self::StopStreaming { .. } => Permission::Stream,
            _ => Permission::Edit,
        }
    }

    /// Las consultas no se anotan: llenarían el registro sin aportar nada. La
    /// vista previa sí, porque saca una imagen de la pantalla.
    pub(crate) fn is_audited(&self) -> bool {
        self.permission() != Permission::Read || matches!(self, Self::CapturePreview { .. })
    }

    /// Cambios continuos (arrastrar, deslizar, escribir) que en el historial
    /// deben contar como uno.
    pub(crate) fn merge_key(&self) -> Option<String> {
        match self {
            Self::UpdateSourceTransform { source, change } if change.order.is_none() => Some(format!("t{source}")),
            Self::UpdateSource { source, .. } => Some(format!("s{source}")),
            Self::SetAudioLevel { input, .. } => Some(format!("a{input}")),
            Self::RenameScene { scene, .. } => Some(format!("n{scene}")),
            _ => None,
        }
    }
}
