//! Motor real, sobre libobs.
//!
//! Todo ocurre en el hilo que crea el [`ObsEngine`]. Los objetos se reutilizan
//! por contenido: la misma cámara en dos escenas es una sola fuente de libobs,
//! porque la mayoría de cámaras no admiten abrirse dos veces.

mod catalog;
mod display;
mod handles;
mod output;
#[cfg(windows)]
mod pacer;
mod preview;
mod runtime;
mod service;
mod web;

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tramoya_model::exchange::{Device, device_label};
use tramoya_model::{
    AudioInput, AudioKind, Canvas, DeviceKind, Fit, InputId, Program, Project, Scene, SceneId, Source as ModelSource,
    SourceId, SourceKind, Transform,
};
use tramoya_obs_sys as sys;
use tramoya_obs_sys::Obs;

use self::catalog::{PORTAL, Platform, Registered};
use self::handles::{Encoder, Output, Service, Source};
use self::output::{Encoders, Running, Signal};
use self::preview::Preview;
pub use self::runtime::{ENGINE_DIR_ENV, redact_in_logs};
use crate::{
    Capabilities, EncodingSettings, Engine, EngineError, EngineEvent, Frame, OutputId, PreviewFeed, SILENCE_DB, Stats,
    StreamStats, StreamTarget, VideoEncoder,
};

/// Canal 0: programa. Del 1 en adelante: mezclador.
const FIRST_AUDIO_CHANNEL: u32 = 1;

struct SceneItem {
    ptr: *mut sys::obs_sceneitem_t,
    key: String,
    applied: Option<(Transform, bool)>,
}

struct SceneEntry {
    ptr: *mut sys::obs_scene_t,
    items: HashMap<SourceId, SceneItem>,
}

struct SharedSource {
    source: Source,
    type_id: &'static str,
}

struct AudioChannel {
    channel: u32,
    kind: AudioKind,
    device: Option<String>,
    source: Source,
    meter: *mut sys::obs_volmeter_t,
    /// Pico en bits de `f32`; lo escribe el hilo de audio.
    peak: *mut AtomicU32,
}

/// Segundo lienzo, compuesto a la vez que el principal y con su propio vídeo.
struct Vertical {
    ptr: *mut sys::obs_canvas_t,
    video: (Canvas, u32),
    preview: Option<Preview>,
}

/// Una emisión en marcha.
struct Stream {
    destination: String,
    program: Program,
    running: Running,
}

pub struct ObsEngine {
    obs: &'static Obs,
    platform: Platform,
    capabilities: Capabilities,
    preview: Option<Preview>,
    feeds: [PreviewFeed; 2],
    video: Option<(Canvas, u32)>,
    vertical: Option<Vertical>,
    graphics_module: PathBuf,
    sources: HashMap<String, SharedSource>,
    scenes: HashMap<SceneId, SceneEntry>,
    audio: HashMap<InputId, AudioChannel>,
    recording: Option<Running>,
    streams: Vec<Stream>,
    /// Fotogramas compuestos y tardíos cuando empezó la primera salida en marcha.
    counted_from: (u32, u32),
    #[cfg(windows)]
    alarm: Option<&'static pacer::Alarm>,
    #[cfg(windows)]
    pacer: Option<pacer::Pacer>,
    portal_tokens: PortalTokens,
    /// Arrancar el navegador cuesta tiempo y memoria: espera a la primera página.
    browser: Option<Result<(), String>>,
}

impl ObsEngine {
    pub fn new(config_dir: &Path) -> Result<Self, EngineError> {
        let layout = runtime::layout();
        let runtime = runtime::start(config_dir, &layout)?;
        let obs = runtime.obs;
        #[cfg(windows)]
        let (platform, graphics_module) = {
            let bin = layout.libraries[0].parent().unwrap_or(Path::new("")).to_owned();
            (Platform::Windows, bin.join("libobs-d3d11.dll"))
        };
        #[cfg(not(windows))]
        let (platform, graphics_module) = (
            match runtime.session {
                runtime::Session::Wayland => Platform::Wayland,
                runtime::Session::X11 => Platform::X11,
            },
            PathBuf::from("libobs-opengl"),
        );
        let mut engine = Self {
            obs,
            platform,
            capabilities: Capabilities::default(),
            preview: None,
            feeds: Default::default(),
            video: None,
            vertical: None,
            graphics_module,
            sources: HashMap::new(),
            scenes: HashMap::new(),
            audio: HashMap::new(),
            recording: None,
            streams: Vec::new(),
            counted_from: (0, 0),
            #[cfg(windows)]
            alarm: pacer::Alarm::new(obs),
            #[cfg(windows)]
            pacer: None,
            portal_tokens: PortalTokens::load(config_dir),
            browser: None,
        };
        engine.reset_video(Canvas::HORIZONTAL, 30)?;
        runtime::load_modules(obs, &layout);
        // SAFETY: entra y sale del contexto; la cadena se copia dentro.
        let graphics = unsafe {
            (obs.obs_enter_graphics)();
            let name = runtime::string((obs.gs_get_device_name)());
            (obs.obs_leave_graphics)();
            name
        };
        engine.capabilities = Registered::read(obs).capabilities(
            platform,
            format!("libobs {}", runtime.version),
            (!graphics.is_empty()).then_some(graphics),
        );
        engine.feeds.iter().for_each(|f| f.set_enabled(true));
        // SAFETY: nulo es el lienzo principal, que vive tanto como libobs.
        let preview = unsafe { Preview::install(obs, std::ptr::null_mut(), engine.preview(Program::Main)) };
        preview.set_canvas(Canvas::HORIZONTAL, 30);
        engine.preview = Some(preview);
        Ok(engine)
    }

