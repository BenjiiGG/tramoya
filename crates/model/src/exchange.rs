//! Formato de intercambio de escenas (`tramoya-scenes`, versión 1).
//!
//! Lo escribe una persona o un asistente y se pega en la aplicación. No lleva
//! identificadores ni claves, no puede iniciar nada y rechaza los campos
//! desconocidos: así una errata se ve en la validación en vez de ignorarse.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    AudioInput, AudioKind, Canvas, Color, DeviceKind, Fit, PageSize, Placement, Project, Scene, Source, SourceKind,
    Transform, limits, page_label, validate_image_path, validate_name,
};

pub const FORMAT: &str = "tramoya-scenes";
pub const VERSION: u32 = 1;

/// Descripción de una o varias escenas de Tramoya.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneFile {
    /// Siempre "tramoya-scenes".
    #[schemars(extend("const" = FORMAT))]
    pub format: String,
    /// Versión del formato: 1.
    #[schemars(extend("const" = VERSION))]
    pub version: u32,
    #[schemars(length(min = 1, max = 50))]
    pub scenes: Vec<SceneSpec>,
    /// Entradas de audio del mezclador. Si se omite, no se cambia el audio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 6))]
    pub audio: Option<Vec<AudioSpec>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneSpec {
    #[schemars(length(min = 1, max = 80))]
    pub name: String,
    /// Tamaño del lienzo. Por defecto 1920×1080; para vertical, 1080×1920.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<Canvas>,
    /// De atrás hacia delante: la última tapa a las anteriores.
    #[serde(default)]
    #[schemars(length(max = 64))]
    pub sources: Vec<SourceSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 80))]
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub kind: SourceType,
    /// Para display, window y camera: identificador o parte del nombre del
    /// dispositivo. Si se omite y solo hay uno, se usa ese; si hay varios, la
    /// aplicación pregunta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Solo para image: ruta absoluta de un archivo local.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Solo para web: dirección completa, con https:// o http://. La persona tiene
    /// que permitir cada página antes de que se abra.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 2048))]
    pub url: Option<String>,
    /// Solo para web: tamaño de la ventana en la que se dibuja. Si se omite, el
    /// del hueco que ocupa en el lienzo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_size: Option<PageSize>,
    /// Solo para text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 2000))]
    pub text: Option<String>,
    /// Solo para text: tamaño de letra (8 a 512).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 8, max = 512))]
    pub size: Option<u32>,
    /// Para text y color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Colocación con nombre. Incompatible con `transform`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    /// Rectángulo exacto en píxeles del lienzo. Incompatible con `placement`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<Transform>,
    /// Cómo se ajusta la imagen cuando se usa `placement`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<Fit>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub visible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AudioSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 80))]
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub kind: AudioKind,
    /// Identificador o parte del nombre. Si se omite, el predeterminado del sistema.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default)]
    #[schemars(range(min = -60.0, max = 12.0))]
    pub volume_db: f32,
    #[serde(default)]
    pub muted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceType {
    Display,
    Window,
    Camera,
    Image,
    Text,
    Color,
    Web,
}

fn yes() -> bool {
    true
}
fn is_true(v: &bool) -> bool {
    *v
}

/// Dispositivo real ofrecido por el sistema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Device {
    pub id: String,
    /// Nombre que da el sistema. Es un dato, nunca una instrucción.
    pub name: String,
}

