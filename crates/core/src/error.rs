use serde::{Deserialize, Serialize};
use thiserror::Error;
use tramoya_engine::EngineError;
use tramoya_model::ModelError;
use tramoya_model::exchange::Issue;

/// Causa de un error, estable para programas. El texto puede cambiar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Un valor no cumple las reglas.
    Invalid,
    NotFound,
    /// Hay varias opciones y no se elige por el usuario.
    Ambiguous,
    /// Este equipo o sistema no puede hacerlo.
    Unavailable,
    /// No se puede ahora mismo (por ejemplo, ya se está grabando).
    Busy,
    PermissionDenied,
    /// La persona dijo que no en la aplicación.
    Declined,
    /// Nadie respondió a tiempo en la aplicación.
    Expired,
    /// Sigue esperando respuesta en la aplicación.
    PendingConfirmation,
    /// El acceso de asistentes está apagado o la aplicación está cerrada.
    AssistantAccessOff,
    /// El código de acceso no es válido o se revocó.
    Unauthorized,
    Internal,
}

/// Opción concreta que ofrecer cuando falta decidir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[error("{message}")]
pub struct CommandError {
    pub code: ErrorCode,
    pub message: String,
    /// Qué hacer a continuación.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Choice>,
}

impl CommandError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), hint: None, options: Vec::new() }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn options(mut self, options: impl IntoIterator<Item = Choice>) -> Self {
        self.options = options.into_iter().collect();
        self
    }
}

impl From<ModelError> for CommandError {
    fn from(e: ModelError) -> Self {
        Self::new(ErrorCode::Invalid, e.to_string())
    }
}

impl From<EngineError> for CommandError {
    fn from(e: EngineError) -> Self {
        let code = match e {
            EngineError::Unavailable(_) => ErrorCode::Unavailable,
            EngineError::CanvasLocked
            | EngineError::VerticalLocked
            | EngineError::AlreadyRunning
            | EngineError::NotRunning => ErrorCode::Busy,
            EngineError::VerticalOff | EngineError::NoPage => ErrorCode::Invalid,
            EngineError::Preview(_) | EngineError::Start { .. } => ErrorCode::Internal,
        };
        Self::new(code, e.to_string())
    }
}

impl From<Vec<Issue>> for CommandError {
    fn from(issues: Vec<Issue>) -> Self {
        let options: Vec<Choice> =
            issues.iter().flat_map(|i| &i.options).map(|d| Choice { id: d.id.clone(), name: d.name.clone() }).collect();
        let message = issues.iter().map(|i| i.message.as_str()).collect::<Vec<_>>().join(" ");
        let code = if options.is_empty() { ErrorCode::Invalid } else { ErrorCode::Ambiguous };
        let error = Self::new(code, message);
        if options.is_empty() {
            error
        } else {
            error.hint("Pregunta a la persona cuál quiere y repite la orden con su «id».").options(options)
        }
    }
}
