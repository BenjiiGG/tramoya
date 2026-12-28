use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use tramoya_model::exchange::Device;
use tramoya_model::{Canvas, DeviceKind, InputId, Program, Project, SceneId, SourceId};

use crate::{
    Capabilities, EncodingSettings, Engine, EngineError, EngineEvent, Feature, Frame, OutputId, PreviewFeed, Stats,
    StreamStats, StreamTarget, VideoEncoder,
};

/// Lo que el motor simulado ha recibido, para comprobarlo en las pruebas.
#[derive(Default)]
pub struct FakeState {
    pub project: Option<Project>,
    pub recording: Option<std::path::PathBuf>,
    /// Destino, servidor y lienzo que recibe.
    pub streams: Vec<(String, String, Program)>,
    /// Destinos que no llegan a empezar.
    pub fail_stream: Vec<String>,
    pub devices: HashMap<DeviceKind, Vec<Device>>,
    pub events: Vec<EngineEvent>,
    pub levels: HashMap<InputId, f32>,
    pub fail_start: Option<String>,
    /// De cada mil fotogramas, los que no se componen y los que no se codifican a tiempo.
    pub lagged: u32,
    pub skipped: u32,
    /// Páginas que se ha pedido volver a cargar.
    pub reloaded: Vec<SourceId>,
}

/// Motor sin multimedia. Cumple el contrato y nada más: solo para pruebas.
pub struct FakeEngine {
    state: Arc<Mutex<FakeState>>,
    capabilities: Capabilities,
    previews: [PreviewFeed; 2],
}

impl FakeEngine {
    pub fn new() -> (Self, Arc<Mutex<FakeState>>) {
        let device = |id: &str, name: &str| Device { id: id.into(), name: name.into() };
        let state = Arc::new(Mutex::new(FakeState {
            devices: HashMap::from([
                (DeviceKind::Display, vec![device("mon1", "Monitor A"), device("mon2", "Monitor B")]),
                (DeviceKind::Camera, vec![device("cam1", "Cámara de prueba")]),
                (DeviceKind::Window, vec![device("win1", "Editor")]),
                (DeviceKind::Microphone, vec![device("mic1", "Micrófono de prueba")]),
                (DeviceKind::SystemAudio, vec![device("out1", "Altavoces")]),
            ]),
            ..FakeState::default()
        }));
        let feature = |id, label| Feature { id, label, available: true, note: None };
        let capabilities = Capabilities {
            engine: "simulado".into(),
            platform: "pruebas".into(),
            graphics: None,
            features: vec![
                feature("display_capture", "Captura de pantalla"),
                feature("window_capture", "Captura de ventana"),
                feature("camera", "Cámara"),
                feature("microphone", "Micrófono"),
                feature("system_audio", "Audio del sistema"),
                feature("recording", "Grabación"),
                feature("streaming", "Emisión RTMP/RTMPS"),
                feature("multistream", "Emisión a varios destinos"),
                feature("dual_canvas", "Lienzo vertical simultáneo"),
                feature("web_overlays", "Páginas web"),
            ],
            video_encoders: vec![encoder()],
        };
        (Self { state: state.clone(), capabilities, previews: Default::default() }, state)
    }
}

fn encoder() -> VideoEncoder {
    VideoEncoder { id: "fake".into(), name: "Simulado", hardware: false }
}

impl Engine for FakeEngine {
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn devices(&mut self, kind: DeviceKind) -> Vec<Device> {
        self.state.lock().devices.get(&kind).cloned().unwrap_or_default()
    }

    fn sync(&mut self, project: &Project) -> Result<HashMap<SourceId, String>, EngineError> {
        let mut state = self.state.lock();
        let busy = state.recording.is_some() || !state.streams.is_empty();
        let resized = |program| {
            let size = |p: &Project| p.on(program).map(|s| s.canvas);
            state.project.as_ref().is_some_and(|p| size(p) != size(project))
        };
        if busy && resized(Program::Main) {
            return Err(EngineError::CanvasLocked);
        }
        if state.streams.iter().any(|(.., p)| *p == Program::Vertical) && resized(Program::Vertical) {
            return Err(EngineError::VerticalLocked);
        }
        state.project = Some(project.clone());
        Ok(HashMap::new())
    }