    fn reset_video(&mut self, canvas: Canvas, fps: u32) -> Result<(), EngineError> {
        if self.video == Some((canvas, fps)) {
            return Ok(());
        }
        if self.recording.is_some() || !self.streams.is_empty() {
            return Err(EngineError::CanvasLocked);
        }
        let module = runtime::path_cstr(&self.graphics_module);
        let mut info = video_info(&module, canvas, fps);
        #[cfg(windows)]
        drop(self.pacer.take());
        // SAFETY: la estructura y la cadena viven durante la llamada.
        match unsafe { (self.obs.obs_reset_video)(&mut info) } {
            sys::OBS_VIDEO_SUCCESS => {}
            sys::OBS_VIDEO_NOT_SUPPORTED => {
                return Err(EngineError::Unavailable(
                    "La tarjeta gráfica o su controlador no tienen lo necesario (Direct3D 11 u OpenGL 3.3).".into(),
                ));
            }
            sys::OBS_VIDEO_MODULE_NOT_FOUND => {
                return Err(EngineError::Unavailable("Falta el módulo gráfico de libobs.".into()));
            }
            code => {
                return Err(EngineError::Unavailable(format!("libobs no pudo iniciar el vídeo (código {code}).")));
            }
        }
        #[cfg(windows)]
        {
            self.pacer = self.alarm.and_then(pacer::Pacer::start);
        }
        self.video = Some((canvas, fps));
        if let Some(preview) = &self.preview {
            preview.set_canvas(canvas, fps);
        }
        Ok(())
    }

    /// Enciende, ajusta o apaga el segundo lienzo. Al apagarlo o cambiarlo de
    /// tamaño desaparece su vídeo, así que no puede haber nadie usándolo.
    fn reset_vertical(&mut self, wanted: Option<(Canvas, u32)>) -> Result<(), EngineError> {
        if self.vertical.as_ref().map(|v| v.video) == wanted {
            return Ok(());
        }
        if self.streams.iter().any(|s| s.program == Program::Vertical) {
            return Err(EngineError::VerticalLocked);
        }
        let Some((canvas, fps)) = wanted else {
            self.vertical.take().into_iter().for_each(|v| self.release_vertical(v));
            return Ok(());
        };
        let failed = || EngineError::Unavailable("El motor no pudo componer el lienzo vertical.".into());
        let module = runtime::path_cstr(&self.graphics_module);
        let mut info = video_info(&module, canvas, fps);
        if let Some(vertical) = &mut self.vertical {
            // SAFETY: lienzo nuestro, sin codificadores; la estructura vive durante la llamada.
            if !unsafe { (self.obs.obs_canvas_reset_video)(vertical.ptr, &mut info) } {
                self.vertical.take().into_iter().for_each(|v| self.release_vertical(v));
                return Err(failed());
            }
            vertical.video = (canvas, fps);
        } else {
            // SAFETY: cadena y estructura viven durante la llamada; libobs copia ambas.
            let ptr = unsafe {
                (self.obs.obs_canvas_create_private)(c"vertical".as_ptr(), &mut info, sys::OBS_CANVAS_DEVICE)
            };
            if ptr.is_null() {
                return Err(failed());
            }
            let feed = self.preview(Program::Vertical);
            // SAFETY: `release_vertical` quita la vista previa antes que el lienzo.
            let preview = Some(unsafe { Preview::install(self.obs, ptr, feed) });
            self.vertical = Some(Vertical { ptr, video: (canvas, fps), preview });
        }
        if let Some(preview) = self.vertical.as_ref().and_then(|v| v.preview.as_ref()) {
            preview.set_canvas(canvas, fps);
        }
        Ok(())
    }

