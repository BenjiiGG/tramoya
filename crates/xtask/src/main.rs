//! Tareas del repositorio: `cargo xtask <orden>`.

mod licenses;
mod package;
mod stage;

use std::path::PathBuf;

use anyhow::{Result, bail};

const HELP: &str = "\
Uso: cargo xtask <orden>

  stage [--obs CARPETA] [--release]
        Windows: compila y prepara stage/ con la aplicación y el motor.
  package [--obs CARPETA]
        Crea el instalador en dist/: .exe en Windows (con NSIS) y .deb en Linux.

CARPETA es una instalación o el .zip descomprimido de OBS Studio 33.
";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let obs = args.iter().position(|a| a == "--obs").and_then(|i| args.get(i + 1)).map(PathBuf::from);
    match args.first().map(String::as_str) {
        Some("stage") => {
            let dir = stage::root().join("stage");
            stage::stage(obs, &dir, flag("--release"))?;
            println!("Listo: {}", dir.join("bin/64bit/tramoya.exe").display());
            Ok(())
        }
        Some("package") => package::package(obs),
        Some(other) => bail!("orden desconocida: {other}\n\n{HELP}"),
        None => {
            print!("{HELP}");
            Ok(())
        }
    }
}
