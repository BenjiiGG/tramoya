use std::collections::HashMap;
use std::path::Path;

use tramoya_model::exchange::Device;
use tramoya_model::{Canvas, DeviceKind, InputId, Program, Project, SceneId, SourceId};

use crate::{
    Capabilities, EncodingSettings, Engine, EngineError, EngineEvent, Frame, PreviewFeed, Stats, StreamTarget,
    VideoEncoder,
};

/// Ocupa el sitio del motor cuando no arranca: el proyecto se puede abrir y
/// editar, y todo lo demás explica por qué no funciona.
pub struct UnavailableEngine {
    reason: String,
    capabilities: Capabilities,
}

impl UnavailableEngine {
    pub fn new(reason: String) -> Self {
        let capabilities = Capabilities {
            engine: "no disponible".into(),
            platform: std::env::consts::OS.into(),
            ..Default::default()
        };
        Self { reason, capabilities }
    }

    fn error<T>(&self) -> Result<T, EngineError> {
        Err(EngineError::Unavailable(self.reason.clone()))
    }
}

impl Engine for UnavailableEngine {
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }
    fn devices(&mut self, _: DeviceKind) -> Vec<Device> {
        Vec::new()
    }
    fn sync(&mut self, _: &Project) -> Result<HashMap<SourceId, String>, EngineError> {
        Ok(HashMap::new())
    }
    fn source_sizes(&self) -> HashMap<SourceId, (u32, u32)> {
        HashMap::new()
    }
    fn reload_page(&mut self, _: &SourceId) -> Result<(), EngineError> {
        self.error()
    }
    fn levels(&self) -> HashMap<InputId, f32> {
        HashMap::new()
    }
    fn preview(&self, _: Program) -> PreviewFeed {
        PreviewFeed::default()
    }
    fn render_scene(&mut self, _: &SceneId, _: Canvas, _: u32) -> Result<Frame, EngineError> {
        self.error()
    }
    fn start_recording(&mut self, _: &Path, _: &EncodingSettings) -> Result<VideoEncoder, EngineError> {
        self.error()
    }
    fn stop_recording(&mut self) -> Result<(), EngineError> {
        Err(EngineError::NotRunning)
    }
    fn start_streaming(&mut self, _: &StreamTarget, _: &EncodingSettings) -> Result<VideoEncoder, EngineError> {
        self.error()
    }
    fn stop_streaming(&mut self, _: &str) -> Result<(), EngineError> {
        Err(EngineError::NotRunning)
    }
    fn poll(&mut self) -> Vec<EngineEvent> {
        Vec::new()
    }
    fn stats(&self) -> Stats {
        Stats::default()
    }
}