    fn release_vertical(&self, mut vertical: Vertical) {
        vertical.preview = None;
        // SAFETY: es la única referencia y ya nadie lo dibuja ni lo comprime.
        unsafe {
            (self.obs.obs_canvas_set_channel)(vertical.ptr, 0, std::ptr::null_mut());
            (self.obs.obs_canvas_release)(vertical.ptr);
        }
    }

    /// Los retrasos de antes de empezar no cuentan: arrancar una fuente ya causa alguno.
    fn count_from_here(&mut self) {
        if self.recording.is_none() && self.streams.is_empty() {
            // SAFETY: funciones de consulta sin parámetros.
            self.counted_from = unsafe { ((self.obs.obs_get_total_frames)(), (self.obs.obs_get_lagged_frames)()) };
        }
    }

    /// Salida de vídeo de un lienzo. Cambia cada vez que cambia su tamaño.
    fn video(&self, program: Program) -> Option<*mut sys::video_t> {
        // SAFETY: punteros válidos mientras viva el motor.
        let video = unsafe {
            match program {
                Program::Main => (self.obs.obs_get_video)(),
                Program::Vertical => (self.obs.obs_canvas_get_video)(self.vertical.as_ref()?.ptr),
            }
        };
        (!video.is_null()).then_some(video)
    }

    /// Identidad de una fuente por contenido. Dos fuentes con la misma clave
    /// comparten captura; en el portal cada una es una elección distinta.
    fn key(source: &ModelSource) -> String {
        match &source.kind {
            SourceKind::Display { device } if device == PORTAL => format!("portal:{}", source.id),
            kind => serde_json::to_string(kind).expect("el modelo siempre es serializable"),
        }
    }

    fn settings(&self, source: &ModelSource) -> Option<(&'static str, Value)> {
        let (type_id, mut settings) = self.platform.visual(&source.kind)?;
        if source.kind.device() == Some(PORTAL)
            && let Some(token) = self.portal_tokens.get(&source.id)
        {
            settings["RestoreToken"] = json!(token);
        }
        Some((type_id, settings))
    }

    fn sync_scenes(&mut self, project: &Project) -> HashMap<SourceId, String> {
        let wanted: HashSet<String> = project.scenes.iter().flat_map(|s| &s.sources).map(Self::key).collect();
        self.scenes.retain(|id, entry| {
            let keep = project.scene(id).is_some();
            if !keep {
                release_scene(self.obs, entry);
            }
            keep
        });
        let mut problems = HashMap::new();
        for scene in &project.scenes {
            self.sync_scene(scene, &wanted, &mut problems);
        }
        // Las claves ya no usadas sueltan el dispositivo aquí.
        self.sources.retain(|key, _| wanted.contains(key));
        self.portal_tokens.collect(&self.sources);
        problems
    }

    fn sync_scene(&mut self, scene: &Scene, wanted: &HashSet<String>, problems: &mut HashMap<SourceId, String>) {
        let obs = self.obs;
        let mut entry = self.scenes.remove(&scene.id).unwrap_or_else(|| SceneEntry {
            // SAFETY: la cadena vive durante la llamada; la escena es nuestra.
            ptr: unsafe { (obs.obs_scene_create)(runtime::cstr(scene.id.as_str()).as_ptr()) },
            items: HashMap::new(),
        });
        entry.items.retain(|id, item| {
            let keep = scene.sources.iter().any(|s| &s.id == id);
            if !keep {
                // SAFETY: el elemento pertenece a esta escena.
                unsafe { (obs.obs_sceneitem_remove)(item.ptr) };
            }
            keep
        });
        let mut order = Vec::with_capacity(scene.sources.len());
        for source in &scene.sources {
            let key = Self::key(source);
            if entry.items.get(&source.id).is_some_and(|i| i.key != key) {
                let old = entry.items.get(&source.id).map(|i| i.key.clone()).unwrap_or_default();
                if self.update_in_place(source, &old, &key, wanted) {
                    entry.items.get_mut(&source.id).expect("comprobado arriba").key.clone_from(&key);
                } else if let Some(item) = entry.items.remove(&source.id) {
                    // SAFETY: el elemento pertenece a esta escena.
                    unsafe { (obs.obs_sceneitem_remove)(item.ptr) };
                }
            }
            if !entry.items.contains_key(&source.id) {
                match self.obtain(source, &key) {
                    // SAFETY: escena y fuente válidas; la escena toma su referencia.
                    Ok(ptr) => match unsafe { (obs.obs_scene_add)(entry.ptr, ptr) } {
                        item if item.is_null() => {
                            problems.insert(source.id.clone(), "El motor no pudo añadir la fuente.".into());
                        }
                        ptr => {
                            entry.items.insert(source.id.clone(), SceneItem { ptr, key, applied: None });
                        }
                    },
                    Err(reason) => {
                        problems.insert(source.id.clone(), reason);
                    }
                }
            }
            if let Some(item) = entry.items.get_mut(&source.id) {
                apply(obs, item, source);
                order.push(item.ptr);
            }
        }
        if !order.is_empty() {
            // SAFETY: son exactamente los elementos de esta escena.
            unsafe { (obs.obs_scene_reorder_items)(entry.ptr, order.as_ptr(), order.len()) };
        }
        self.scenes.insert(scene.id.clone(), entry);
    }