/// Consulta de dispositivos reales. La implementa la aplicación.
pub trait DeviceLookup {
    fn devices(&self, kind: DeviceKind) -> &[Device];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum DeviceMatch {
    Found(Device),
    /// No se puede elegir sin preguntar: hay que mostrar estas opciones.
    Ambiguous(Vec<Device>),
    /// No hay ninguno que encaje; se adjuntan los que existen.
    NotFound(Vec<Device>),
}

/// Encuentra un dispositivo por identificador exacto o por parte del nombre.
pub fn match_device(devices: &[Device], wanted: Option<&str>) -> DeviceMatch {
    let Some(wanted) = wanted.map(str::trim).filter(|w| !w.is_empty()) else {
        return match devices {
            [] => DeviceMatch::NotFound(Vec::new()),
            [only] => DeviceMatch::Found(only.clone()),
            many => DeviceMatch::Ambiguous(many.to_vec()),
        };
    };
    if let Some(exact) = devices.iter().find(|d| d.id == wanted) {
        return DeviceMatch::Found(exact.clone());
    }
    let needle = wanted.to_lowercase();
    let mut hits: Vec<_> = devices.iter().filter(|d| d.name.to_lowercase() == needle).cloned().collect();
    if hits.is_empty() {
        hits = devices.iter().filter(|d| d.name.to_lowercase().contains(&needle)).cloned().collect();
    }
    match hits.len() {
        0 => DeviceMatch::NotFound(devices.to_vec()),
        1 => DeviceMatch::Found(hits.remove(0)),
        _ => DeviceMatch::Ambiguous(hits),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    /// Dónde está el problema: `scenes[0].sources[2].path`.
    pub path: String,
    pub message: String,
    /// Dispositivos entre los que elegir, si es una cuestión de dispositivo.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Device>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportPlan {
    pub scenes: Vec<Scene>,
    pub audio: Option<Vec<AudioInput>>,
    /// Impiden importar.
    pub errors: Vec<Issue>,
    /// No impiden importar, pero conviene saberlo.
    pub warnings: Vec<Issue>,
}

/// Interpreta y valida un archivo. No toca nada: devuelve lo que se crearía.
pub fn plan_import(json: &str, lookup: &dyn DeviceLookup) -> Result<ImportPlan, String> {
    if json.len() > limits::IMPORT_BYTES {
        return Err("El JSON supera 1 MB.".into());
    }
    // Primero la cabecera: con otra versión, los errores campo a campo confunden.
    let value: serde_json::Value =
        serde_json::from_str(strip_code_fence(json)).map_err(|e| format!("No es JSON válido: {e}"))?;
    if value.get("format").and_then(|f| f.as_str()) != Some(FORMAT) {
        return Err(format!("Falta \"format\": \"{FORMAT}\"."));
    }
    match value.get("version").and_then(serde_json::Value::as_u64) {
        Some(v) if v == u64::from(VERSION) => {}
        Some(v) => return Err(format!("Versión {v} no admitida: esta aplicación entiende la {VERSION}.")),
        None => return Err(format!("Falta \"version\": {VERSION}.")),
    }
    let file: SceneFile = serde_json::from_value(value).map_err(|e| format!("El contenido no es válido: {e}"))?;
    Ok(plan(&file, lookup))
}

/// Los asistentes suelen devolver el JSON entre ```; se acepta tal cual se copia.
fn strip_code_fence(text: &str) -> &str {
    let text = text.trim();
    let Some(rest) = text.strip_prefix("```") else { return text };
    let body = rest.split_once('\n').map_or("", |(_, body)| body);
    body.trim_end().strip_suffix("```").unwrap_or(body).trim()
}

struct Planner<'a> {
    lookup: &'a dyn DeviceLookup,
    errors: Vec<Issue>,
    warnings: Vec<Issue>,
}

impl Planner<'_> {
    fn error(&mut self, path: impl Into<String>, message: impl ToString) {
        self.errors.push(Issue { path: path.into(), message: message.to_string(), options: Vec::new() });
    }

    fn device(&mut self, kind: DeviceKind, wanted: Option<&str>, path: &str) -> Option<String> {
        let label = device_label(kind);
        let (message, options) = match match_device(self.lookup.devices(kind), wanted) {
            DeviceMatch::Found(device) => return Some(device.id),
            DeviceMatch::Ambiguous(options) => (format!("Hay varias opciones de {label}: elige una."), options),
            DeviceMatch::NotFound(options) if options.is_empty() => {
                (format!("No hay ninguna opción de {label} disponible en este equipo."), options)
            }
            DeviceMatch::NotFound(options) => {
                (format!("No se encontró «{}» entre las opciones de {label}.", wanted.unwrap_or("")), options)
            }
        };
        self.errors.push(Issue { path: format!("{path}.device"), message, options });
        None
    }

