//! Diálogos de archivos del sistema. Van en otro hilo para que la vista previa no
//! se congele mientras alguien busca una carpeta.

use std::path::{Path, PathBuf};

use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui;
use tramoya_model::limits;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    AddImage,
    RecordingFolder,
    OpenProject,
    SaveProject,
    ImportScenes,
    ExportScenes,
}

pub struct FilePicker {
    tx: Sender<(Purpose, PathBuf)>,
    rx: Receiver<(Purpose, PathBuf)>,
}

impl Default for FilePicker {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        Self { tx, rx }
    }
}

impl FilePicker {
    pub fn open(&self, ctx: &egui::Context, purpose: Purpose, start: Option<&Path>, name: &str) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        let mut dialog = rfd::FileDialog::new();
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        let name = name.to_owned();
        std::thread::spawn(move || {
            let json = |d: rfd::FileDialog| d.add_filter("JSON", &["json"]);
            let picked = match purpose {
                Purpose::AddImage => {
                    dialog.set_title("Elegir imagen").add_filter("Imágenes", &limits::IMAGE_EXTENSIONS).pick_file()
                }
                Purpose::RecordingFolder => dialog.set_title("Carpeta de grabaciones").pick_folder(),
                Purpose::OpenProject => json(dialog.set_title("Abrir proyecto")).pick_file(),
                Purpose::SaveProject => json(dialog.set_title("Guardar proyecto como").set_file_name(name)).save_file(),
                Purpose::ImportScenes => json(dialog.set_title("Importar escenas")).pick_file(),
                Purpose::ExportScenes => json(dialog.set_title("Exportar escenas").set_file_name(name)).save_file(),
            };
            if let Some(path) = picked {
                let _ = tx.send((purpose, path));
                ctx.request_repaint();
            }
        });
    }

    pub fn poll(&self) -> Option<(Purpose, PathBuf)> {
        self.rx.try_recv().ok()
    }
}