    /// Cambiar un texto no debe recrear la fuente (parpadearía). Solo vale si
    /// nadie más usa la antigua y el tipo es el mismo.
    fn update_in_place(&mut self, source: &ModelSource, old: &str, new: &str, wanted: &HashSet<String>) -> bool {
        if wanted.contains(old) || self.sources.contains_key(new) {
            return false;
        }
        let Some((type_id, settings)) = self.settings(source) else { return false };
        source.kind.page().into_iter().for_each(web::hide_in_logs);
        if self.sources.get(old).is_none_or(|s| s.type_id != type_id) {
            return false;
        }
        let shared = self.sources.remove(old).expect("comprobado arriba");
        shared.source.update(&settings);
        self.sources.insert(new.to_owned(), shared);
        true
    }

    fn obtain(&mut self, source: &ModelSource, key: &str) -> Result<*mut sys::obs_source_t, String> {
        if let Some(shared) = self.sources.get(key) {
            return Ok(shared.source.ptr());
        }
        let unsupported = || match source.kind.device_kind() {
            Some(kind) => format!("La captura de {} no está disponible en este sistema.", device_label(kind)),
            None => "Este tipo de fuente no está disponible en este sistema.".to_owned(),
        };
        let (type_id, settings) = self.settings(source).ok_or_else(unsupported)?;
        if let Some(url) = source.kind.page() {
            if !self.capabilities.supports("web_overlays") {
                return Err(unsupported());
            }
            web::hide_in_logs(url);
            self.browser.get_or_insert_with(web::start).clone()?;
        }
        let created = Source::new(self.obs, type_id, &source.name, &settings).ok_or_else(unsupported)?;
        let ptr = created.ptr();
        self.sources.insert(key.to_owned(), SharedSource { source: created, type_id });
        Ok(ptr)
    }

    fn sync_audio(&mut self, inputs: &[AudioInput]) {
        let obs = self.obs;
        self.audio.retain(|id, a| {
            let keep = inputs.iter().any(|i| &i.id == id && i.kind == a.kind && i.device == a.device);
            if !keep {
                release_audio(obs, a);
            }
            keep
        });
        for input in inputs {
            if !self.audio.contains_key(&input.id) {
                let used: HashSet<u32> = self.audio.values().map(|a| a.channel).collect();
                let channel = (FIRST_AUDIO_CHANNEL..).find(|c| !used.contains(c)).expect("rango infinito");
                let Some((type_id, settings)) = self.platform.audio(input.kind, input.device.as_deref()) else {
                    continue;
                };
                let Some(source) = Source::new(obs, type_id, &input.name, &settings) else { continue };
                let peak = Box::into_raw(Box::new(AtomicU32::new(SILENCE_DB.to_bits())));
                // SAFETY: el medidor y su dato se liberan juntos en `release_audio`.
                let meter = unsafe {
                    let meter = (obs.obs_volmeter_create)(sys::OBS_FADER_LOG);
                    (obs.obs_volmeter_add_callback)(meter, on_volume, peak.cast());
                    (obs.obs_volmeter_attach_source)(meter, source.ptr());
                    (obs.obs_set_output_source)(channel, source.ptr());
                    meter
                };
                self.audio.insert(
                    input.id.clone(),
                    AudioChannel { channel, kind: input.kind, device: input.device.clone(), source, meter, peak },
                );
            }
            let ptr = self.audio[&input.id].source.ptr();
            // SAFETY: fuente válida.
            unsafe {
                (obs.obs_source_set_volume)(ptr, (obs.obs_db_to_mul)(input.volume_db));
                (obs.obs_source_set_muted)(ptr, input.muted);
            }
        }
    }