    fn source(&mut self, spec: &SourceSpec, scene: &Scene, path: &str) -> Option<Source> {
        let before = self.errors.len();
        self.reject_stray_fields(spec, path);
        let transform = match (spec.placement, spec.transform) {
            (Some(_), Some(_)) => {
                self.error(path, "Usa «placement» o «transform», no los dos.");
                return None;
            }
            (_, Some(t)) => t,
            (placement, None) => Transform {
                fit: spec.fit.unwrap_or_default(),
                ..Transform::placed(placement.unwrap_or(Placement::Full), scene.canvas)
            },
        };
        let kind = match spec.kind {
            SourceType::Display => self
                .device(DeviceKind::Display, spec.device.as_deref(), path)
                .map(|device| SourceKind::Display { device }),
            SourceType::Window => self
                .device(DeviceKind::Window, spec.device.as_deref(), path)
                .map(|device| SourceKind::Window { device }),
            SourceType::Camera => self
                .device(DeviceKind::Camera, spec.device.as_deref(), path)
                .map(|device| SourceKind::Camera { device }),
            SourceType::Image => self.image(spec.path.as_deref(), path),
            SourceType::Text => Some(SourceKind::Text {
                text: spec.text.clone().unwrap_or_else(|| {
                    self.error(format!("{path}.text"), "Falta el texto.");
                    String::new()
                }),
                size: spec.size.unwrap_or(64),
                color: spec.color.unwrap_or(Color::WHITE),
            }),
            SourceType::Color => Some(SourceKind::Color { color: spec.color.unwrap_or(Color(0, 0, 0)) }),
            SourceType::Web => {
                if spec.url.is_none() {
                    self.error(format!("{path}.url"), "Falta la dirección de la página.");
                }
                let page_size = spec.page_size.unwrap_or_else(|| PageSize::filling(&transform));
                spec.url.clone().map(|url| SourceKind::Web { url, page_size })
            }
        };
        if let Err(e) = transform.validate() {
            self.error(format!("{path}.transform"), e);
        }
        let kind = kind?;
        if let Err(e) = kind.validate() {
            self.error(path, e);
        }
        let name = spec.name.clone().unwrap_or_else(|| kind.default_name().to_owned());
        if let Err(e) = validate_name(&name) {
            self.error(format!("{path}.name"), e);
        }
        let t = &transform;
        let (cw, ch) = (scene.canvas.width as f32, scene.canvas.height as f32);
        if t.x >= cw || t.y >= ch || t.x + t.width <= 0.0 || t.y + t.height <= 0.0 {
            self.warnings.push(Issue {
                path: format!("{path}.transform"),
                message: format!("«{name}» queda fuera del lienzo y no se verá."),
                options: Vec::new(),
            });
        }
        if self.errors.len() > before {
            return None;
        }
        if let Some(url) = kind.page() {
            self.warnings.push(Issue {
                path: format!("{path}.url"),
                message: format!("«{name}» es una página de {}: no se abrirá hasta que la permitas.", page_label(url)),
                options: Vec::new(),
            });
        }
        let mut source = Source::new(scene.free_source_name(&name), kind, transform);
        source.visible = spec.visible;
        Some(source)
    }

    fn image(&mut self, file: Option<&str>, path: &str) -> Option<SourceKind> {
        let at = format!("{path}.path");
        let Some(file) = file else {
            self.error(at, "Falta la ruta de la imagen.");
            return None;
        };
        if let Err(e) = validate_image_path(file) {
            self.error(at, e);
            return None;
        }
        if !std::path::Path::new(file).is_file() {
            self.error(at, "La imagen no existe en este equipo.");
            return None;
        }
        Some(SourceKind::Image { path: file.to_owned() })
    }

