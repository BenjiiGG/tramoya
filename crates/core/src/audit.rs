//! Registro de acciones. Solo guarda descripciones generadas por la propia
//! aplicación: ni claves, ni códigos de acceso, ni el contenido de los textos.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const IN_MEMORY: usize = 300;
const MAX_FILE: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Done,
    Failed,
    Denied,
    /// Quedó a la espera de la persona.
    Asked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub time: jiff::Timestamp,
    pub actor: String,
    pub action: String,
    pub outcome: Outcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

pub struct Audit {
    path: PathBuf,
    file: Option<File>,
    recent: VecDeque<AuditEntry>,
}

impl Audit {
    pub fn open(path: PathBuf) -> Self {
        let recent = std::fs::read_to_string(&path).unwrap_or_default();
        let mut recent: VecDeque<AuditEntry> =
            recent.lines().rev().take(IN_MEMORY).filter_map(|l| serde_json::from_str(l).ok()).collect();
        recent.make_contiguous().reverse();
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_FILE) {
            let _ = std::fs::rename(&path, path.with_extension("log.old"));
        }
        Self { file: Self::append_to(&path), path, recent }
    }

    fn append_to(path: &PathBuf) -> Option<File> {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .inspect_err(|e| log::warn!("sin registro de acciones en disco: {e}"))
            .ok()
    }

    pub fn record(&mut self, actor: &str, action: String, outcome: Outcome, detail: Option<String>) {
        let entry = AuditEntry { time: jiff::Timestamp::now(), actor: actor.to_owned(), action, outcome, detail };
        if let Some(file) = &mut self.file {
            let mut line = serde_json::to_string(&entry).expect("solo son cadenas");
            line.push('\n');
            if let Err(e) = file.write_all(line.as_bytes()) {
                log::warn!("no se pudo anotar la acción: {e}");
            }
        }
        self.recent.push_back(entry);
        if self.recent.len() > IN_MEMORY {
            self.recent.pop_front();
        }
    }

    pub fn recent(&self) -> Vec<AuditEntry> {
        self.recent.iter().rev().cloned().collect()
    }

    pub fn clear(&mut self) {
        self.recent.clear();
        self.file = None;
        let _ = std::fs::remove_file(&self.path);
        self.file = Self::append_to(&self.path);
    }
}
