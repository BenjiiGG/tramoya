//! Canal local entre la aplicación y `tramoya-mcp`.
//!
//! Es una tubería con nombre en Windows y un socket Unix en Linux, accesibles
//! solo para el mismo usuario: no se abre ningún puerto de red. Cada conexión
//! lleva una petición y una respuesta, cada una en una línea de JSON.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{ListenerNonblockingMode, ListenerOptions, Name, Stream};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Command, CommandError, ErrorCode, StudioHandle};

/// Cambia el nombre del canal, para pruebas y varias copias a la vez.
pub const CHANNEL_ENV: &str = "TRAMOYA_CHANNEL";
pub const PROTOCOL: u32 = 1;

const MAX_REQUEST: u64 = 2 * 1024 * 1024;
const MAX_CONNECTIONS: usize = 16;
const POLL: Duration = Duration::from_millis(60);
/// Por debajo del límite de 60 s que aplican algunos clientes MCP.
const PATIENCE: Duration = Duration::from_secs(45);

#[derive(Serialize, Deserialize)]
struct Request {
    protocol: u32,
    token: String,
    command: Command,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Response {
    Ok(Value),
    Error(CommandError),
}

#[cfg(windows)]
fn channel_name() -> io::Result<Name<'static>> {
    use interprocess::local_socket::GenericNamespaced;
    use sha2::{Digest, Sha256};
    let user = std::env::var("USERNAME").unwrap_or_default().to_lowercase();
    let suffix = std::env::var(CHANNEL_ENV).unwrap_or_default();
    let digest = Sha256::digest(format!("{user}|{suffix}").as_bytes());
    let id: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("tramoya-{id}").to_ns_name::<GenericNamespaced>()
}

/// Los clientes MCP lanzan los servidores con muy pocas variables de entorno, así
/// que la carpeta de la sesión se deduce del usuario y no de `XDG_RUNTIME_DIR`.
#[cfg(unix)]
fn channel_name() -> io::Result<Name<'static>> {
    use interprocess::local_socket::GenericFilePath;
    use std::os::unix::fs::MetadataExt;
    use std::path::PathBuf;
    let suffix: String = std::env::var(CHANNEL_ENV)
        .map(|s| format!("-{}", s.chars().filter(char::is_ascii_alphanumeric).collect::<String>()))
        .unwrap_or_default();
    let run = std::fs::metadata("/proc/self").map(|m| PathBuf::from(format!("/run/user/{}", m.uid())));
    let dir =
        run.ok().filter(|d| d.is_dir()).or_else(|| directories::BaseDirs::new().map(|b| b.home_dir().join(".cache")));
    let dir = dir.ok_or(io::ErrorKind::NotFound)?;
    dir.join(format!("tramoya{suffix}.sock")).into_os_string().to_fs_name::<GenericFilePath>()
}

fn listener_options() -> io::Result<ListenerOptions<'static>> {
    let options = ListenerOptions::new().name(channel_name()?).nonblocking(ListenerNonblockingMode::Accept);
    #[cfg(windows)]
    {
        use interprocess::os::windows::local_socket::ListenerOptionsExt;
        use interprocess::os::windows::security_descriptor::SecurityDescriptor;
        // Protegida (P) y con una sola entrada: acceso total para el propietario.
        let owner_only = SecurityDescriptor::deserialize(widestring::u16cstr!("D:P(A;;GA;;;OW)"))?;
        Ok(options.security_descriptor(owner_only))
    }
    #[cfg(unix)]
    {
        use interprocess::os::unix::local_socket::ListenerOptionsExt;
        // Solo hay una copia de la aplicación abierta: si el socket ya existe, es
        // de una sesión que no terminó bien.
        Ok(options.mode(0o600).try_overwrite(true))
    }
}

/// Atiende a `tramoya-mcp` mientras exista. Al soltarlo, el canal desaparece.
pub struct Server {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(handle: StudioHandle) -> io::Result<Self> {
        let listener = listener_options()?.create_sync()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::Builder::new().name("asistentes".into()).spawn(move || {
            let active = Arc::new(AtomicUsize::new(0));
            while !stopped.load(Ordering::Relaxed) {
                let stream = match listener.accept() {
                    Ok(stream) => stream,
                    Err(e) => {
                        if e.kind() != io::ErrorKind::WouldBlock {
                            log::warn!("canal de asistentes: {e}");
                        }
                        std::thread::sleep(POLL);
                        continue;
                    }
                };
                if active.fetch_add(1, Ordering::Relaxed) >= MAX_CONNECTIONS {
                    active.fetch_sub(1, Ordering::Relaxed);
                    continue;
                }
                let (handle, active) = (handle.clone(), active.clone());
                std::thread::spawn(move || {
                    if let Err(e) = serve(stream, &handle) {
                        log::debug!("conexión de asistente: {e}");
                    }
                    active.fetch_sub(1, Ordering::Relaxed);
                });
            }
        })?;
        Ok(Self { stop, thread: Some(thread) })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(stream: Stream, handle: &StudioHandle) -> io::Result<()> {
    // Windows no admite este límite en tuberías; el tope de conexiones basta.
    let _ = stream.set_recv_timeout(Some(Duration::from_secs(10)));
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    reader.by_ref().take(MAX_REQUEST).read_until(b'\n', &mut line)?;
    let response = match serde_json::from_slice::<Request>(&line) {
        Ok(r) if r.protocol != PROTOCOL => Response::Error(
            CommandError::new(ErrorCode::Invalid, "tramoya-mcp y Tramoya son de versiones distintas.")
                .hint("Actualiza Tramoya y reinicia el asistente."),
        ),
        Ok(r) => match handle.assistant(r.token, r.command, PATIENCE) {
            Ok(reply) => Response::Ok(serde_json::to_value(reply).map_err(io::Error::other)?),
            Err(e) => Response::Error(e),
        },
        Err(e) => Response::Error(CommandError::new(ErrorCode::Invalid, format!("Petición no válida: {e}"))),
    };
    let mut bytes = serde_json::to_vec(&response).map_err(io::Error::other)?;
    bytes.push(b'\n');
    let stream = reader.get_mut();
    stream.write_all(&bytes)?;
    stream.flush()
}

/// Lado de `tramoya-mcp`: envía una orden y espera la respuesta.
pub fn call(token: &str, command: &Command) -> Result<Value, CommandError> {
    let off = |_| {
        CommandError::new(ErrorCode::AssistantAccessOff, "Tramoya no está abierta o tiene los asistentes desactivados.")
            .hint("Pide a la persona que abra Tramoya y active «Asistentes». Después repite la orden.")
    };
    let broken = |e: io::Error| {
        CommandError::new(ErrorCode::Internal, format!("Se cortó la conexión con Tramoya ({e})."))
            .hint("Consulta get_status antes de repetir: la acción puede haberse hecho.")
    };
    let mut stream = channel_name().and_then(Stream::connect).map_err(off)?;
    let request = Request { protocol: PROTOCOL, token: token.to_owned(), command: command.clone() };
    let mut bytes = serde_json::to_vec(&request).expect("siempre serializable");
    bytes.push(b'\n');
    stream.write_all(&bytes).and_then(|()| stream.flush()).map_err(broken)?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).map_err(broken)?;
    match serde_json::from_str(&line) {
        Ok(Response::Ok(value)) => Ok(value),
        Ok(Response::Error(e)) => Err(e),
        Err(_) => Err(broken(io::ErrorKind::UnexpectedEof.into())),
    }
}
