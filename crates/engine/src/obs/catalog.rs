//! Qué tipo de fuente de libobs corresponde a cada cosa en cada plataforma y
//! qué hay disponible de verdad en este equipo.

use serde_json::{Value, json};
use tramoya_model::{AudioKind, Color, DeviceKind, Fit, Source, SourceKind};
use tramoya_obs_sys::Obs;

use super::runtime::string;
use super::web;
use crate::{Capabilities, EncodingSettings, Feature, VideoEncoder};

/// Dispositivo ficticio de Wayland: qué se comparte lo elige el usuario en el
/// diálogo del escritorio, y ninguna aplicación puede saberlo ni saltárselo.
pub(super) const PORTAL: &str = "portal";

pub(super) struct DeviceSource {
    pub type_id: &'static str,
    /// Propiedad con la lista de dispositivos.
    pub property: &'static str,
    pub is_int: bool,
}

const fn string_list(type_id: &'static str, property: &'static str) -> DeviceSource {
    DeviceSource { type_id, property, is_int: false }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(windows, allow(dead_code))]
pub(super) enum Platform {
    Windows,
    X11,
    Wayland,
}

impl Platform {
    fn name(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::X11 => "Linux (X11)",
            Self::Wayland => "Linux (Wayland)",
        }
    }

    pub fn device_source(self, kind: DeviceKind) -> Option<DeviceSource> {
        use DeviceKind as K;
        Some(match (self, kind) {
            (Self::Windows, K::Display) => string_list("monitor_capture", "monitor_id"),
            (Self::Windows, K::Window) => string_list("window_capture", "window"),
            (Self::Windows, K::Camera) => string_list("dshow_input", "video_device_id"),
            (Self::Windows, K::Microphone) => string_list("wasapi_input_capture", "device_id"),
            (Self::Windows, K::SystemAudio) => string_list("wasapi_output_capture", "device_id"),
            (Self::X11, K::Display) => DeviceSource { type_id: "xshm_input", property: "screen", is_int: true },
            (Self::X11, K::Window) => string_list("xcomposite_input", "capture_window"),
            // En Wayland el diálogo del portal ofrece pantallas y ventanas juntas.
            (Self::Wayland, K::Display) => string_list("pipewire-screen-capture-source", ""),
            (Self::Wayland, K::Window) => return None,
            (_, K::Camera) => string_list("v4l2_input", "device_id"),
            (_, K::Microphone) => string_list("pulse_input_capture", "device_id"),
            (_, K::SystemAudio) => string_list("pulse_output_capture", "device_id"),
        })
    }

    /// Tipo de libobs y ajustes para una fuente visual.
    pub fn visual(self, kind: &SourceKind) -> Option<(&'static str, Value)> {
        if let (Some(device_kind), Some(device)) = (kind.device_kind(), kind.device()) {
            let source = self.device_source(device_kind)?;
            let mut settings = json!({});
            if !source.property.is_empty() {
                settings[source.property] =
                    if source.is_int { json!(device.parse::<i64>().ok()?) } else { json!(device) };
            }
            if self == Self::Windows && device_kind == DeviceKind::Window {
                // Windows Graphics Capture: la única vía que ve ventanas dibujadas
                // por GPU. Si el sistema no la tiene, el plugin usa BitBlt.
                settings["method"] = json!(2);
                settings["priority"] = json!(window_match(device));
            }
            return Some((source.type_id, settings));
        }
        Some(match kind {
            SourceKind::Image { path } => ("image_source", json!({ "file": path })),
            SourceKind::Text { text, size, color } if self == Self::Windows => (
                "text_gdiplus",
                json!({
                    "text": text,
                    "font": { "face": "Segoe UI", "style": "Semibold", "size": size, "flags": 0 },
                    "color": bgr(*color),
                }),
            ),
            SourceKind::Text { text, size, color } => (
                "text_ft2_source",
                json!({
                    "text": text,
                    "font": { "face": "Sans", "style": "Bold", "size": size, "flags": 0 },
                    "color1": opaque(*color),
                    "color2": opaque(*color),
                }),
            ),
            SourceKind::Color { color } => {
                ("color_source", json!({ "color": opaque(*color), "width": 64, "height": 64 }))
            }
            SourceKind::Web { url, page_size } => (
                web::SOURCE,
                json!({
                    "url": url,
                    "width": page_size.width,
                    "height": page_size.height,
                    // Sin acceso a los controles de OBS desde la página.
                    "webpage_control_level": 0,
                    // Sigue abierta aunque no se vea: al volver a su escena no
                    // hay que esperar ni se pierde lo que mostraba.
                    "shutdown": false,
                    "restart_when_active": false,
                    // Suena por los altavoces, como cualquier otro programa.
                    "reroute_audio": false,
                }),
            ),
            SourceKind::Display { .. } | SourceKind::Window { .. } | SourceKind::Camera { .. } => return None,
        })
    }

    pub fn audio(self, kind: AudioKind, device: Option<&str>) -> Option<(&'static str, Value)> {
        let source = self.device_source(kind.device_kind())?;
        Some((source.type_id, json!({ source.property: device.unwrap_or("default") })))
    }
}

