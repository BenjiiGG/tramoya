use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{InputId, Placement, SceneId, SourceId, limits};

/// Versión del archivo de proyecto. Súbela solo con una migración en `store`.
pub const PROJECT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub name: String,
    pub fps: u32,
    pub scenes: Vec<Scene>,
    /// La del lienzo principal.
    pub active_scene: SceneId,
    /// La del lienzo vertical, si se compone a la vez que el principal. Entonces
    /// el principal no puede tener también una escena vertical.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical_scene: Option<SceneId>,
    pub audio: Vec<AudioInput>,
}

impl Project {
    /// Proyecto nuevo con una escena vacía y las dos entradas de audio habituales.
    pub fn new(name: impl Into<String>) -> Self {
        let scene = Scene::new("Escena 1", Canvas::HORIZONTAL);
        Self {
            version: PROJECT_VERSION,
            name: name.into(),
            fps: 30,
            active_scene: scene.id.clone(),
            vertical_scene: None,
            scenes: vec![scene],
            audio: vec![
                AudioInput::new("Micrófono", AudioKind::Microphone, None),
                AudioInput::new("Audio del sistema", AudioKind::SystemAudio, None),
            ],
        }
    }

    pub fn scene(&self, id: &SceneId) -> Option<&Scene> {
        self.scenes.iter().find(|s| &s.id == id)
    }

    pub fn scene_mut(&mut self, id: &SceneId) -> Option<&mut Scene> {
        self.scenes.iter_mut().find(|s| &s.id == id)
    }

    pub fn active(&self) -> &Scene {
        self.scene(&self.active_scene).unwrap_or(&self.scenes[0])
    }

    /// Escena que se está componiendo en ese lienzo.
    pub fn on(&self, program: Program) -> Option<&Scene> {
        match program {
            Program::Main => Some(self.active()),
            Program::Vertical => self.scene(self.vertical_scene.as_ref()?),
        }
    }

    /// Lienzo en el que se ve una escena al elegirla.
    pub fn program_for(&self, scene: &Scene) -> Program {
        if self.vertical_scene.is_some() && scene.canvas.is_vertical() { Program::Vertical } else { Program::Main }
    }

    /// Lienzo que recibe de verdad quien pide `wanted`. Sin lienzo vertical
    /// aparte, el principal también sirve si su escena es vertical.
    pub fn provides(&self, wanted: Program) -> Option<Program> {
        match wanted {
            Program::Vertical if self.vertical_scene.is_some() => Some(Program::Vertical),
            Program::Vertical => self.active().canvas.is_vertical().then_some(Program::Main),
            Program::Main => Some(Program::Main),
        }
    }

    /// Pone una escena existente en su lienzo.
    pub fn show(&mut self, id: &SceneId) {
        match self.scene(id).map(|s| self.program_for(s)) {
            Some(Program::Main) => self.active_scene = id.clone(),
            Some(Program::Vertical) => self.vertical_scene = Some(id.clone()),
            None => {}
        }
    }

    /// Con dos lienzos, cada escena puesta tiene la orientación del suyo.
    pub(crate) fn canvases_match(&self) -> bool {
        let vertical = |s: &Scene| s.canvas.is_vertical();
        self.vertical_scene.is_none() || self.on(Program::Vertical).is_some_and(vertical) && !vertical(self.active())
    }

    /// Escena que contiene la fuente y su posición en ella.
    pub fn find_source(&self, id: &SourceId) -> Option<(&Scene, usize)> {
        self.scenes.iter().find_map(|s| s.sources.iter().position(|x| &x.id == id).map(|i| (s, i)))
    }

    pub fn source_mut(&mut self, id: &SourceId) -> Option<&mut Source> {
        self.scenes.iter_mut().flat_map(|s| s.sources.iter_mut()).find(|s| &s.id == id)
    }

    pub fn input_mut(&mut self, id: &InputId) -> Option<&mut AudioInput> {
        self.audio.iter_mut().find(|a| &a.id == id)
    }

    /// Nombre libre a partir de `base`: «Cámara», «Cámara 2»…
    pub fn free_scene_name(&self, base: &str) -> String {
        free_name(base, |n| self.scenes.iter().any(|s| s.name == n))
    }
}

pub(crate) fn free_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_owned();
    }
    (2..).map(|n| format!("{base} {n}")).find(|n| !taken(n)).expect("rango infinito")
}

/// Cada uno de los lienzos que se componen a la vez.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Program {
    /// El que se graba y, si no se elige otro, el que se emite.
    #[default]
    Main,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Canvas {
    /// Ancho en píxeles (par).
    pub width: u32,
    /// Alto en píxeles (par).
    pub height: u32,
}

impl Canvas {
    pub const HORIZONTAL: Self = Self { width: 1920, height: 1080 };
    pub const VERTICAL: Self = Self { width: 1080, height: 1920 };

    pub fn is_vertical(self) -> bool {
        self.height > self.width
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub id: SceneId,
    pub name: String,
    pub canvas: Canvas,
    /// De atrás hacia delante: la última fuente tapa a las demás.
    pub sources: Vec<Source>,
}

impl Scene {
    pub fn new(name: impl Into<String>, canvas: Canvas) -> Self {
        Self { id: SceneId::new(), name: name.into(), canvas, sources: Vec::new() }
    }

