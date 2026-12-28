//! Registro técnico en un archivo, para diagnosticar problemas. El motor ya
//! tacha las claves antes de que lleguen aquí.

use std::fs::File;
use std::io::Write;
use std::path::Path;

use parking_lot::Mutex;

struct FileLog {
    file: Mutex<Option<File>>,
    console: bool,
}

impl log::Log for FileLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        // wgpu y compañía son muy habladores; solo interesan sus avisos.
        let own = ["tramoya", "libobs"].iter().any(|t| metadata.target().starts_with(t));
        metadata.level() <= if own { log::Level::Info } else { log::Level::Warn }
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let now = jiff::ZonedDateTime::now().strftime("%H:%M:%S%.3f");
        let line = format!("{now} {:5} {}: {}\n", record.level(), record.target(), record.args());
        if self.console {
            eprint!("{line}");
        }
        if let Some(file) = &mut *self.file.lock() {
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {}
}

pub fn install(path: &Path) {
    let file = File::create(path).ok();
    let console = std::env::var_os("TRAMOYA_LOG").is_some();
    if log::set_boxed_logger(Box::new(FileLog { file: Mutex::new(file), console })).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    std::panic::set_hook(Box::new(|info| log::error!(target: "tramoya", "pánico: {info}")));
}
