//! Reúne la aplicación y el motor en una carpeta que ya se puede usar.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

/// Módulos de libobs que usa la aplicación en Windows. Debe coincidir con la
/// lista de `crates/engine/src/obs/runtime.rs`.
const MODULES: &[&str] = &[
    "image-source",
    "obs-browser",
    "obs-ffmpeg",
    "obs-nvenc",
    "obs-outputs",
    "obs-qsv11",
    "obs-text",
    "obs-x264",
    "win-capture",
    "win-dshow",
    "win-wasapi",
];

/// Archivos de `bin/64bit` que son de la interfaz de OBS, no del motor.
const FRONTEND_ONLY: &[&str] = &["Qt6", "obs64", "obs-scripting", "lua51", "datachannel", "obs-ffmpeg-mux"];

/// El módulo del navegador no carga sin estas, aunque aquí no se usan.
const BROWSER_NEEDS: &[&str] = &["Qt6Core.dll", "Qt6Gui.dll", "Qt6Widgets.dll"];

/// Idiomas del navegador que se incluyen. Los demás ocupan casi 50 MB.
const BROWSER_LOCALES: &[&str] = &["en-US", "es", "es-419"];

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("crates/xtask").to_owned()
}

pub fn cargo_build(release: bool) -> Result<PathBuf> {
    let mut cargo = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cargo.current_dir(root()).args(["build", "-p", "tramoya", "-p", "tramoya-mcp"]);
    if release {
        cargo.arg("--release");
    }
    ensure!(cargo.status()?.success(), "la compilación falló");
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root().join("target"), PathBuf::from);
    Ok(target.join(if release { "release" } else { "debug" }))
}

/// Deja en `stage` la aplicación completa, con la estructura que se instala.
pub fn stage(obs: Option<PathBuf>, stage: &Path, release: bool) -> Result<()> {
    if !cfg!(windows) {
        bail!("En Linux no hace falta: la aplicación usa la libobs del sistema. Ejecuta `cargo run`.");
    }
    let obs = obs.unwrap_or_else(|| PathBuf::from(r"C:\Program Files\obs-studio"));
    ensure!(
        obs.join("bin/64bit/obs.dll").is_file(),
        "no hay un OBS Studio en {}. Indica otra carpeta con --obs.",
        obs.display()
    );
    ensure!(obs.join("core").is_dir(), "{} no es OBS 33: falta la carpeta core/.", obs.display());
    let built = cargo_build(release)?;
    copy_engine(&obs, stage)?;
    let bin = stage.join("bin/64bit");
    for exe in ["tramoya.exe", "tramoya-mcp.exe"] {
        copy(&built.join(exe), &bin.join(exe))?;
    }
    Ok(())
}

fn copy_engine(obs: &Path, stage: &Path) -> Result<()> {
    for entry in fs::read_dir(obs.join("bin/64bit"))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let skip = !entry.file_type()?.is_file()
            || name.ends_with(".pdb")
            || (FRONTEND_ONLY.iter().any(|prefix| name.starts_with(prefix)) && !BROWSER_NEEDS.contains(&&*name));
        if !skip {
            copy(&entry.path(), &stage.join("bin/64bit").join(&name))?;
        }
    }
    // Restos de una lista de módulos anterior.
    for entry in fs::read_dir(stage.join("core")).into_iter().flatten().flatten() {
        if !MODULES.iter().any(|m| entry.file_name() == *m) {
            fs::remove_dir_all(entry.path())?;
        }
    }
    for module in MODULES {
        copy_dir(&obs.join("core").join(module), &stage.join("core").join(module), &wanted)
            .with_context(|| format!("falta el módulo {module}"))?;
    }
    copy_dir(&obs.join("data/libobs"), &stage.join("data/libobs"), &wanted)
}

/// Fuera los símbolos de depuración y los idiomas del navegador que sobran.
fn wanted(file: &Path) -> bool {
    match file.extension().and_then(|e| e.to_str()) {
        Some("pdb") => false,
        Some("pak") if file.parent().is_some_and(|p| p.ends_with("locales")) => {
            file.file_stem().and_then(|s| s.to_str()).is_some_and(|s| BROWSER_LOCALES.contains(&s))
        }
        _ => true,
    }
}

/// Copia solo si cambió, para que repetir la orden sea inmediato.
fn copy(from: &Path, to: &Path) -> Result<()> {
    let source = fs::metadata(from).with_context(|| from.display().to_string())?;
    if let Ok(existing) = fs::metadata(to)
        && existing.len() == source.len()
        && existing.modified()? >= source.modified()?
    {
        return Ok(());
    }
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::copy(from, to).with_context(|| format!("{} → {}", from.display(), to.display()))?;
    Ok(())
}

fn copy_dir(from: &Path, to: &Path, wanted: &dyn Fn(&Path) -> bool) -> Result<()> {
    for entry in fs::read_dir(from).with_context(|| from.display().to_string())? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target, wanted)?;
        } else if wanted(&entry.path()) {
            copy(&entry.path(), &target)?;
        }
    }
    Ok(())
}
