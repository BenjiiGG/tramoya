use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// 60 bits aleatorios en base 32 (alfabeto Crockford): corto para que un
/// asistente lo copie sin errores y con probabilidad de colisión despreciable.
fn random_suffix() -> String {
    const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).expect("el sistema no proporciona números aleatorios");
    bytes.iter().map(|b| ALPHABET[(b & 31) as usize] as char).collect()
}

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident, $prefix:literal) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new() -> Self {
                Self(format!(concat!($prefix, "_{}"), random_suffix()))
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }
        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id_type!(
    /// Identificador estable de una escena (`scn_…`).
    SceneId,
    "scn"
);
id_type!(
    /// Identificador estable de una fuente dentro de una escena (`src_…`).
    SourceId,
    "src"
);
id_type!(
    /// Identificador estable de una entrada del mezclador de audio (`aud_…`).
    InputId,
    "aud"
);
