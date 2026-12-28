use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::{ModelError, PROJECT_VERSION, Project, validate_project};

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("No se pudo acceder a {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("El proyecto está dañado: {0}")]
    Corrupt(String),
    #[error("El proyecto es de una versión más nueva de Tramoya ({0}). Actualiza la aplicación.")]
    TooNew(u32),
    #[error("El proyecto no es válido: {0}")]
    Invalid(#[from] ModelError),
}

/// Escribe el archivo entero o nada: archivo temporal en la misma carpeta,
/// volcado a disco y renombrado.
pub fn write_atomic(path: &Path, contents: &[u8]) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let mut name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_owned();
    name.push(".tmp");
    let temp = dir.join(name);
    let mut file = fs::File::create(&temp)?;
    file.write_all(contents)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temp, path)
}

#[derive(Debug)]
pub enum LoadOutcome {
    Loaded(Project),
    /// El archivo principal estaba dañado y se usó la copia anterior.
    Recovered {
        project: Project,
        damaged: PathBuf,
    },
    Missing,
}

/// Un proyecto por archivo, con la versión anterior al lado (`.bak`).
#[derive(Debug, Clone)]
pub struct ProjectStore {
    path: PathBuf,
}

impl ProjectStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn sibling(&self, suffix: &str) -> PathBuf {
        let mut name = self.path.file_name().unwrap_or_default().to_owned();
        name.push(suffix);
        self.path.with_file_name(name)
    }

    pub fn save(&self, project: &Project) -> Result<(), StoreError> {
        validate_project(project)?;
        let json = serde_json::to_vec_pretty(project).expect("el modelo siempre es serializable");
        let io = |source| StoreError::Io { path: self.path.clone(), source };
        // La copia anterior solo se renueva si lo que hay en disco es legible:
        // así un archivo dañado nunca pisa la última copia buena.
        if read(&self.path).is_ok() {
            fs::copy(&self.path, self.sibling(".bak")).map_err(io)?;
        }
        write_atomic(&self.path, &json).map_err(io)
    }

    pub fn load(&self) -> Result<LoadOutcome, StoreError> {
        let error = match read(&self.path) {
            Ok(project) => return Ok(LoadOutcome::Loaded(project)),
            Err(StoreError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                return Ok(LoadOutcome::Missing);
            }
            Err(e @ (StoreError::TooNew(_) | StoreError::Io { .. })) => return Err(e),
            Err(e) => e,
        };
        let Ok(project) = read(&self.sibling(".bak")) else { return Err(error) };
        // Se conserva el archivo dañado por si se puede rescatar algo a mano.
        let damaged = self.sibling(".damaged");
        fs::rename(&self.path, &damaged).map_err(|source| StoreError::Io { path: self.path.clone(), source })?;
        Ok(LoadOutcome::Recovered { project, damaged })
    }
}

fn read(path: &Path) -> Result<Project, StoreError> {
    let bytes = fs::read(path).map_err(|source| StoreError::Io { path: path.to_owned(), source })?;
    let corrupt = |e: serde_json::Error| StoreError::Corrupt(e.to_string());
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(corrupt)?;
    match value.get("version").and_then(serde_json::Value::as_u64) {
        Some(v) if v > u64::from(PROJECT_VERSION) => {
            return Err(StoreError::TooNew(u32::try_from(v).unwrap_or(u32::MAX)));
        }
        Some(_) => {}
        None => return Err(StoreError::Corrupt("falta la versión".into())),
    }
    let mut project: Project = serde_json::from_value(value).map_err(corrupt)?;
    if !project.scenes.is_empty() {
        if project.scene(&project.active_scene).is_none() {
            project.active_scene = project.scenes[0].id.clone();
        }
        if !project.canvases_match() {
            project.vertical_scene = None;
        }
    }
    validate_project(&project)?;
    Ok(project)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, ProjectStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = ProjectStore::new(dir.path().join("proyecto.json"));
        (dir, store)
    }

    #[test]
    fn a_vertical_canvas_that_no_longer_fits_is_turned_off() {
        let (_dir, store) = store();
        let mut project = Project::new("p");
        project.scenes.push(crate::Scene::new("V", crate::Canvas::VERTICAL));
        project.vertical_scene = Some(project.scenes[1].id.clone());
        store.save(&project).unwrap();
        assert!(matches!(store.load().unwrap(), LoadOutcome::Loaded(p) if p == project));

        project.vertical_scene = Some(project.scenes[0].id.clone());
        assert!(store.save(&project).is_err());
        fs::write(&store.path, serde_json::to_vec(&project).unwrap()).unwrap();
        assert!(matches!(store.load().unwrap(), LoadOutcome::Loaded(p) if p.vertical_scene.is_none()));
    }

    #[test]
    fn round_trip() {
        let (_dir, store) = store();
        assert!(matches!(store.load().unwrap(), LoadOutcome::Missing));
        let project = Project::new("Mi directo");
        store.save(&project).unwrap();
        assert!(matches!(store.load().unwrap(), LoadOutcome::Loaded(p) if p == project));
    }

    #[test]
    fn a_truncated_file_falls_back_to_the_previous_copy() {
        let (_dir, store) = store();
        let first = Project::new("Primera");
        store.save(&first).unwrap();
        store.save(&Project::new("Segunda")).unwrap();
        fs::write(store.path(), b"{\"version\":1,\"na").unwrap();
        match store.load().unwrap() {
            LoadOutcome::Recovered { project, damaged } => {
                assert_eq!(project, first);
                assert!(damaged.exists());
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn saving_over_a_damaged_file_keeps_the_good_copy() {
        let (_dir, store) = store();
        store.save(&Project::new("Buena")).unwrap();
        store.save(&Project::new("Buena")).unwrap();
        fs::write(store.path(), b"basura").unwrap();
        store.save(&Project::new("Nueva")).unwrap();
        assert_eq!(read(&store.sibling(".bak")).unwrap().name, "Buena");
    }

    #[test]
    fn newer_versions_are_not_touched() {
        let (_dir, store) = store();
        fs::write(store.path(), br#"{"version": 99}"#).unwrap();
        assert!(matches!(store.load(), Err(StoreError::TooNew(99))));
        assert!(store.path().exists());
    }
}
