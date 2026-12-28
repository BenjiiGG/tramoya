use std::path::{Component, Path, Prefix};

use thiserror::Error;
use url::Url;

use crate::{AudioInput, Canvas, Project, Scene, SourceKind, Transform};

pub mod limits {
    pub const NAME_CHARS: usize = 80;
    pub const SCENES: usize = 50;
    pub const SOURCES_PER_SCENE: usize = 64;
    pub const AUDIO_INPUTS: usize = 6;
    pub const TEXT_CHARS: usize = 2000;
    pub const TEXT_SIZE: std::ops::RangeInclusive<u32> = 8..=512;
    pub const CANVAS_SIDE: std::ops::RangeInclusive<u32> = 128..=4096;
    /// Una fuente puede salirse del lienzo, pero no perderse.
    pub const COORDINATE: f32 = 16384.0;
    pub const VOLUME_DB: std::ops::RangeInclusive<f32> = -60.0..=12.0;
    pub const FPS: [u32; 5] = [24, 25, 30, 50, 60];
    /// Duración que se puede pedir para una grabación: hasta un día.
    pub const RECORDING_SECONDS: std::ops::RangeInclusive<u32> = 1..=86_400;
    pub const IMPORT_BYTES: usize = 1024 * 1024;
    pub const URL_CHARS: usize = 2048;
    /// Lado de la ventana de una página web.
    pub const PAGE_SIDE: std::ops::RangeInclusive<u32> = 16..=4096;
    pub const IMAGE_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "bmp", "gif", "webp"];
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ModelError {
    #[error("El nombre está vacío.")]
    EmptyName,
    #[error("El nombre supera los {} caracteres.", limits::NAME_CHARS)]
    NameTooLong,
    #[error("El nombre contiene caracteres de control.")]
    NameControlChars,
    #[error("Lienzo {width}×{height} no válido: cada lado debe ser par y estar entre 128 y 4096 píxeles.")]
    Canvas { width: u32, height: u32 },
    #[error("La posición o el tamaño no son válidos: usa números finitos, tamaño mínimo de 1 píxel y máximo de 16384.")]
    Transform,
    #[error("El texto supera los {} caracteres.", limits::TEXT_CHARS)]
    TextTooLong,
    #[error("El tamaño de texto debe estar entre 8 y 512.")]
    TextSize,
    #[error("El volumen debe estar entre -60 y +12 dB.")]
    Volume,
    #[error("Fotogramas por segundo no admitidos: {0}. Usa 24, 25, 30, 50 o 60.")]
    Fps(u32),
    #[error("Demasiadas escenas (máximo {}).", limits::SCENES)]
    TooManyScenes,
    #[error("Demasiadas fuentes en una escena (máximo {}).", limits::SOURCES_PER_SCENE)]
    TooManySources,
    #[error("Demasiadas entradas de audio (máximo {}).", limits::AUDIO_INPUTS)]
    TooManyInputs,
    #[error("El proyecto debe tener al menos una escena.")]
    NoScenes,
    #[error("El lienzo vertical necesita una escena vertical, y el principal una que no lo sea.")]
    VerticalScene,
    #[error("Hay identificadores repetidos.")]
    DuplicateId,
    #[error("Falta el identificador del dispositivo.")]
    EmptyDevice,
    #[error("Ruta de imagen no válida: {0}")]
    ImagePath(&'static str),
    #[error("Dirección web no válida: {0}")]
    PageUrl(&'static str),
    #[error("El tamaño de la página debe estar entre 16 y 4096 píxeles por lado.")]
    PageSize,
}

pub fn validate_name(name: &str) -> Result<(), ModelError> {
    if name.trim().is_empty() {
        return Err(ModelError::EmptyName);
    }
    if name.chars().count() > limits::NAME_CHARS {
        return Err(ModelError::NameTooLong);
    }
    if name.chars().any(char::is_control) {
        return Err(ModelError::NameControlChars);
    }
    Ok(())
}

impl Canvas {
    pub fn validate(self) -> Result<(), ModelError> {
        let ok = |v: u32| limits::CANVAS_SIDE.contains(&v) && v.is_multiple_of(2);
        if ok(self.width) && ok(self.height) {
            Ok(())
        } else {
            Err(ModelError::Canvas { width: self.width, height: self.height })
        }
    }
}

impl Transform {
    pub fn validate(&self) -> Result<(), ModelError> {
        let inside = |v: f32| v.is_finite() && v.abs() <= limits::COORDINATE;
        let size = |v: f32| v.is_finite() && (1.0..=limits::COORDINATE).contains(&v);
        let crop = [self.crop.left, self.crop.top, self.crop.right, self.crop.bottom];
        let ok = inside(self.x)
            && inside(self.y)
            && size(self.width)
            && size(self.height)
            && crop.iter().all(|c| *c <= limits::COORDINATE as u32);
        if ok { Ok(()) } else { Err(ModelError::Transform) }
    }
}

/// Comprueba la forma de la ruta, no que el archivo exista: un proyecto sigue
/// siendo válido aunque alguien haya movido una imagen.
///
/// Las rutas de red se rechazan porque en Windows abrir `\\servidor\x` ya envía
/// las credenciales del usuario a ese servidor.
pub fn validate_image_path(path: &str) -> Result<(), ModelError> {
    if path.contains("://") {
        return Err(ModelError::ImagePath("solo se admiten archivos locales, no direcciones web."));
    }
    if path.starts_with("\\\\") || path.starts_with("//") {
        return Err(ModelError::ImagePath("no se admiten rutas de red ni de dispositivo."));
    }
    if path.chars().any(char::is_control) {
        return Err(ModelError::ImagePath("contiene caracteres de control."));
    }
    let parsed = Path::new(path);
    if let Some(Component::Prefix(p)) = parsed.components().next()
        && !matches!(p.kind(), Prefix::Disk(_))
    {
        return Err(ModelError::ImagePath("no se admiten rutas de red ni de dispositivo."));
    }
    if !parsed.is_absolute() {
        return Err(ModelError::ImagePath("debe ser una ruta absoluta."));
    }
    if parsed.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(ModelError::ImagePath("no puede contener «..»."));
    }
    let extension = parsed.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    if !extension.is_some_and(|e| limits::IMAGE_EXTENSIONS.contains(&e.as_str())) {
        return Err(ModelError::ImagePath("formato no admitido (usa png, jpg, bmp, gif o webp)."));
    }
    Ok(())
}

/// Nombre que el navegador de OBS reserva para leer archivos del disco: una
/// página abierta desde ahí puede leerlos todos.
const DISK_HOST: &str = "absolute";

const CUT: &str = "/…";

/// Comprueba la forma de la dirección, no que responda. Solo páginas de un
/// servidor: ni archivos, ni código escrito en la propia dirección.
pub fn validate_page_url(url: &str) -> Result<(), ModelError> {
    let fail = |why| Err(ModelError::PageUrl(why));
    // Así acaban las que enseña `page_label`: quien la copie debe saber que falta algo.
    if url.ends_with(CUT) {
        return fail("está recortada; hace falta completa.");
    }
    if url.chars().count() > limits::URL_CHARS {
        return fail("es demasiado larga.");
    }
    // El navegador ignora los saltos de línea y los espacios: lo que se enseña
    // a la persona dejaría de ser lo que se abre.
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return fail("contiene espacios o caracteres de control.");
    }
    let Ok(parsed) = Url::parse(url) else { return fail("escríbela completa, como https://ejemplo.com/overlay.") };
    if !matches!(parsed.scheme(), "http" | "https") {
        return fail("debe empezar por https:// o http://.");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return fail("no puede llevar usuario ni contraseña.");
    }
    match parsed.host_str() {
        Some(host) if host.trim_end_matches('.').eq_ignore_ascii_case(DISK_HOST) => fail("ese servidor no existe."),
        Some(_) => Ok(()),
        None => fail("falta el servidor."),
    }
}