/// OBS escribe «[programa.exe]: título»; aquí el título va primero, que es lo que
/// la gente reconoce.
pub(super) fn window_name(name: &str) -> String {
    let parts = name.strip_prefix('[').and_then(|n| n.split_once("]: "));
    match parts {
        Some((program, title)) => format!("{title} ({})", program.trim_end_matches(".exe")),
        None => name.to_owned(),
    }
}

/// Ajuste efectivo: un color no tiene proporciones que conservar.
pub(super) fn effective_fit(source: &Source) -> Fit {
    if matches!(source.kind, SourceKind::Color { .. }) { Fit::Stretch } else { source.transform.fit }
}

fn bgr(c: Color) -> u32 {
    u32::from(c.0) | u32::from(c.1) << 8 | u32::from(c.2) << 16
}
fn opaque(c: Color) -> u32 {
    bgr(c) | 0xff00_0000
}

/// En orden de preferencia: primero hardware.
const VIDEO_ENCODERS: &[(&str, &str, bool)] = &[
    ("obs_nvenc_h264_tex", "NVIDIA NVENC (H.264)", true),
    ("h264_texture_amf", "AMD AMF (H.264)", true),
    ("obs_qsv11_v2", "Intel Quick Sync (H.264)", true),
    ("ffmpeg_vaapi_tex", "VA-API (H.264)", true),
    ("obs_x264", "x264, por procesador (H.264)", false),
];

/// NVENC distingue mayúsculas en `rate_control`: con «cqp» no protesta, sino que
/// graba a 10 Mbps constantes.
pub(super) fn encoder_settings(id: &str, settings: &EncodingSettings, streaming: bool) -> Value {
    let (bitrate, quality) = (settings.stream_bitrate_kbps, settings.recording_quality);
    let mut value = match (id, streaming) {
        ("obs_x264", true) => json!({ "rate_control": "CBR", "preset": "veryfast" }),
        ("obs_x264", false) => json!({ "rate_control": "CRF", "crf": quality, "preset": "veryfast" }),
        ("obs_qsv11_v2", false) => json!({ "rate_control": "CQP", "qpi": quality, "qpp": quality, "qpb": quality }),
        ("ffmpeg_vaapi_tex", false) => json!({ "rate_control": "CQP", "qp": quality }),
        (_, true) => json!({ "rate_control": "CBR" }),
        (_, false) => json!({ "rate_control": "CQP", "cqp": quality }),
    };
    if streaming {
        value["bitrate"] = json!(bitrate);
    } else if id == "obs_nvenc_h264_tex" {
        // Sirven para repartir un bitrate fijo. Con calidad constante no hay nada que
        // repartir: medido, sale igual o peor y la GPU trabaja más.
        value["lookahead"] = json!(false);
        value["multipass"] = json!("disabled");
    }
    // Las plataformas piden un fotograma clave cada 2 segundos.
    value["keyint_sec"] = json!(2);
    if id == "obs_x264" {
        value["profile"] = json!("high");
    }
    value
}

pub(super) struct Registered {
    inputs: Vec<String>,
    encoders: Vec<String>,
    outputs: Vec<String>,
}

impl Registered {
    pub fn read(obs: &Obs) -> Self {
        type Enum = unsafe extern "C" fn(usize, *mut *const std::ffi::c_char) -> bool;
        let list = |f: Enum| {
            let mut ids = Vec::new();
            let mut id = std::ptr::null();
            // SAFETY: devuelve falso al acabar y cadenas estáticas mientras tanto.
            unsafe {
                while f(ids.len(), &mut id) {
                    ids.push(string(id));
                }
            }
            ids
        };
        Self {
            inputs: list(obs.obs_enum_input_types),
            encoders: list(obs.obs_enum_encoder_types),
            outputs: list(obs.obs_enum_output_types),
        }
    }

    /// Los tipos con versión se registran como `nombre_v2`.
    fn has_input(&self, id: &str) -> bool {
        self.inputs.iter().any(|i| {
            i == id
                || i.strip_prefix(id)
                    .and_then(|rest| rest.strip_prefix("_v"))
                    .is_some_and(|v| v.bytes().all(|b| b.is_ascii_digit()))
        })
    }

