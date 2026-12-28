#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs::File;

use tramoya_core::Paths;

fn main() -> anyhow::Result<()> {
    if std::env::args().any(|a| a == "--version") {
        println!("Tramoya {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let paths = Paths::system();
    std::fs::create_dir_all(&paths.data)?;
    // Dos copias abiertas se pisarían el proyecto. El sistema suelta el bloqueo
    // aunque la aplicación termine mal.
    let lock = File::create(paths.lock())?;
    if lock.try_lock().is_err() {
        rfd::MessageDialog::new()
            .set_title("Tramoya")
            .set_description("Tramoya ya está abierta.")
            .set_level(rfd::MessageLevel::Info)
            .show();
        return Ok(());
    }
    tramoya_app::logging::install(&paths.log());
    log::info!(target: "tramoya", "Tramoya {} en {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS);
    tramoya_app::run(paths)
}