    fn source_sizes(&self) -> HashMap<SourceId, (u32, u32)> {
        let state = self.state.lock();
        let sources = state.project.iter().flat_map(|p| &p.scenes).flat_map(|s| &s.sources);
        sources.map(|s| (s.id.clone(), (1920, 1080))).collect()
    }

    fn reload_page(&mut self, source: &SourceId) -> Result<(), EngineError> {
        self.state.lock().reloaded.push(source.clone());
        Ok(())
    }

    fn levels(&self) -> HashMap<InputId, f32> {
        self.state.lock().levels.clone()
    }

    fn preview(&self, program: Program) -> PreviewFeed {
        self.previews[program as usize].clone()
    }

    fn render_scene(&mut self, _: &SceneId, _: Canvas, _: u32) -> Result<Frame, EngineError> {
        Ok(Frame { width: 2, height: 2, rgba: vec![128; 16] })
    }

    fn start_recording(&mut self, path: &Path, _: &EncodingSettings) -> Result<VideoEncoder, EngineError> {
        let mut state = self.state.lock();
        if let Some(reason) = state.fail_start.clone() {
            return Err(EngineError::Start { what: "la grabación", reason });
        }
        std::fs::write(path, b"simulado")
            .map_err(|e| EngineError::Start { what: "la grabación", reason: e.to_string() })?;
        state.recording = Some(path.to_owned());
        state.events.push(EngineEvent::Started(OutputId::Recording));
        Ok(encoder())
    }

    fn stop_recording(&mut self) -> Result<(), EngineError> {
        let mut state = self.state.lock();
        state.recording.take().ok_or(EngineError::NotRunning)?;
        state.events.push(EngineEvent::Stopped { output: OutputId::Recording, error: None });
        Ok(())
    }

    fn start_streaming(&mut self, target: &StreamTarget, _: &EncodingSettings) -> Result<VideoEncoder, EngineError> {
        let mut state = self.state.lock();
        if state.streams.iter().any(|(id, ..)| *id == target.id) {
            return Err(EngineError::AlreadyRunning);
        }
        if state.fail_stream.contains(&target.id) {
            return Err(EngineError::Start { what: "la emisión", reason: "fallo simulado".into() });
        }
        if state.project.as_ref().is_none_or(|p| p.on(target.program).is_none()) {
            return Err(EngineError::VerticalOff);
        }
        state.streams.push((target.id.clone(), target.server.clone(), target.program));
        state.events.push(EngineEvent::Started(OutputId::Stream(target.id.clone())));
        Ok(encoder())
    }

    fn stop_streaming(&mut self, id: &str) -> Result<(), EngineError> {
        let mut state = self.state.lock();
        let index = state.streams.iter().position(|(s, ..)| s == id).ok_or(EngineError::NotRunning)?;
        state.streams.remove(index);
        state.events.push(EngineEvent::Stopped { output: OutputId::Stream(id.to_owned()), error: None });
        Ok(())
    }

    fn poll(&mut self) -> Vec<EngineEvent> {
        std::mem::take(&mut self.state.lock().events)
    }

    fn stats(&self) -> Stats {
        let state = self.state.lock();
        let stream =
            |(id, ..): &(String, String, Program)| StreamStats { destination: id.clone(), ..StreamStats::default() };
        Stats {
            fps: 30.0,
            frames: 1000,
            lagged_frames: state.lagged,
            output_frames: 1000,
            skipped_frames: state.skipped,
            streams: state.streams.iter().map(stream).collect(),
            ..Stats::default()
        }
    }
}