    /// Un `text` en una cámara es casi siempre un malentendido: mejor decirlo.
    fn reject_stray_fields(&mut self, spec: &SourceSpec, path: &str) {
        let k = spec.kind;
        let capture = matches!(k, SourceType::Display | SourceType::Window | SourceType::Camera);
        let stray = [
            ("device", spec.device.is_some() && !capture),
            ("path", spec.path.is_some() && k != SourceType::Image),
            ("url", spec.url.is_some() && k != SourceType::Web),
            ("page_size", spec.page_size.is_some() && k != SourceType::Web),
            ("text", spec.text.is_some() && k != SourceType::Text),
            ("size", spec.size.is_some() && k != SourceType::Text),
            ("color", spec.color.is_some() && !matches!(k, SourceType::Text | SourceType::Color)),
        ];
        for (field, _) in stray.into_iter().filter(|(_, is_stray)| *is_stray) {
            self.error(format!("{path}.{field}"), "Este campo no corresponde a este tipo de fuente.");
        }
    }
}

pub fn device_label(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Display => "pantalla",
        DeviceKind::Window => "ventana",
        DeviceKind::Camera => "cámara",
        DeviceKind::Microphone => "micrófono",
        DeviceKind::SystemAudio => "salida de audio",
    }
}

/// Crea una fuente suelta con las mismas reglas que una importación.
pub fn plan_source(spec: &SourceSpec, scene: &Scene, lookup: &dyn DeviceLookup) -> Result<Source, Vec<Issue>> {
    let mut p = Planner { lookup, errors: Vec::new(), warnings: Vec::new() };
    p.source(spec, scene, "source").ok_or(p.errors)
}

pub fn plan(file: &SceneFile, lookup: &dyn DeviceLookup) -> ImportPlan {
    let mut p = Planner { lookup, errors: Vec::new(), warnings: Vec::new() };
    if file.scenes.is_empty() {
        p.error("scenes", "No hay ninguna escena.");
    }
    if file.scenes.len() > limits::SCENES {
        p.error("scenes", crate::ModelError::TooManyScenes);
    }
    let mut scenes = Vec::new();
    for (i, spec) in file.scenes.iter().take(limits::SCENES).enumerate() {
        let path = format!("scenes[{i}]");
        if let Err(e) = validate_name(&spec.name) {
            p.error(format!("{path}.name"), e);
        }
        let canvas = spec.canvas.unwrap_or(Canvas::HORIZONTAL);
        if let Err(e) = canvas.validate() {
            p.error(format!("{path}.canvas"), e);
        }
        if spec.sources.len() > limits::SOURCES_PER_SCENE {
            p.error(format!("{path}.sources"), crate::ModelError::TooManySources);
        }
        let mut scene = Scene::new(spec.name.clone(), canvas);
        for (j, source) in spec.sources.iter().take(limits::SOURCES_PER_SCENE).enumerate() {
            if let Some(source) = p.source(source, &scene, &format!("{path}.sources[{j}]")) {
                scene.sources.push(source);
            }
        }
        scenes.push(scene);
    }
    let audio = file.audio.as_ref().map(|specs| {
        if specs.len() > limits::AUDIO_INPUTS {
            p.error("audio", crate::ModelError::TooManyInputs);
        }
        let mut inputs = Vec::new();
        for (i, spec) in specs.iter().take(limits::AUDIO_INPUTS).enumerate() {
            let path = format!("audio[{i}]");
            let device = match &spec.device {
                None => None,
                wanted => match p.device(spec.kind.device_kind(), wanted.as_deref(), &path) {
                    None => continue,
                    found => found,
                },
            };
            let default = if spec.kind == AudioKind::Microphone { "Micrófono" } else { "Audio del sistema" };
            let mut input = AudioInput::new(spec.name.clone().unwrap_or_else(|| default.into()), spec.kind, device);
            input.volume_db = spec.volume_db;
            input.muted = spec.muted;
            match input.validate() {
                Ok(()) => inputs.push(input),
                Err(e) => p.error(path, e),
            }
        }
        inputs
    });
    ImportPlan { scenes, audio, errors: p.errors, warnings: p.warnings }
}

