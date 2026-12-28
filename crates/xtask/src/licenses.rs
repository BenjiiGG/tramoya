//! Reúne las licencias de las bibliotecas de Rust que acaban en los binarios.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::stage::root;

/// Los avisos de Chromium y de todo lo que lleva dentro: la página
/// `chrome://credits`, que va comprimida en los recursos del navegador.
pub fn chromium_credits(resources: &Path) -> Result<Vec<u8>> {
    let pak = fs::read(resources).with_context(|| resources.display().to_string())?;
    let number = |at: usize, len: usize| -> Option<usize> {
        Some(pak.get(at..at + len)?.iter().rev().fold(0, |n, &b| n << 8 | usize::from(b)))
    };
    // Versión 5: cabecera de 12 bytes y una tabla de (identificador, posición).
    ensure!(number(0, 4) == Some(5), "formato de {} desconocido", resources.display());
    let count = number(8, 2).context("recursos incompletos")?;
    let offset = |i: usize| number(12 + 6 * i + 2, 4);
    for i in 0..count {
        let (start, end) = offset(i).zip(offset(i + 1)).context("recursos incompletos")?;
        // Lo comprimido con Brotli empieza por 1E 9B y su tamaño real en 6 bytes.
        let big = number(start + 2, 6).is_some_and(|size| size > 5_000_000);
        let Some(packed) = pak.get(start..end).filter(|d| big && d.starts_with(&[0x1e, 0x9b])) else { continue };
        let mut page = Vec::new();
        brotli_decompressor::BrotliDecompress(&mut &packed[8..], &mut page)?;
        let title = b"<title>Credits</title>";
        if page.windows(title.len()).take(4000).any(|w| w == title) {
            return Ok(page);
        }
    }
    anyhow::bail!("{} no contiene los avisos de Chromium", resources.display())
}

pub fn third_party() -> Result<String> {
    let triple = if cfg!(windows) { "x86_64-pc-windows-msvc" } else { "x86_64-unknown-linux-gnu" };
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let tree = Command::new(&cargo)
        .current_dir(root())
        .args(["tree", "--locked", "-e", "normal", "--prefix", "none", "--format", "{p}", "--target", triple])
        .args(["-p", "tramoya", "-p", "tramoya-mcp"])
        .output()?;
    ensure!(tree.status.success(), "{}", String::from_utf8_lossy(&tree.stderr));
    // Cada línea: «nombre vVERSIÓN (algo)».
    let used: BTreeSet<(String, String)> = String::from_utf8(tree.stdout)?
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?.to_owned(), words.next()?.trim_start_matches('v').to_owned()))
        })
        .collect();

    let metadata = Command::new(&cargo)
        .current_dir(root())
        .args(["metadata", "--locked", "--format-version", "1", "--filter-platform", triple])
        .output()?;
    ensure!(metadata.status.success(), "{}", String::from_utf8_lossy(&metadata.stderr));
    let metadata: Value = serde_json::from_slice(&metadata.stdout)?;

    let mut out = String::from("Bibliotecas de Rust incluidas en Tramoya y sus licencias.\n\n");
    // Texto de licencia → bibliotecas que lo llevan. Muchos son idénticos.
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut found = 0;
    for package in metadata["packages"].as_array().context("metadata sin paquetes")? {
        let text = |key: &str| package[key].as_str().unwrap_or_default();
        let id = (text("name").to_owned(), text("version").to_owned());
        // Lo que no tiene origen es de este repositorio.
        if package["source"].is_null() || !used.contains(&id) {
            continue;
        }
        found += 1;
        let label = format!("{} {}", id.0, id.1);
        let license = if text("license").is_empty() { "ver su texto" } else { text("license") };
        writeln!(out, "{label}: {license}  {}", text("repository"))?;
        let dir = Path::new(text("manifest_path")).parent().context("ruta sin carpeta")?;
        for entry in fs::read_dir(dir)?.flatten() {
            let name = entry.file_name().to_string_lossy().to_uppercase();
            let is_license = ["LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT", "UNLICENSE"]
                .iter()
                .any(|prefix| name.starts_with(prefix));
            if is_license && entry.path().is_file() {
                let text = String::from_utf8_lossy(&fs::read(entry.path())?).replace("\r\n", "\n");
                let packages = texts.entry(text.trim().to_owned()).or_default();
                if !packages.contains(&label) {
                    packages.push(label.clone());
                }
            }
        }
    }
    ensure!(found > 50, "solo se reconocieron {found} bibliotecas: ¿cambió el formato de cargo?");
    for (text, packages) in texts {
        write!(out, "\n{}\n{}\n\n{text}\n", "=".repeat(78), packages.join(", "))?;
    }
    Ok(out)
}