    /// Prueba los codificadores en orden: que uno esté registrado no garantiza
    /// que arranque (sesiones agotadas, resolución no admitida…).
    fn start_output(
        &self,
        id: &OutputId,
        source: *mut sys::video_t,
        settings: &EncodingSettings,
        create: impl Fn() -> Option<(Output, Option<Service>)>,
    ) -> Result<Running, EngineError> {
        let streaming = *id != OutputId::Recording;
        let what = if streaming { "la emisión" } else { "la grabación" };
        let fail = |reason: String| EngineError::Start { what, reason };
        let mut last = "no hay ningún codificador de vídeo disponible.".to_owned();
        let all = &self.capabilities.video_encoders;
        let candidates = all.iter().filter(|e| settings.encoder.as_ref().is_none_or(|id| *id == e.id));
        for encoder in candidates {
            let config = catalog::encoder_settings(&encoder.id, settings, streaming);
            let Some(video) = Encoder::video(self.obs, &encoder.id, &config, source) else {
                last = format!("{} no se pudo crear.", encoder.name);
                continue;
            };
            let audio = Encoder::aac(self.obs, settings.audio_bitrate_kbps)
                .ok_or_else(|| fail("falta el codificador de audio AAC.".into()))?;
            let (output, service) = create().ok_or_else(|| fail("falta el módulo de salida.".into()))?;
            let encoders = Rc::new(Encoders { video, audio, info: encoder.clone() });
            match Running::start(self.obs, output, encoders, service) {
                Ok(running) => return Ok(running),
                Err(reason) => {
                    log::warn!("{} no arrancó: {reason}", encoder.name);
                    last = format!("{}: {reason}", encoder.name);
                }
            }
        }
        Err(fail(last))
    }
}

/// La cadena del módulo debe vivir mientras se use el resultado.
fn video_info(module: &std::ffi::CStr, canvas: Canvas, fps: u32) -> sys::obs_video_info {
    sys::obs_video_info {
        graphics_module: module.as_ptr(),
        fps_num: fps,
        fps_den: 1,
        base_width: canvas.width,
        base_height: canvas.height,
        output_width: canvas.width,
        output_height: canvas.height,
        output_format: sys::VIDEO_FORMAT_NV12,
        adapter: 0,
        gpu_conversion: true,
        colorspace: sys::VIDEO_CS_709,
        range: sys::VIDEO_RANGE_PARTIAL,
        scale_type: sys::OBS_SCALE_BICUBIC,
    }
}

fn apply(obs: &Obs, item: &mut SceneItem, source: &ModelSource) {
    let wanted = (source.transform, source.visible);
    if item.applied == Some(wanted) {
        return;
    }
    let t = &source.transform;
    let fit = catalog::effective_fit(source);
    let is_text = matches!(source.kind, SourceKind::Text { .. });
    let bounds = match fit {
        // El texto se dibuja a su tamaño y solo se reduce si no cabe.
        Fit::Contain if is_text => sys::OBS_BOUNDS_MAX_ONLY,
        Fit::Contain => sys::OBS_BOUNDS_SCALE_INNER,
        Fit::Cover => sys::OBS_BOUNDS_SCALE_OUTER,
        Fit::Stretch => sys::OBS_BOUNDS_STRETCH,
    };
    let side = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    let crop = sys::obs_sceneitem_crop {
        left: side(t.crop.left),
        top: side(t.crop.top),
        right: side(t.crop.right),
        bottom: side(t.crop.bottom),
    };
    // SAFETY: elemento válido; las estructuras viven durante cada llamada.
    unsafe {
        let ptr = item.ptr;
        (obs.obs_sceneitem_defer_update_begin)(ptr);
        (obs.obs_sceneitem_set_alignment)(ptr, sys::OBS_ALIGN_LEFT | sys::OBS_ALIGN_TOP);
        (obs.obs_sceneitem_set_pos)(ptr, &sys::vec2 { x: t.x, y: t.y });
        (obs.obs_sceneitem_set_bounds_type)(ptr, bounds);
        (obs.obs_sceneitem_set_bounds)(ptr, &sys::vec2 { x: t.width, y: t.height });
        let align = if is_text { sys::OBS_ALIGN_LEFT } else { sys::OBS_ALIGN_CENTER };
        (obs.obs_sceneitem_set_bounds_alignment)(ptr, align);
        (obs.obs_sceneitem_set_bounds_crop)(ptr, fit == Fit::Cover);
        (obs.obs_sceneitem_set_crop)(ptr, &crop);
        (obs.obs_sceneitem_set_scale_filter)(ptr, sys::OBS_SCALE_BICUBIC);
        (obs.obs_sceneitem_defer_update_end)(ptr);
        (obs.obs_sceneitem_set_visible)(ptr, source.visible);
    }
    item.applied = Some(wanted);
}