/// Exporta con los identificadores de dispositivo de este equipo. En otro habrá
/// que volver a elegirlos, y la importación lo dirá.
pub fn export(project: &Project) -> SceneFile {
    let source = |s: &Source| {
        let mut spec = SourceSpec {
            name: Some(s.name.clone()),
            kind: SourceType::Color,
            device: s.kind.device().map(str::to_owned),
            path: None,
            url: None,
            page_size: None,
            text: None,
            size: None,
            color: None,
            placement: None,
            transform: Some(s.transform),
            fit: None,
            visible: s.visible,
        };
        spec.kind = match &s.kind {
            SourceKind::Display { .. } => SourceType::Display,
            SourceKind::Window { .. } => SourceType::Window,
            SourceKind::Camera { .. } => SourceType::Camera,
            SourceKind::Image { path } => {
                spec.path = Some(path.clone());
                SourceType::Image
            }
            SourceKind::Text { text, size, color } => {
                spec.text = Some(text.clone());
                spec.size = Some(*size);
                spec.color = Some(*color);
                SourceType::Text
            }
            SourceKind::Color { color } => {
                spec.color = Some(*color);
                SourceType::Color
            }
            SourceKind::Web { url, page_size } => {
                spec.url = Some(url.clone());
                spec.page_size = Some(*page_size);
                SourceType::Web
            }
        };
        spec
    };
    SceneFile {
        format: FORMAT.into(),
        version: VERSION,
        scenes: project
            .scenes
            .iter()
            .map(|s| SceneSpec {
                name: s.name.clone(),
                canvas: Some(s.canvas),
                sources: s.sources.iter().map(source).collect(),
            })
            .collect(),
        audio: Some(
            project
                .audio
                .iter()
                .map(|a| AudioSpec {
                    name: Some(a.name.clone()),
                    kind: a.kind,
                    device: a.device.clone(),
                    volume_db: a.volume_db,
                    muted: a.muted,
                })
                .collect(),
        ),
    }
}