/// Dirección sin lo que puede ser secreto: muchas páginas de alertas y de chat
/// llevan la clave en la ruta o en los parámetros. El servidor sale en ASCII, para
/// que uno que imita a otro con letras parecidas no se confunda con él.
pub fn page_label(url: &str) -> String {
    let Ok(parsed) = Url::parse(url) else { return "?".into() };
    let origin = parsed.origin().ascii_serialization();
    let plain = matches!(parsed.path(), "" | "/") && parsed.query().is_none() && parsed.fragment().is_none();
    if plain { origin } else { format!("{origin}{CUT}") }
}

/// La dirección tal como la entiende el navegador, para enseñársela a la persona
/// antes de abrirla: con el servidor en ASCII.
pub fn page_address(url: &str) -> String {
    Url::parse(url).map_or_else(|_| url.to_owned(), String::from)
}

/// Lo que hay que tapar si la dirección aparece en un registro: entera, como la
/// escribe el navegador, y la parte que va detrás del servidor.
pub fn page_secrets(url: &str) -> Vec<String> {
    let mut secrets = vec![url.to_owned()];
    if let Ok(parsed) = Url::parse(url) {
        secrets.push(parsed.as_str().to_owned());
        secrets.push(parsed[url::Position::BeforePath..].to_owned());
        secrets.extend(parsed.query().map(str::to_owned));
    }
    secrets
}