    pub fn capabilities(&self, platform: Platform, engine: String, graphics: Option<String>) -> Capabilities {
        use DeviceKind as K;
        let mut features = Vec::new();
        let mut feature = |id, label, available: bool, note: Option<&str>| {
            features.push(Feature { id, label, available, note: note.map(str::to_owned) });
        };
        let has = |kind| platform.device_source(kind).is_some_and(|s| self.has_input(s.type_id));
        let missing = |what: &'static str| Some(what);

        let display = has(K::Display);
        feature(
            "display_capture",
            "Captura de pantalla",
            display,
            match (platform, display) {
                (Platform::Wayland, true) => Some(
                    "El escritorio abre un diálogo para elegir pantalla o ventana; la aplicación no puede elegir por ti.",
                ),
                (Platform::Wayland, false) => {
                    missing("Falta el plugin de PipeWire de libobs o un portal de escritorio con ScreenCast.")
                }
                (_, false) => missing("El plugin de captura de libobs no está disponible."),
                _ => None,
            },
        );
        let window = has(K::Window);
        feature(
            "window_capture",
            "Captura de ventana",
            window,
            match (platform, window) {
                (Platform::Wayland, _) => Some("En Wayland se elige en el mismo diálogo que la pantalla."),
                (Platform::X11, true) => Some("Una ventana minimizada no se puede capturar."),
                (Platform::Windows, true) => Some("Una ventana minimizada no envía imagen."),
                (_, false) => missing("El plugin de captura de libobs no está disponible."),
            },
        );
        feature("camera", "Cámara", has(K::Camera), None);
        feature("microphone", "Micrófono", has(K::Microphone), None);
        feature("system_audio", "Audio del sistema", has(K::SystemAudio), None);
        let encoders = self.video_encoders();
        let recording = self.outputs.iter().any(|o| o == "mp4_output") && !encoders.is_empty();
        feature("recording", "Grabación en MP4", recording, None);
        let streaming = self.outputs.iter().any(|o| o == "rtmp_output") && !encoders.is_empty();
        feature("streaming", "Emisión RTMP/RTMPS", streaming, None);
        let hardware = encoders.iter().any(|e| e.hardware);
        feature(
            "hardware_encoding",
            "Codificación por hardware",
            hardware,
            (!hardware).then_some("Se usará el procesador (x264)."),
        );
        feature(
            "multistream",
            "Emisión a varios destinos",
            streaming,
            Some("Se comprime una vez por lienzo, pero la subida se multiplica por el número de destinos."),
        );
        let web = self.has_input(web::SOURCE);
        feature(
            "web_overlays",
            "Páginas web",
            web,
            if web {
                Some("Cada página necesita tu permiso la primera vez y suena por los altavoces.")
            } else {
                missing("El OBS Studio de este equipo no incluye el navegador (obs-browser).")
            },
        );
        feature(
            "dual_canvas",
            "Lienzo vertical simultáneo",
            streaming,
            Some("Emitir en los dos lienzos a la vez usa dos codificadores de vídeo. Se graba solo el principal."),
        );
        Capabilities { engine, platform: platform.name().into(), graphics, features, video_encoders: encoders }
    }

    fn video_encoders(&self) -> Vec<VideoEncoder> {
        VIDEO_ENCODERS
            .iter()
            .filter(|(id, ..)| self.encoders.iter().any(|e| e == id))
            .map(|&(id, name, hardware)| VideoEncoder { id: id.into(), name, hardware })
            .collect()
    }
}

/// Cómo vuelve a encontrar libobs una ventana que se cerró: 0, por su clase
/// (`WINDOW_PRIORITY_CLASS`, lo habitual en OBS), o 1, solo por su título exacto.
///
/// WinForms y WPF inventan una clase distinta cada vez que se abre el programa,
/// así que por clase no aparecerían nunca. Se usa el título y no el programa para
/// no enseñar por sorpresa otra ventana suya.
fn window_match(device: &str) -> i32 {
    // «título:clase:programa», con los dos puntos de cada parte escritos «#3A».
    let class = device.split(':').nth(1).unwrap_or_default();
    i32::from(class.starts_with("WindowsForms") || class.starts_with("HwndWrapper["))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recordings_follow_the_chosen_quality_and_streams_the_chosen_bitrate() {
        let settings = EncodingSettings { recording_quality: 23, stream_bitrate_kbps: 4500, ..Default::default() };
        for (id, mode, key) in [
            ("obs_nvenc_h264_tex", "CQP", "cqp"),
            ("h264_texture_amf", "CQP", "cqp"),
            ("obs_qsv11_v2", "CQP", "qpp"),
            ("ffmpeg_vaapi_tex", "CQP", "qp"),
            ("obs_x264", "CRF", "crf"),
        ] {
            let recording = encoder_settings(id, &settings, false);
            assert_eq!((&recording["rate_control"], &recording[key]), (&json!(mode), &json!(23)), "{id}");
            let stream = encoder_settings(id, &settings, true);
            assert_eq!((&stream["rate_control"], &stream["bitrate"]), (&json!("CBR"), &json!(4500)), "{id}");
        }
    }

    #[test]
    fn windows_with_a_changing_class_are_found_by_title() {
        assert_eq!(window_match("Notas:WindowsForms10.Window.8.app.0.352dddd_r8_ad1:notas.exe"), 1);
        assert_eq!(window_match("Panel:HwndWrapper[Panel.exe;;0f1e]:Panel.exe"), 1);
        assert_eq!(window_match("a#3Ab - Bloc de notas:Notepad:Notepad.exe"), 0);
    }
}