fn release_scene(obs: &Obs, entry: &mut SceneEntry) {
    // SAFETY: la escena es nuestra; quitarla libera también sus elementos.
    unsafe {
        for (_, item) in entry.items.drain() {
            (obs.obs_sceneitem_remove)(item.ptr);
        }
        (obs.obs_source_remove)((obs.obs_scene_get_source)(entry.ptr));
        (obs.obs_scene_release)(entry.ptr);
    }
}

fn release_audio(obs: &Obs, audio: &mut AudioChannel) {
    // SAFETY: primero se desconecta el medidor y después se libera su dato.
    unsafe {
        (obs.obs_set_output_source)(audio.channel, std::ptr::null_mut());
        (obs.obs_volmeter_detach_source)(audio.meter);
        (obs.obs_volmeter_remove_callback)(audio.meter, on_volume, audio.peak.cast());
        (obs.obs_volmeter_destroy)(audio.meter);
        drop(Box::from_raw(audio.peak));
    }
}

unsafe extern "C" fn on_volume(
    param: *mut c_void,
    _magnitude: *const [f32; sys::MAX_AUDIO_CHANNELS],
    peak: *const [f32; sys::MAX_AUDIO_CHANNELS],
    _input_peak: *const [f32; sys::MAX_AUDIO_CHANNELS],
) {
    // SAFETY: `param` es el átomo registrado con el medidor.
    let (cell, peaks) = unsafe { (&*param.cast::<AtomicU32>(), &*peak) };
    let loudest = peaks.iter().copied().filter(|v| v.is_finite()).fold(SILENCE_DB, f32::max);
    cell.store(loudest.to_bits(), Ordering::Relaxed);
}

impl Engine for ObsEngine {
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn devices(&mut self, kind: DeviceKind) -> Vec<Device> {
        let Some(info) = self.platform.device_source(kind) else { return Vec::new() };
        if info.property.is_empty() {
            let available = self.capabilities.supports("display_capture");
            let portal =
                Device { id: PORTAL.into(), name: "Elegir pantalla o ventana en el diálogo del sistema".into() };
            return if available { vec![portal] } else { Vec::new() };
        }
        // Una instancia vacía: algunos plugins no saben listar sin ella.
        let Some(probe) = Source::new(self.obs, info.type_id, "consulta", &json!({})) else { return Vec::new() };
        probe
            .list_options(info.property)
            .into_iter()
            .filter(|(id, name)| !id.is_empty() && id != "default" && !name.trim().is_empty())
            .map(|(id, name)| {
                let name = if kind == DeviceKind::Window { catalog::window_name(&name) } else { name };
                Device { id, name: name.chars().filter(|c| !c.is_control()).take(160).collect() }
            })
            .collect()
    }

    fn sync(&mut self, project: &Project) -> Result<HashMap<SourceId, String>, EngineError> {
        let active = project.active();
        // El vertical, el último: si falla por estar emitiendo, nada ha cambiado.
        let vertical = project.on(Program::Vertical);
        let wanted = vertical.map(|s| (s.canvas, project.fps));
        self.reset_video(active.canvas, project.fps)?;
        self.reset_vertical(wanted)?;
        let problems = self.sync_scenes(project);
        self.sync_audio(&project.audio);
        let scene = self.scenes[&active.id].ptr;
        // SAFETY: escena válida; el canal toma su propia referencia.
        unsafe { (self.obs.obs_set_output_source)(0, (self.obs.obs_scene_get_source)(scene)) };
        if let (Some(canvas), Some(scene)) = (&self.vertical, vertical) {
            let scene = self.scenes[&scene.id].ptr;
            // SAFETY: igual que arriba, en el otro lienzo.
            unsafe { (self.obs.obs_canvas_set_channel)(canvas.ptr, 0, (self.obs.obs_scene_get_source)(scene)) };
        }
        Ok(problems)
    }

    fn source_sizes(&self) -> HashMap<SourceId, (u32, u32)> {
        self.scenes
            .values()
            .flat_map(|s| &s.items)
            .filter_map(|(id, item)| Some((id.clone(), self.sources.get(&item.key)?.source.size())))
            .collect()
    }

    fn reload_page(&mut self, source: &SourceId) -> Result<(), EngineError> {
        let key = self.scenes.values().find_map(|s| s.items.get(source)).map(|i| &i.key);
        let shared = key.and_then(|k| self.sources.get(k)).filter(|s| s.type_id == web::SOURCE);
        let pressed = shared.is_some_and(|s| s.source.press(web::RELOAD));
        if pressed { Ok(()) } else { Err(EngineError::NoPage) }
    }

