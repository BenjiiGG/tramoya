//! Instaladores: NSIS en Windows y .deb en Linux.

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

use crate::licenses::{chromium_credits, third_party};
use crate::stage::{cargo_build, root, stage};

const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn package(obs: Option<PathBuf>) -> Result<()> {
    let dist = root().join("dist");
    let app = dist.join("app");
    // `dist/app` es solo de esta orden. Desde cero, para que no se cuele nada de
    // una versión anterior.
    if app.exists() {
        fs::remove_dir_all(&app)?;
    }
    fs::create_dir_all(&app)?;
    let made = if cfg!(windows) { windows(obs, &dist, &app)? } else { linux(&dist, &app)? };
    println!("Listo: {} ({:.1} MB)", made.display(), fs::metadata(&made)?.len() as f64 / 1e6);
    Ok(())
}

fn legal(to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    fs::copy(root().join("NOTICE"), to.join("NOTICE.txt"))?;
    fs::copy(root().join("LICENSE"), to.join("LICENSE.txt"))?;
    fs::write(to.join("THIRD-PARTY.txt"), third_party()?)?;
    Ok(())
}

fn windows(obs: Option<PathBuf>, dist: &Path, app: &Path) -> Result<PathBuf> {
    stage(obs, app, true)?;
    legal(app)?;
    fs::copy(root().join("packaging/licenses/OBS-Studio-GPL-2.0.txt"), app.join("OBS-Studio-GPL-2.0.txt"))?;
    fs::copy(root().join("packaging/licenses/CEF-BSD.txt"), app.join("CEF-BSD.txt"))?;
    fs::write(app.join("Chromium-credits.html"), chromium_credits(&app.join("core/obs-browser/resources.pak"))?)?;
    let files = dist.join("files.nsh");
    // Con BOM, para que NSIS lo lea como UTF-8.
    fs::write(&files, format!("\u{feff}{}", delete_macro(app)?))?;
    let out = dist.join(format!("Tramoya-{VERSION}-windows-x64.exe"));
    let known = Path::new(r"C:\Program Files (x86)\NSIS\makensis.exe");
    let makensis = if known.is_file() { known.as_os_str() } else { "makensis".as_ref() };
    let status = Command::new(makensis)
        .args(["/V2", "/WX", "/INPUTCHARSET", "UTF8"])
        .arg(format!("/DVERSION={VERSION}"))
        .arg(format!("/DAPP={}", app.display()))
        .arg(format!("/DFILES={}", files.display()))
        .arg(format!("/DICON={}", root().join("packaging/icon/tramoya.ico").display()))
        .arg(format!("/DOUT={}", out.display()))
        .arg(root().join("packaging/windows/installer.nsi"))
        .status()
        .context("no se encontró makensis: instala NSIS 3 (https://nsis.sourceforge.io)")?;
    ensure!(status.success(), "makensis falló");
    Ok(out)
}

/// Macro de NSIS que borra exactamente los archivos de `app`, y después las
/// carpetas que hayan quedado vacías.
fn delete_macro(app: &Path) -> Result<String> {
    fn walk(app: &Path, dir: &Path, out: &mut String) -> Result<()> {
        let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let relative = path.strip_prefix(app)?.display().to_string();
            ensure!(!relative.contains(['$', '"', '`']), "nombre no admitido por NSIS: {relative}");
            if entry.file_type()?.is_dir() {
                walk(app, &path, out)?;
                writeln!(out, "  RMDir \"$INSTDIR\\{relative}\"")?;
            } else {
                writeln!(out, "  Delete \"$INSTDIR\\{relative}\"")?;
            }
        }
        Ok(())
    }
    let mut out = String::from("!macro DeleteInstalled\n");
    walk(app, app, &mut out)?;
    out.push_str("!macroend\n");
    Ok(out)
}

fn linux(dist: &Path, app: &Path) -> Result<PathBuf> {
    let built = cargo_build(true)?;
    let source = root().join("packaging");
    for exe in ["tramoya", "tramoya-mcp"] {
        install(&built.join(exe), &app.join("usr/bin").join(exe), 0o755)?;
    }
    install(&source.join("linux/tramoya.desktop"), &app.join("usr/share/applications/tramoya.desktop"), 0o644)?;
    let icons = app.join("usr/share/icons/hicolor");
    install(&source.join("icon/tramoya.svg"), &icons.join("scalable/apps/tramoya.svg"), 0o644)?;
    for size in [32, 48, 128, 256, 512] {
        let from = source.join(format!("icon/tramoya-{size}.png"));
        install(&from, &icons.join(format!("{size}x{size}/apps/tramoya.png")), 0o644)?;
    }
    legal(&app.join("usr/share/doc/tramoya"))?;

    // dpkg-shlibdeps calcula las bibliotecas enlazadas, pero solo dentro de un
    // árbol con debian/control. Las que se cargan en marcha van a mano.
    let work = dist.join("deb-work");
    fs::create_dir_all(work.join("debian"))?;
    fs::write(work.join("debian/control"), "Source: tramoya\n\nPackage: tramoya\nArchitecture: any\n")?;
    let exes = ["tramoya", "tramoya-mcp"].map(|exe| app.join("usr/bin").join(exe));
    let linked = output(Command::new("dpkg-shlibdeps").current_dir(&work).arg("-O").args(exes))?;
    let linked = linked.trim().strip_prefix("shlibs:Depends=").context("respuesta inesperada de dpkg-shlibdeps")?;
    let arch = output(Command::new("dpkg").arg("--print-architecture"))?;
    let arch = arch.trim();
    let control = include_str!("../../../packaging/linux/control")
        .replace("@VERSION@", VERSION)
        .replace("@ARCH@", arch)
        .replace("@LINKED@", linked);
    fs::create_dir_all(app.join("DEBIAN"))?;
    fs::write(app.join("DEBIAN/control"), control)?;

    let out = dist.join(format!("tramoya_{VERSION}_{arch}.deb"));
    output(Command::new("dpkg-deb").args(["--root-owner-group", "--build"]).arg(app).arg(&out))?;
    Ok(out)
}

fn install(from: &Path, to: &Path, mode: u32) -> Result<()> {
    fs::create_dir_all(to.parent().context("ruta sin carpeta")?)?;
    fs::copy(from, to).with_context(|| from.display().to_string())?;
    #[cfg(unix)]
    fs::set_permissions(to, std::os::unix::fs::PermissionsExt::from_mode(mode))?;
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}

fn output(command: &mut Command) -> Result<String> {
    let result = command.output().with_context(|| format!("{command:?}"))?;
    ensure!(result.status.success(), "{command:?}: {}", String::from_utf8_lossy(&result.stderr));
    Ok(String::from_utf8(result.stdout)?)
}
