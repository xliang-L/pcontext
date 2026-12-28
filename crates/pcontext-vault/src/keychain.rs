//! Only persist settings after a fresh platform entry can retrieve the new credential.
//! A keyring build using a mock backend cannot satisfy this check.
use zeroize::Zeroizing;

use crate::{Result, VaultError};

fn entry(service: &str, id: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(service, id).map_err(|e| VaultError::Keyring(e.to_string()))
}

pub fn save_verified(service: &str, id: &str, secret: &str) -> Result<()> {
    let handle = entry(service, id)?;
    handle
        .set_password(secret)
        .map_err(|e| VaultError::Keyring(e.to_string()))?;
    let result = load(service, id)?;
    if result.as_str() != secret {
        return Err(VaultError::Keyring("Keychain verification failed".into()));
    }
    Ok(())
}

pub fn load(service: &str, id: &str) -> Result<Zeroizing<String>> {
    entry(service, id)?
        .get_password()
        .map(Zeroizing::new)
        .map_err(|e| VaultError::Keyring(e.to_string()))
}

pub fn delete(service: &str, id: &str) -> Result<()> {
    match entry(service, id)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(VaultError::Keyring(e.to_string())),
    }
}
