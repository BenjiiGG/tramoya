//! Motor multimedia: qué sabe hacer y cómo se le pide.
//!
//! El motor es declarativo: recibe el [`Project`] entero en [`Engine::sync`] y
//! ajusta sus fuentes para que coincidan. Quien lo usa no necesita saber qué
//! cambió, y deshacer o abrir otro proyecto no son casos especiales.

mod fake;
mod frame;
pub mod obs;
mod unavailable;

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tramoya_model::exchange::Device;
use tramoya_model::{Canvas, DeviceKind, InputId, Program, Project, SceneId, SourceId};

pub use fake::{FakeEngine, FakeState};
pub use frame::{Frame, NativeWindow, PreviewFeed};
pub use unavailable::UnavailableEngine;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EngineError {
    #[error("{0}")]
    Unavailable(String),
    #[error(
        "No se puede cambiar el tamaño del lienzo ni los fotogramas por segundo mientras se graba o se emite. Detén la salida primero."
    )]
    CanvasLocked,
    #[error(
        "No se puede apagar ni cambiar de tamaño el lienzo vertical mientras se emite. Detén primero lo que se emite en vertical."
    )]
    VerticalLocked,
    #[error("El lienzo vertical está apagado.")]
    VerticalOff,
    #[error("La vista previa de esta escena no está disponible: {0}")]
    Preview(String),
    #[error("No se pudo iniciar {what}: {reason}")]
    Start { what: &'static str, reason: String },
    #[error("Esa página no está abierta.")]
    NoPage,
    #[error("Ya está en marcha.")]
    AlreadyRunning,
    #[error("No está en marcha.")]
    NotRunning,
}

/// Lo que este equipo puede hacer de verdad, medido al arrancar.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Capabilities {
    pub engine: String,
    pub platform: String,
    /// API gráfica con la que compone.
    pub graphics: Option<String>,
    pub features: Vec<Feature>,
    pub video_encoders: Vec<VideoEncoder>,
}

impl Capabilities {
    pub fn supports(&self, id: &str) -> bool {
        self.features.iter().any(|f| f.id == id && f.available)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Feature {
    pub id: &'static str,
    pub label: &'static str,
    pub available: bool,
    /// Por qué no está o qué límites tiene aquí.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VideoEncoder {
    pub id: String,
    pub name: &'static str,
    pub hardware: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EncodingSettings {
    /// Identificador de codificador o `None` para el mejor disponible.
    pub encoder: Option<String>,
    pub stream_bitrate_kbps: u32,
    pub audio_bitrate_kbps: u32,
    /// 0 a 51 (menor es mejor), para grabar.
    pub recording_quality: u32,
}

impl EncodingSettings {
    /// Subida que necesita emitir a tantos destinos, en palabras: «unos 12,3 Mb/s».
    pub fn upload(&self, destinations: usize) -> String {
        let kbps = f64::from(self.stream_bitrate_kbps + self.audio_bitrate_kbps) * destinations as f64;
        format!("unos {:.1} Mb/s", kbps / 1000.0).replace('.', ",")
    }
}

impl Default for EncodingSettings {
    fn default() -> Self {
        Self { encoder: None, stream_bitrate_kbps: 6000, audio_bitrate_kbps: 160, recording_quality: 20 }
    }
}

/// Destino con la clave en claro. No implementa `Debug` ni `Serialize` a
/// propósito: la clave no debe poder acabar en un registro.
pub struct StreamTarget {
    /// Con el que se reconoce después esta salida.
    pub id: String,
    pub server: String,
    pub key: String,
    /// Lienzo que recibe.
    pub program: Program,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputId {
    Recording,
    /// Con el identificador de su [`StreamTarget`].
    Stream(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEvent {
    Started(OutputId),
    Stopped { output: OutputId, error: Option<String> },
    Reconnecting(OutputId),
    Reconnected(OutputId),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Stats {
    pub fps: f64,
    /// Compuestos desde que empezó la grabación o emisión en marcha.
    pub frames: u32,
    /// De ellos, los que no se compusieron a tiempo.
    pub lagged_frames: u32,
    /// Entregados al codificador, sumando los dos lienzos.
    pub output_frames: u32,
    /// De ellos, los que el codificador se saltó por no dar abasto.
    pub skipped_frames: u32,
    pub recording_bytes: u64,
    pub streams: Vec<StreamStats>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct StreamStats {
    pub destination: String,
    pub bytes: u64,
    pub total_frames: u32,
    /// Los que la red no dejó enviar a tiempo.
    pub dropped_frames: u32,
    /// 0 (sin atasco) a 1.
    pub congestion: f32,
}

impl Stats {
    /// Parte de los fotogramas que el equipo no ha compuesto o codificado a tiempo, de 0 a 1.
    pub fn skipped(&self) -> f32 {
        let share = |part, whole| if whole == 0 { 0.0 } else { part as f32 / whole as f32 };
        share(self.lagged_frames, self.frames).max(share(self.skipped_frames, self.output_frames))
    }
}

impl StreamStats {
    /// Parte de los fotogramas que se han perdido en la red, de 0 a 1.
    pub fn loss(&self) -> f32 {
        if self.total_frames == 0 { 0.0 } else { self.dropped_frames as f32 / self.total_frames as f32 }
    }
}

/// Pico del último bloque de audio, en dB relativos a fondo de escala.
pub const SILENCE_DB: f32 = -96.0;

pub trait Engine {
    fn capabilities(&self) -> &Capabilities;

    /// Dispositivos reales, consultados en el momento.
    fn devices(&mut self, kind: DeviceKind) -> Vec<Device>;

    /// Lleva el motor al estado del proyecto. Las fuentes que no se pueden crear
    /// se devuelven con el motivo; el resto funciona igualmente.
    fn sync(&mut self, project: &Project) -> Result<HashMap<SourceId, String>, EngineError>;

    /// Tamaño real de cada fuente. `(0, 0)` significa que aún no llega imagen.
    fn source_sizes(&self) -> HashMap<SourceId, (u32, u32)>;

    /// Vuelve a cargar una página web sin usar la copia guardada.
    fn reload_page(&mut self, source: &SourceId) -> Result<(), EngineError>;

    fn levels(&self) -> HashMap<InputId, f32>;

    /// El mismo canal durante toda la vida del motor, haya lienzo vertical o no.
    fn preview(&self, program: Program) -> PreviewFeed;

    /// Imagen de una escena cualquiera, aunque no sea la activa.
    fn render_scene(&mut self, scene: &SceneId, canvas: Canvas, max_side: u32) -> Result<Frame, EngineError>;

    /// Devuelve el codificador que se está usando.
    fn start_recording(&mut self, path: &Path, settings: &EncodingSettings) -> Result<VideoEncoder, EngineError>;
    fn stop_recording(&mut self) -> Result<(), EngineError>;
    /// Emite a un destino más. Los del mismo lienzo comparten un codificador, así
    /// que los ajustes son los del primero mientras quede alguno en marcha.
    fn start_streaming(
        &mut self,
        target: &StreamTarget,
        settings: &EncodingSettings,
    ) -> Result<VideoEncoder, EngineError>;
    fn stop_streaming(&mut self, id: &str) -> Result<(), EngineError>;

    fn poll(&mut self) -> Vec<EngineEvent>;
    fn stats(&self) -> Stats;
}
