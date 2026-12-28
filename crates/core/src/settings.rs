use std::path::{Path, PathBuf};

use directories::{ProjectDirs, UserDirs};
use serde::{Deserialize, Serialize};
use tramoya_engine::EncodingSettings;
use tramoya_model::{Program, validate_name, write_atomic};

use crate::access::{Client, fingerprint, random_hex};
use crate::{CommandError, ErrorCode};

/// Carpeta de datos alternativa, para pruebas y para llevarla en un disco externo.
pub const DATA_DIR_ENV: &str = "TRAMOYA_DATA_DIR";

/// Ajustes de la aplicación. Las claves no están aquí: van al almacén seguro.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub project: Option<PathBuf>,
    pub recording_dir: PathBuf,
    pub encoding: EncodingSettings,
    pub destinations: Vec<Destination>,
    /// Los marcados para emitir. Antes solo podía haber uno.
    #[serde(alias = "selected_destination", deserialize_with = "one_or_many")]
    pub selected_destinations: Vec<String>,
    /// Apagado hasta que alguien conecta un asistente.
    pub assistants_enabled: bool,
    pub clients: Vec<Client>,
    pub global_shortcuts: bool,
    /// Huellas de las páginas web que la persona ha dejado abrir. La dirección no
    /// se guarda aquí: puede llevar una clave.
    pub allowed_pages: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            project: None,
            recording_dir: default_recording_dir(),
            encoding: EncodingSettings::default(),
            destinations: Vec::new(),
            selected_destinations: Vec::new(),
            assistants_enabled: false,
            clients: Vec::new(),
            global_shortcuts: true,
            allowed_pages: Vec::new(),
        }
    }
}

fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Selection {
        Many(Vec<String>),
        One(Option<String>),
    }
    Ok(match Selection::deserialize(d)? {
        Selection::Many(ids) => ids,
        Selection::One(id) => id.into_iter().collect(),
    })
}

fn default_recording_dir() -> PathBuf {
    let dirs = UserDirs::new();
    let videos = dirs.as_ref().and_then(|d| d.video_dir().map(Path::to_owned));
    videos.or_else(|| dirs.map(|d| d.home_dir().to_owned())).unwrap_or_default().join("Tramoya")
}

impl Settings {
    /// Unos ajustes ilegibles no deben impedir abrir la aplicación; el archivo
    /// se aparta para no perderlo.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let Ok(bytes) = std::fs::read(path) else { return (Self::default(), None) };
        match serde_json::from_slice(&bytes) {
            Ok(settings) => (settings, None),
            Err(e) => {
                let aside = path.with_extension("json.damaged");
                let _ = std::fs::rename(path, &aside);
                let notice = format!("Los ajustes estaban dañados ({e}) y se han restablecido.");
                (Self::default(), Some(notice))
            }
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        write_atomic(path, &serde_json::to_vec_pretty(self).expect("siempre serializable"))
    }

    /// El permiso es de la dirección exacta: cambiar una letra es otra página.
    pub fn allows_page(&self, url: &str) -> bool {
        self.allowed_pages.contains(&fingerprint(url))
    }

    /// Devuelve si no lo estaba ya.
    pub(crate) fn allow_page(&mut self, url: &str) -> bool {
        let new = !self.allows_page(url);
        if new {
            self.allowed_pages.push(fingerprint(url));
        }
        new
    }

    /// Con un solo destino no hay nada que elegir.
    pub fn is_selected(&self, destination: &str) -> bool {
        self.destinations.len() == 1 || self.selected_destinations.iter().any(|id| id == destination)
    }
}

/// Servidor al que emitir. La clave se guarda aparte, con este identificador.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Destination {
    pub id: String,
    pub name: String,
    pub server: String,
    /// Lienzo que recibe.
    #[serde(default)]
    pub canvas: Program,
}

impl Destination {
    pub fn new(name: String, server: String, canvas: Program) -> Self {
        Self { id: format!("dst_{}", random_hex::<6>()), name, server, canvas }
    }

    pub fn validate(&self) -> Result<(), CommandError> {
        validate_name(&self.name)?;
        let invalid = |m: &str| Err(CommandError::new(ErrorCode::Invalid, m));
        let Some((scheme, rest)) = self.server.split_once("://") else {
            return invalid("El servidor debe empezar por rtmp:// o rtmps://.");
        };
        if !matches!(scheme, "rtmp" | "rtmps") {
            return invalid("Solo se admiten servidores rtmp:// y rtmps://.");
        }
        if self.server.len() > 1024 || self.server.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return invalid("La dirección del servidor contiene espacios o es demasiado larga.");
        }
        let host = rest.split('/').next().unwrap_or_default();
        if host.is_empty() || host.starts_with(':') {
            return invalid("Falta el nombre del servidor.");
        }
        if host.contains('@') {
            return invalid("No pongas usuario ni contraseña en la dirección: usa el campo de la clave.");
        }
        Ok(())
    }

    /// Lo único del servidor que ve un asistente: hay quien pega la clave en la
    /// dirección, así que el resto no se enseña.
    pub fn host(&self) -> &str {
        let rest = self.server.split_once("://").map_or("", |(_, r)| r);
        rest.split(['/', '?']).next().unwrap_or_default()
    }

    pub fn is_encrypted(&self) -> bool {
        self.server.starts_with("rtmps://")
    }
}

/// Dónde vive cada archivo.
#[derive(Debug, Clone)]
pub struct Paths {
    pub data: PathBuf,
}

impl Paths {
    pub fn system() -> Self {
        let data = std::env::var_os(DATA_DIR_ENV).map(PathBuf::from).unwrap_or_else(|| {
            ProjectDirs::from("", "", "Tramoya").map(|d| d.data_dir().to_owned()).unwrap_or_else(|| "tramoya".into())
        });
        Self { data }
    }

    pub fn settings(&self) -> PathBuf {
        self.data.join("ajustes.json")
    }
    pub fn projects(&self) -> PathBuf {
        self.data.join("proyectos")
    }
    pub fn audit(&self) -> PathBuf {
        self.data.join("acciones.log")
    }
    pub fn lock(&self) -> PathBuf {
        self.data.join("en-uso.lock")
    }
    pub fn log(&self) -> PathBuf {
        self.data.join("tramoya.log")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(server: &str) -> bool {
        Destination::new("Prueba".into(), server.into(), Program::Main).validate().is_ok()
    }

    #[test]
    fn only_rtmp_servers_without_credentials() {
        assert!(check("rtmp://127.0.0.1:1935/live"));
        assert!(check("rtmps://ingest.example.com/app"));
        for bad in ["", "http://x/y", "rtmp://", "rtmp:///app", "rtmp://u:p@host/app", "rtmp://host/a b", "rtmp://:1/a"]
        {
            assert!(!check(bad), "{bad}");
        }
    }

    #[test]
    fn the_host_hides_keys_pasted_in_the_address() {
        let d = Destination::new("X".into(), "rtmp://host.example/app/live_SECRETO".into(), Program::Main);
        assert_eq!(d.host(), "host.example");
    }
}