impl SourceKind {
    pub fn validate(&self) -> Result<(), ModelError> {
        match self {
            Self::Display { device } | Self::Window { device } | Self::Camera { device } => {
                if device.is_empty() {
                    Err(ModelError::EmptyDevice)
                } else {
                    Ok(())
                }
            }
            Self::Image { path } => validate_image_path(path),
            Self::Text { text, size, .. } => {
                if text.chars().count() > limits::TEXT_CHARS {
                    return Err(ModelError::TextTooLong);
                }
                if !limits::TEXT_SIZE.contains(size) {
                    return Err(ModelError::TextSize);
                }
                Ok(())
            }
            Self::Color { .. } => Ok(()),
            Self::Web { url, page_size } => {
                validate_page_url(url)?;
                let ok = [page_size.width, page_size.height].iter().all(|v| limits::PAGE_SIDE.contains(v));
                if ok { Ok(()) } else { Err(ModelError::PageSize) }
            }
        }
    }
}

impl AudioInput {
    pub fn validate(&self) -> Result<(), ModelError> {
        validate_name(&self.name)?;
        if limits::VOLUME_DB.contains(&self.volume_db) { Ok(()) } else { Err(ModelError::Volume) }
    }
}

impl Scene {
    pub fn validate(&self) -> Result<(), ModelError> {
        validate_name(&self.name)?;
        self.canvas.validate()?;
        if self.sources.len() > limits::SOURCES_PER_SCENE {
            return Err(ModelError::TooManySources);
        }
        for source in &self.sources {
            validate_name(&source.name)?;
            source.kind.validate()?;
            source.transform.validate()?;
        }
        Ok(())
    }
}