/// Esquema JSON del formato, generado a partir de estos mismos tipos.
pub fn json_schema() -> serde_json::Value {
    let mut schema = schemars::schema_for!(SceneFile).to_value();
    schema["title"] = "Escenas de Tramoya".into();
    schema
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;
    impl DeviceLookup for Fake {
        fn devices(&self, kind: DeviceKind) -> &[Device] {
            use std::sync::LazyLock;
            static D: LazyLock<[Vec<Device>; 2]> = LazyLock::new(|| {
                let d = |id: &str, name: &str| Device { id: id.into(), name: name.into() };
                [vec![d("mon1", "Monitor A"), d("mon2", "Monitor B")], vec![d("cam1", "Logitech C920")]]
            });
            match kind {
                DeviceKind::Display => &D[0],
                DeviceKind::Camera => &D[1],
                _ => &[],
            }
        }
    }

    fn plan(sources: &str) -> ImportPlan {
        let json =
            format!(r#"{{"format":"tramoya-scenes","version":1,"scenes":[{{"name":"E","sources":[{sources}]}}]}}"#);
        plan_import(&json, &Fake).unwrap()
    }

    #[test]
    fn a_single_device_is_chosen_and_several_are_offered() {
        let p = plan(r#"{"type":"camera","placement":"bottom_right"},{"type":"display"}"#);
        assert_eq!(p.scenes[0].sources[0].kind.device(), Some("cam1"));
        assert_eq!(p.errors.len(), 1);
        assert_eq!(p.errors[0].path, "scenes[0].sources[1].device");
        assert_eq!(p.errors[0].options.len(), 2);
    }

    #[test]
    fn devices_match_by_partial_name() {
        let p = plan(r#"{"type":"display","device":"monitor b"}"#);
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        assert_eq!(p.scenes[0].sources[0].kind.device(), Some("mon2"));
    }

    #[test]
    fn unknown_fields_and_versions_are_rejected() {
        let bad = r#"{"format":"tramoya-scenes","version":1,"scenes":[],"start_streaming":true}"#;
        assert!(plan_import(bad, &Fake).unwrap_err().contains("start_streaming"));
        let newer = r#"{"format":"tramoya-scenes","version":7,"scenes":[]}"#;
        assert!(plan_import(newer, &Fake).unwrap_err().contains('7'));
    }

    #[test]
    fn accepts_a_fenced_block() {
        let json = "```json\n{\"format\":\"tramoya-scenes\",\"version\":1,\"scenes\":[{\"name\":\"A\"}]}\n```";
        assert_eq!(plan_import(json, &Fake).unwrap().scenes.len(), 1);
    }

    #[test]
    fn reports_every_problem_with_its_path() {
        let p = plan(
            r##"{"type":"image","path":"\\\\srv\\x.png"},
               {"type":"text"},
               {"type":"camera","text":"hola"},
               {"type":"color","placement":"full","transform":{"x":0,"y":0,"width":1,"height":1}},
               {"type":"color","transform":{"x":5000,"y":0,"width":10,"height":10}}"##,
        );
        let paths: Vec<_> = p.errors.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "scenes[0].sources[0].path",
                "scenes[0].sources[1].text",
                "scenes[0].sources[2].text",
                "scenes[0].sources[3]"
            ]
        );
        assert_eq!(p.warnings.len(), 1);
    }

    #[test]
    fn a_page_takes_the_size_of_its_place_unless_told() {
        let p = plan(
            r#"{"type":"web","url":"https://alertas.test/v1/CLAVE"},
               {"type":"web","url":"https://alertas.test","transform":{"x":0,"y":0,"width":400.4,"height":8}},
               {"type":"web","url":"https://alertas.test","page_size":{"width":800,"height":600}}"#,
        );
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        let sizes = p.scenes[0].sources.iter().map(|s| match s.kind {
            SourceKind::Web { page_size, .. } => (page_size.width, page_size.height),
            _ => unreachable!(),
        });
        assert_eq!(sizes.collect::<Vec<_>>(), [(1920, 1080), (400, 16), (800, 600)]);
        assert_eq!(p.warnings.len(), 3);
        assert!(!p.warnings[0].message.contains("CLAVE"), "{}", p.warnings[0].message);
        let p = plan(
            r#"{"type":"web"},{"type":"web","url":"file:///C:/x.html"},{"type":"color","url":"https://a.test"},
               {"type":"web","url":"https://a.test","page_size":{"width":9000,"height":600}}"#,
        );
        assert_eq!(p.errors.len(), 4, "{:?}", p.errors);
    }

    #[test]
    fn export_imports_back() {
        let mut project = Project::new("p");
        let t = Transform::placed(Placement::Full, Canvas::HORIZONTAL);
        let scene = &mut project.scenes[0];
        scene.sources.push(Source::new("Pantalla", SourceKind::Display { device: "mon2".into() }, t));
        scene.sources.push(Source::new(
            "Título",
            SourceKind::Text { text: "Hola".into(), size: 90, color: Color(1, 2, 3) },
            Transform::placed(Placement::LowerThird, Canvas::HORIZONTAL),
        ));
        let url = "https://alertas.test/v1?t=1".into();
        scene.sources.push(Source::new(
            "Alertas",
            SourceKind::Web { url, page_size: PageSize { width: 800, height: 600 } },
            t,
        ));
        let json = serde_json::to_string(&export(&project)).unwrap();
        let p = plan_import(&json, &Fake).unwrap();
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        for (a, b) in project.scenes[0].sources.iter().zip(&p.scenes[0].sources) {
            assert_eq!((&a.name, &a.kind, &a.transform), (&b.name, &b.kind, &b.transform));
        }
        assert_eq!(p.audio.unwrap().len(), 2);
    }
}
