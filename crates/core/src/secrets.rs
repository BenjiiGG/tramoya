//! Claves de emisión. Van al almacén seguro del sistema: Administrador de
//! credenciales en Windows, Secret Service (GNOME Keyring, KWallet) en Linux.

use std::collections::HashMap;

/// Clave en memoria. Sin `Debug` ni `Serialize`: no puede acabar en un registro
/// ni en un mensaje por descuido.
#[derive(Clone, Default)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

pub trait SecretStore: Send {
    fn set(&mut self, id: &str, secret: &Secret) -> Result<(), String>;
    fn get(&self, id: &str) -> Result<Option<Secret>, String>;
    fn delete(&mut self, id: &str) -> Result<(), String>;
}

const SERVICE: &str = "Tramoya";

pub struct SystemSecrets;

impl SystemSecrets {
    fn entry(id: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, id).map_err(describe)
    }
}

/// El error nunca incluye el valor.
fn describe(e: keyring::Error) -> String {
    if matches!(e, keyring::Error::BadEncoding(_) | keyring::Error::BadDataFormat(..)) {
        return "La clave guardada no se puede leer. Vuelve a escribirla.".into();
    }
    if cfg!(target_os = "linux") {
        format!(
            "No se pudo usar el almacén de claves del sistema ({e}). Comprueba que GNOME Keyring o KWallet están activos y desbloqueados."
        )
    } else {
        format!("No se pudo usar el almacén de claves del sistema ({e}).")
    }
}

impl SecretStore for SystemSecrets {
    fn set(&mut self, id: &str, secret: &Secret) -> Result<(), String> {
        Self::entry(id)?.set_password(secret.expose()).map_err(describe)
    }

    fn get(&self, id: &str) -> Result<Option<Secret>, String> {
        match Self::entry(id)?.get_password() {
            Ok(value) => Ok(Some(Secret::new(value))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(describe(e)),
        }
    }

    fn delete(&mut self, id: &str) -> Result<(), String> {
        match Self::entry(id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(describe(e)),
        }
    }
}

/// Para pruebas: nada sale de la memoria.
#[derive(Default)]
pub struct MemorySecrets(HashMap<String, Secret>);

impl SecretStore for MemorySecrets {
    fn set(&mut self, id: &str, secret: &Secret) -> Result<(), String> {
        self.0.insert(id.to_owned(), secret.clone());
        Ok(())
    }
    fn get(&self, id: &str) -> Result<Option<Secret>, String> {
        Ok(self.0.get(id).cloned())
    }
    fn delete(&mut self, id: &str) -> Result<(), String> {
        self.0.remove(id);
        Ok(())
    }
}
