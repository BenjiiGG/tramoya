//! El estudio: une el modelo, el motor y las personas o asistentes que lo usan.
//!
//! - [`Command`] es la API compartida por la interfaz y el servidor MCP.
//! - [`Admin`] es lo que solo puede hacer la persona.
//! - [`StudioHandle`] habla con el hilo donde viven el [`Studio`] y el motor.
//! - [`bridge`] es el canal local por el que llega el servidor MCP.

mod access;
mod audit;
pub mod bridge;
mod command;
mod confirm;
mod describe;
mod error;
mod secrets;
mod service;
mod settings;
mod setup;
mod studio;
mod view;

pub use access::{Actor, Client, Permission, Permissions};
pub use audit::{AuditEntry, Outcome};
pub use command::*;
pub use confirm::{ConfirmationView, Decision, Question, Ticket};
pub use describe::quoted;
pub use error::{Choice, CommandError, ErrorCode};
pub use secrets::{MemorySecrets, Secret, SecretStore, SystemSecrets};
pub use service::{METER_STEPS, Notice, NoticeLevel, Snapshot, StudioHandle, meter_step, spawn};
pub use settings::{DATA_DIR_ENV, Destination, Paths, Settings};
pub use studio::{Admin, AdminReply, Execution, ImportMode, Studio};
pub use view::*;
