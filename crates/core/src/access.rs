//! Quién puede pedir qué. Los permisos son por asistente y se pueden retirar.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Read,
    Edit,
    Record,
    Stream,
}

impl Permission {
    pub fn label(self) -> &'static str {
        match self {
            Self::Read => "Consultar",
            Self::Edit => "Editar escenas y audio",
            Self::Record => "Grabar",
            Self::Stream => "Emitir",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Permissions {
    pub read: bool,
    pub edit: bool,
    pub record: bool,
    pub stream: bool,
    /// Entregar imágenes de la vista previa sin preguntar cada vez.
    pub share_preview: bool,
}

impl Default for Permissions {
    fn default() -> Self {
        Self { read: true, edit: true, record: false, stream: false, share_preview: false }
    }
}

impl Permissions {
    pub fn allows(&self, permission: Permission) -> bool {
        match permission {
            Permission::Read => self.read,
            Permission::Edit => self.edit,
            Permission::Record => self.record,
            Permission::Stream => self.stream,
        }
    }
}

/// Asistente autorizado. Se guarda el resumen del código, nunca el código.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Client {
    pub id: String,
    pub name: String,
    token_hash: String,
    #[serde(default)]
    pub permissions: Permissions,
    pub created: jiff::Timestamp,
    #[serde(default)]
    pub last_used: Option<jiff::Timestamp>,
}

impl Client {
    /// Devuelve el asistente y su código, que no se puede volver a mostrar.
    pub fn new(name: String, permissions: Permissions) -> (Self, String) {
        let token = format!("trm_{}", random_hex::<32>());
        let client = Self {
            id: format!("cli_{}", random_hex::<6>()),
            name,
            token_hash: fingerprint(&token),
            permissions,
            created: jiff::Timestamp::now(),
            last_used: None,
        };
        (client, token)
    }

    /// Compara resúmenes, así que el tiempo que tarda no dice nada del código.
    pub fn matches(&self, token: &str) -> bool {
        self.token_hash == fingerprint(token)
    }
}

/// Reconoce un texto sin guardarlo.
pub(crate) fn fingerprint(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn random_hex<const N: usize>() -> String {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("el sistema no proporciona números aleatorios");
    hex(&bytes)
}

/// Quien da la orden.
#[derive(Debug, Clone, PartialEq)]
pub enum Actor {
    User,
    Assistant { id: String, name: String, permissions: Permissions },
}

impl Actor {
    pub fn label(&self) -> &str {
        match self {
            Self::User => "Tú",
            Self::Assistant { name, .. } => name,
        }
    }

    pub fn is_assistant(&self) -> bool {
        matches!(self, Self::Assistant { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_is_never_stored() {
        let (client, token) = Client::new("Claude".into(), Permissions::default());
        assert!(client.matches(&token));
        assert!(!client.matches("trm_otro"));
        assert!(!serde_json::to_string(&client).unwrap().contains(&token));
    }
}