    pub fn free_source_name(&self, base: &str) -> String {
        free_name(base, |n| self.sources.iter().any(|s| s.name == n))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub id: SourceId,
    pub name: String,
    pub visible: bool,
    pub kind: SourceKind,
    pub transform: Transform,
}

impl Source {
    pub fn new(name: impl Into<String>, kind: SourceKind, transform: Transform) -> Self {
        Self { id: SourceId::new(), name: name.into(), visible: true, kind, transform }
    }
}

/// Qué muestra una fuente. Los identificadores de dispositivo son los del
/// sistema operativo y llegan siempre de una enumeración real.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SourceKind {
    Display {
        device: String,
    },
    Window {
        device: String,
    },
    Camera {
        device: String,
    },
    Image {
        path: String,
    },
    Text {
        text: String,
        size: u32,
        color: Color,
    },
    Color {
        color: Color,
    },
    /// Una página web. Se dibuja en una ventana de `page_size` y después se ajusta a
    /// su hueco como cualquier otra imagen.
    Web {
        url: String,
        page_size: PageSize,
    },
}

/// Ventana de una página web, en píxeles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PageSize {
    #[schemars(range(min = 16, max = 4096))]
    pub width: u32,
    #[schemars(range(min = 16, max = 4096))]
    pub height: u32,
}

impl PageSize {
    /// La que hace que la página se vea a su tamaño, sin ampliar ni reducir.
    pub fn filling(transform: &Transform) -> Self {
        // Una medida no finita ya la rechaza la validación; aquí pasa a ser 0.
        let side = |v: f32| (v.round() as u32).clamp(*limits::PAGE_SIDE.start(), *limits::PAGE_SIDE.end());
        Self { width: side(transform.width), height: side(transform.height) }
    }
}

impl SourceKind {
    pub fn device_kind(&self) -> Option<DeviceKind> {
        match self {
            Self::Display { .. } => Some(DeviceKind::Display),
            Self::Window { .. } => Some(DeviceKind::Window),
            Self::Camera { .. } => Some(DeviceKind::Camera),
            _ => None,
        }
    }

    pub fn device(&self) -> Option<&str> {
        match self {
            Self::Display { device } | Self::Window { device } | Self::Camera { device } => Some(device),
            _ => None,
        }
    }

    /// Dirección completa. Puede llevar una clave: no debe salir del equipo.
    pub fn page(&self) -> Option<&str> {
        match self {
            Self::Web { url, .. } => Some(url),
            _ => None,
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Display { .. } => "display",
            Self::Window { .. } => "window",
            Self::Camera { .. } => "camera",
            Self::Image { .. } => "image",
            Self::Text { .. } => "text",
            Self::Color { .. } => "color",
            Self::Web { .. } => "web",
        }
    }

    pub fn default_name(&self) -> &'static str {
        match self {
            Self::Display { .. } => "Pantalla",
            Self::Window { .. } => "Ventana",
            Self::Camera { .. } => "Cámara",
            Self::Image { .. } => "Imagen",
            Self::Text { .. } => "Texto",
            Self::Color { .. } => "Color",
            Self::Web { .. } => "Página web",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Display,
    Window,
    Camera,
    Microphone,
    SystemAudio,
}

/// Color `#RRGGBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8);

impl Color {
    pub const WHITE: Self = Self(255, 255, 255);

    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.strip_prefix('#')?;
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        Some(Self(part(0)?, part(2)?, part(4)?))
    }
}

impl std::fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }
}

impl Serialize for Color {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom(format!("color no válido «{text}»: usa #RRGGBB")))
    }
}

impl JsonSchema for Color {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Color".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": "^#[0-9A-Fa-f]{6}$",
            "description": "Color #RRGGBB"
        })
    }
}

/// Rectángulo de destino en píxeles del lienzo. La fuente se ajusta dentro según
/// `fit`, así que el resultado no depende de la resolución del dispositivo.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub crop: Crop,
    #[serde(default)]
    pub fit: Fit,
}

impl Transform {
    pub fn placed(placement: Placement, canvas: Canvas) -> Self {
        let (x, y, width, height) = placement.rect(canvas);
        Self { x, y, width, height, crop: Crop::default(), fit: Fit::Contain }
    }
}

/// Píxeles que se quitan de cada lado de la imagen original, antes de escalar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Crop {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Entera dentro del rectángulo, con bandas si hace falta.
    #[default]
    Contain,
    /// Llena el rectángulo y recorta lo que sobra.
    Cover,
    /// Deforma la imagen hasta llenar el rectángulo.
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AudioKind {
    Microphone,
    SystemAudio,
}

impl AudioKind {
    pub fn device_kind(self) -> DeviceKind {
        match self {
            Self::Microphone => DeviceKind::Microphone,
            Self::SystemAudio => DeviceKind::SystemAudio,
        }
    }
}

/// Entrada del mezclador. Es del proyecto, no de la escena: el micrófono no debe
/// cortarse al cambiar de escena.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioInput {
    pub id: InputId,
    pub name: String,
    pub kind: AudioKind,
    /// `None` es el dispositivo predeterminado del sistema.
    pub device: Option<String>,
    pub volume_db: f32,
    pub muted: bool,
}

impl AudioInput {
    pub fn new(name: impl Into<String>, kind: AudioKind, device: Option<String>) -> Self {
        Self { id: InputId::new(), name: name.into(), kind, device, volume_db: 0.0, muted: false }
    }
}