    fn levels(&self) -> HashMap<InputId, f32> {
        self.audio
            .iter()
            // SAFETY: el átomo vive tanto como la entrada.
            .map(|(id, a)| (id.clone(), f32::from_bits(unsafe { (*a.peak).load(Ordering::Relaxed) })))
            .collect()
    }

    fn preview(&self, program: Program) -> PreviewFeed {
        self.feeds[program as usize].clone()
    }

    fn render_scene(&mut self, scene: &SceneId, canvas: Canvas, max_side: u32) -> Result<Frame, EngineError> {
        let entry =
            self.scenes.get(scene).ok_or_else(|| EngineError::Preview("la escena no existe en el motor.".into()))?;
        // SAFETY: la escena vive durante toda la función.
        let source = unsafe { (self.obs.obs_scene_get_source)(entry.ptr) };
        // Mostrarla despierta sus capturas; hay que darles tiempo a la primera imagen.
        // SAFETY: fuente válida; cada `inc` tiene su `dec`.
        unsafe { (self.obs.obs_source_inc_showing)(source) };
        let deadline = Instant::now() + Duration::from_millis(800);
        let pending =
            || entry.items.values().filter_map(|i| self.sources.get(&i.key)).any(|s| s.source.size() == (0, 0));
        std::thread::sleep(Duration::from_millis(120));
        while pending() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(40));
        }
        let frame = preview::render_once(self.obs, source, canvas, max_side);
        // SAFETY: empareja el `inc` de arriba.
        unsafe { (self.obs.obs_source_dec_showing)(source) };
        frame.ok_or_else(|| EngineError::Preview("la tarjeta gráfica no pudo componerla.".into()))
    }

    fn start_recording(&mut self, path: &Path, settings: &EncodingSettings) -> Result<VideoEncoder, EngineError> {
        if self.recording.is_some() {
            return Err(EngineError::AlreadyRunning);
        }
        self.count_from_here();
        let config = json!({ "path": path.to_string_lossy().replace('\\', "/") });
        let video = self.video(Program::Main).ok_or(EngineError::NotRunning)?;
        let running = self.start_output(&OutputId::Recording, video, settings, || {
            Some((Output::new(self.obs, "mp4_output", &config)?, None))
        })?;
        Ok(self.recording.insert(running).encoders.info.clone())
    }

    fn stop_recording(&mut self) -> Result<(), EngineError> {
        self.recording.as_mut().ok_or(EngineError::NotRunning)?.stop();
        Ok(())
    }

    fn start_streaming(
        &mut self,
        target: &StreamTarget,
        settings: &EncodingSettings,
    ) -> Result<VideoEncoder, EngineError> {
        if self.streams.iter().any(|s| s.destination == target.id) {
            return Err(EngineError::AlreadyRunning);
        }
        let video = self.video(target.program).ok_or(EngineError::VerticalOff)?;
        redact_in_logs(&target.key);
        self.count_from_here();
        let create = || {
            let output = Output::new(self.obs, "rtmp_output", &json!({}))?;
            Some((output, Some(service::new(self.obs, &target.server, &target.key)?)))
        };
        let running = match self.streams.iter().find(|s| s.program == target.program) {
            Some(first) => {
                let fail = |reason| EngineError::Start { what: "la emisión", reason };
                let (output, service) = create().ok_or_else(|| fail("falta el módulo de salida.".into()))?;
                Running::start(self.obs, output, first.running.encoders.clone(), service).map_err(fail)?
            }
            None => self.start_output(&OutputId::Stream(target.id.clone()), video, settings, create)?,
        };
        let encoder = running.encoders.info.clone();
        self.streams.push(Stream { destination: target.id.clone(), program: target.program, running });
        Ok(encoder)
    }

    fn stop_streaming(&mut self, id: &str) -> Result<(), EngineError> {
        let stream = self.streams.iter_mut().find(|s| s.destination == id).ok_or(EngineError::NotRunning)?;
        stream.running.stop();
        Ok(())
    }

    fn poll(&mut self) -> Vec<EngineEvent> {
        #[cfg(windows)]
        runtime::pump_messages();
        let mut events = Vec::new();
        // Anota lo que ha pasado en una salida y dice si sigue en marcha.
        let mut drain = |running: &Running, id: OutputId| {
            let mut alive = true;
            while let Ok(signal) = running.signals.try_recv() {
                let output = id.clone();
                events.push(match signal {
                    Signal::Started => EngineEvent::Started(output),
                    Signal::Reconnecting => EngineEvent::Reconnecting(output),
                    Signal::Reconnected => EngineEvent::Reconnected(output),
                    Signal::Stopped(code) => {
                        alive = false;
                        let detail = running.output.last_error();
                        let error = output::describe(&output, code)
                            .map(|text| if detail.is_empty() { text.to_owned() } else { format!("{text} ({detail})") });
                        EngineEvent::Stopped { output, error }
                    }
                });
            }
            alive
        };
        self.recording.take_if(|r| !drain(r, OutputId::Recording));
        self.streams.retain(|s| drain(&s.running, OutputId::Stream(s.destination.clone())));
        events
    }

    fn stats(&self) -> Stats {
        let obs = self.obs;
        // SAFETY: funciones de consulta con punteros válidos.
        unsafe {
            let mut stats = Stats {
                fps: (obs.obs_get_active_fps)(),
                frames: (obs.obs_get_total_frames)().saturating_sub(self.counted_from.0),
                lagged_frames: (obs.obs_get_lagged_frames)().saturating_sub(self.counted_from.1),
                ..Stats::default()
            };
            for video in [Program::Main, Program::Vertical].into_iter().filter_map(|p| self.video(p)) {
                stats.output_frames += (obs.video_output_get_total_frames)(video);
                stats.skipped_frames += (obs.video_output_get_skipped_frames)(video);
            }
            if let Some(r) = &self.recording {
                stats.recording_bytes = (obs.obs_output_get_total_bytes)(r.output.ptr());
            }
            for s in &self.streams {
                let ptr = s.running.output.ptr();
                stats.streams.push(StreamStats {
                    destination: s.destination.clone(),
                    bytes: (obs.obs_output_get_total_bytes)(ptr),
                    total_frames: (obs.obs_output_get_total_frames)(ptr).max(0) as u32,
                    dropped_frames: (obs.obs_output_get_frames_dropped)(ptr).max(0) as u32,
                    congestion: (obs.obs_output_get_congestion)(ptr),
                });
            }
            stats
        }
    }
}