pub fn validate_project(project: &Project) -> Result<(), ModelError> {
    validate_name(&project.name)?;
    if !limits::FPS.contains(&project.fps) {
        return Err(ModelError::Fps(project.fps));
    }
    if project.scenes.is_empty() {
        return Err(ModelError::NoScenes);
    }
    if project.scenes.len() > limits::SCENES {
        return Err(ModelError::TooManyScenes);
    }
    if project.audio.len() > limits::AUDIO_INPUTS {
        return Err(ModelError::TooManyInputs);
    }
    project.scenes.iter().try_for_each(Scene::validate)?;
    if !project.canvases_match() {
        return Err(ModelError::VerticalScene);
    }
    project.audio.iter().try_for_each(AudioInput::validate)?;

    let mut ids: Vec<&str> = project.scenes.iter().map(|s| s.id.as_str()).collect();
    ids.extend(project.scenes.iter().flat_map(|s| &s.sources).map(|s| s.id.as_str()));
    ids.extend(project.audio.iter().map(|a| a.id.as_str()));
    let total = ids.len();
    ids.sort_unstable();
    ids.dedup();
    if ids.len() == total { Ok(()) } else { Err(ModelError::DuplicateId) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_paths_that_leave_the_machine() {
        for path in [
            r"\\atacante\share\x.png",
            "//atacante/share/x.png",
            r"\\?\UNC\atacante\x.png",
            r"\\.\pipe\x.png",
            "https://example.com/x.png",
            "file:///etc/x.png",
            "x.png",
        ] {
            assert!(validate_image_path(path).is_err(), "{path}");
        }
    }

    #[test]
    fn accepts_local_images_only_by_extension() {
        let base = if cfg!(windows) { "C:\\fotos\\" } else { "/fotos/" };
        assert_eq!(validate_image_path(&format!("{base}logo.PNG")), Ok(()));
        assert!(validate_image_path(&format!("{base}id_rsa")).is_err());
        assert!(validate_image_path(&format!("{base}..{}x.png", std::path::MAIN_SEPARATOR)).is_err());
    }

    #[test]
    fn only_pages_from_a_server_are_accepted() {
        for url in [
            "https://ejemplo.test/alertas?clave=1",
            "http://localhost:8080/",
            "http://192.168.1.20/reloj.html",
            "https://ejemplo.test/a%20b#c",
        ] {
            assert_eq!(validate_page_url(url), Ok(()), "{url}");
        }
        for url in [
            "",
            "ejemplo.test",
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "data:text/html,<b>x</b>",
            "chrome://settings",
            "https://yo:clave@ejemplo.test/",
            "https://ejemplo.test/a b",
            "https://ejemplo.test/a\nb",
            // Con este servidor el navegador de OBS abre archivos del disco.
            "http://absolute/C:/Windows/win.ini",
            "http://ABSOLUTE./C:/Windows/win.ini",
            "http://absolute:80/C:/Windows/win.ini",
            &page_label("https://ejemplo.test/alertas?clave=1"),
        ] {
            assert!(validate_page_url(url).is_err(), "{url}");
        }
        assert!(validate_page_url(&format!("https://a.test/{}", "x".repeat(limits::URL_CHARS))).is_err());
    }

    #[test]
    fn labels_hide_what_may_be_a_key() {
        assert_eq!(page_label("https://alertas.test/v3/CLAVE?t=OTRA#MAS"), "https://alertas.test/…");
        assert_eq!(page_label("https://alertas.test/?t=CLAVE"), "https://alertas.test/…");
        assert_eq!(page_label("http://localhost:8080"), "http://localhost:8080");
        // «а» cirílica: se ve que no es twitch.tv ni nada parecido.
        assert_eq!(page_label("https://аlertas.test/"), "https://xn--lertas-2nf.test");
    }

    #[test]
    fn rejects_non_finite_geometry() {
        let mut t = Transform::placed(crate::Placement::Full, Canvas::HORIZONTAL);
        assert_eq!(t.validate(), Ok(()));
        t.x = f32::NAN;
        assert_eq!(t.validate(), Err(ModelError::Transform));
        t.x = 0.0;
        t.width = 0.0;
        assert_eq!(t.validate(), Err(ModelError::Transform));
    }

    #[test]
    fn duplicate_ids_are_an_error() {
        let mut project = Project::new("p");
        let copy = project.scenes[0].clone();
        project.scenes.push(copy);
        assert_eq!(validate_project(&project), Err(ModelError::DuplicateId));
    }
}
