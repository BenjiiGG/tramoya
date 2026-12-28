//! Preguntas de un asistente que solo puede responder la persona, dentro de la
//! aplicación.

use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use crate::access::random_hex;
use crate::{Command, CommandError, ErrorCode, Reply};

/// Lo que se espera antes de dar la pregunta por caducada.
pub const EXPIRES_AFTER: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    Stream,
    Preview,
    Destructive,
    File,
    Page,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// Solo para la vista previa: no volver a preguntar a este asistente.
    AllowAlways,
    Deny,
}

/// Lo que ve la persona.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfirmationView {
    pub id: String,
    pub assistant: String,
    pub question: Question,
    pub title: String,
    pub detail: String,
    pub expires: Instant,
}

type Answer = Result<Reply, CommandError>;

/// Hueco donde aparecerá la respuesta.
#[derive(Default)]
pub struct Slot {
    answer: Mutex<Option<Answer>>,
    ready: Condvar,
}

impl Slot {
    pub(crate) fn fill(&self, answer: Answer) {
        self.answer.lock().get_or_insert(answer);
        self.ready.notify_all();
    }

    pub fn wait(&self, timeout: Duration) -> Option<Answer> {
        let mut answer = self.answer.lock();
        self.ready.wait_while_for(&mut answer, |a| a.is_none(), timeout);
        answer.clone()
    }
}

/// Resguardo que recibe quien pidió la acción.
#[derive(Clone)]
pub struct Ticket {
    pub id: String,
    pub title: String,
    pub slot: Arc<Slot>,
}

impl Ticket {
    /// Espera a la persona. Si tarda más, devuelve un error que explica cómo
    /// seguir preguntando sin repetir la acción.
    pub fn wait(&self, timeout: Duration) -> Answer {
        self.slot.wait(timeout).unwrap_or_else(|| {
            Err(CommandError::new(
                ErrorCode::PendingConfirmation,
                format!("«{}» está esperando respuesta en la ventana de Tramoya.", self.title),
            )
            .hint(format!(
                "No repitas la orden. Pide a la persona que responda en Tramoya y llama a check_confirmation con id \"{}\".",
                self.id
            )))
        })
    }
}

pub(crate) struct Pending {
    pub ticket: Ticket,
    pub client: String,
    pub assistant: String,
    pub question: Question,
    pub detail: String,
    pub command: Command,
    pub expires: Instant,
}

impl Pending {
    pub fn new(
        client: &str,
        assistant: &str,
        question: Question,
        title: String,
        detail: String,
        command: Command,
    ) -> Self {
        let ticket = Ticket { id: format!("cnf_{}", random_hex::<6>()), title, slot: Arc::default() };
        Self {
            ticket,
            client: client.to_owned(),
            assistant: assistant.to_owned(),
            question,
            detail,
            command,
            expires: Instant::now() + EXPIRES_AFTER,
        }
    }

    pub fn view(&self) -> ConfirmationView {
        ConfirmationView {
            id: self.ticket.id.clone(),
            assistant: self.assistant.clone(),
            question: self.question,
            title: self.ticket.title.clone(),
            detail: self.detail.clone(),
            expires: self.expires,
        }
    }
}
