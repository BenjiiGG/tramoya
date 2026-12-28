//! Lo lanza el asistente. Habla MCP por la entrada y la salida estándar, y con
//! Tramoya por un canal local: no abre puertos ni usa internet.

use rmcp::ServiceExt;
use rmcp::transport::stdio;
use tramoya_mcp::{Server, TOKEN_ENV};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("--version") => {
            println!("tramoya-mcp {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some(_) => {
            println!(
                "Servidor MCP de Tramoya (stdio). Lo ejecuta tu asistente; no hace falta abrirlo a mano.\n\
                 La configuración se copia desde Tramoya, en Asistentes › Conectar un asistente.\n\
                 Necesita la variable de entorno {TOKEN_ENV}."
            );
            return Ok(());
        }
    }
    let token = std::env::var(TOKEN_ENV).unwrap_or_default();
    if token.is_empty() {
        // Por stderr: la salida estándar es solo para mensajes MCP.
        eprintln!("Falta {TOKEN_ENV}. Crea el acceso en Tramoya, en Asistentes › Conectar un asistente.");
    }
    Server::new(token).serve(stdio()).await?.waiting().await?;
    Ok(())
}