impl Drop for ObsEngine {
    fn drop(&mut self) {
        // Cierra bien los archivos antes de soltar nada.
        for running in self.recording.iter_mut().chain(self.streams.iter_mut().map(|s| &mut s.running)) {
            if !running.stopping {
                running.stop();
            }
        }
        let deadline = Instant::now() + Duration::from_secs(8);
        while (self.recording.is_some() || !self.streams.is_empty()) && Instant::now() < deadline {
            self.poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        self.recording = None;
        self.streams.clear();
        self.portal_tokens.collect(&self.sources);
        self.preview = None;
        self.feeds.iter().for_each(PreviewFeed::close_screen);
        self.vertical.take().into_iter().for_each(|v| self.release_vertical(v));
        #[cfg(windows)]
        drop(self.pacer.take());
        let obs = self.obs;
        // SAFETY: orden inverso al de creación; tras `obs_shutdown` no se usa nada.
        unsafe {
            (obs.obs_set_output_source)(0, std::ptr::null_mut());
            for (_, mut audio) in self.audio.drain() {
                release_audio(obs, &mut audio);
            }
            for (_, mut scene) in self.scenes.drain() {
                release_scene(obs, &mut scene);
            }
            self.sources.clear();
            while (obs.obs_wait_for_destroy_queue)() {}
            (obs.obs_shutdown)();
        }
    }
}

/// Permisos que el portal de Wayland concede para no volver a preguntar. Los
/// escribe el plugin en los ajustes de la fuente y aquí se guardan aparte: son
/// de este equipo y de esta sesión, no del proyecto.
struct PortalTokens {
    path: PathBuf,
    tokens: HashMap<String, String>,
}

impl PortalTokens {
    fn load(config_dir: &Path) -> Self {
        let path = config_dir.join("portal-tokens.json");
        let tokens = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { path, tokens }
    }

    fn get(&self, id: &SourceId) -> Option<&str> {
        self.tokens.get(id.as_str()).map(String::as_str)
    }

    fn collect(&mut self, sources: &HashMap<String, SharedSource>) {
        let mut changed = false;
        for (key, shared) in sources {
            let Some(id) = key.strip_prefix("portal:") else { continue };
            let Some(token) = shared.source.settings()["RestoreToken"].as_str().map(str::to_owned) else { continue };
            if !token.is_empty() && self.tokens.get(id) != Some(&token) {
                self.tokens.insert(id.to_owned(), token);
                changed = true;
            }
        }
        if changed {
            let json = serde_json::to_vec(&self.tokens).expect("solo son cadenas");
            if let Err(e) = tramoya_model::write_atomic(&self.path, &json) {
                log::warn!("no se guardó el permiso del portal: {e}");
            }
        }
    }
}
