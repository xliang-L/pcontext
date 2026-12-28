use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::rngs::OsRng;
use rand::RngCore;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::error::{Result, VaultError};

pub const NONCE_LEN: usize = 24;
pub const KEY_LEN: usize = 32;
pub const SALT_LEN: usize = 16;

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct MasterKey(pub [u8; KEY_LEN]);

impl MasterKey {
    pub fn random() -> Self {
        let mut bytes = [0u8; KEY_LEN];
        OsRng.fill_bytes(&mut bytes);
        Self(bytes)
    }

    pub fn from_slice(slice: &[u8]) -> Result<Self> {
        if slice.len() != KEY_LEN {
            return Err(VaultError::Crypto(format!(
                "invalid key length: expected {KEY_LEN}, got {}",
                slice.len()
            )));
        }
        let mut bytes = [0u8; KEY_LEN];
        bytes.copy_from_slice(slice);
        Ok(Self(bytes))
    }
}

pub fn random_salt() -> [u8; SALT_LEN] {
    let mut salt = [0u8; SALT_LEN];
    OsRng.fill_bytes(&mut salt);
    salt
}

/// Derive a 256-bit Key Encryption Key (KEK) from a user passphrase using Argon2id.
pub fn derive_key_argon2id(passphrase: &str, salt: &[u8; SALT_LEN]) -> Result<MasterKey> {
    // 19 MiB, 2 iterations, 1 lane — OWASP minimum recommendation, fast & strong on consumer hardware.
    let params = Params::new(19 * 1024, 2, 1, Some(KEY_LEN))
        .map_err(|e| VaultError::Crypto(format!("argon2 params: {e}")))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; KEY_LEN];
    argon2
        .hash_password_into(passphrase.as_bytes(), salt, &mut out)
        .map_err(|e| VaultError::Crypto(format!("argon2 derive: {e}")))?;
    Ok(MasterKey(out))
}

/// Encrypt plaintext using XChaCha20-Poly1305 with a fresh random 192-bit nonce and AAD.
/// Envelope layout: `nonce (24 bytes) || ciphertext+tag`.
pub fn encrypt_aead(key: &MasterKey, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
    let cipher = XChaCha20Poly1305::new((&key.0).into());
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = XNonce::from_slice(&nonce_bytes);
    let ct = cipher
        .encrypt(
            nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| VaultError::Crypto("AEAD encryption failed".into()))?;
    let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Decrypt an envelope produced by `encrypt_aead`, verifying integrity and AAD.
pub fn decrypt_aead(key: &MasterKey, aad: &[u8], envelope: &[u8]) -> Result<Vec<u8>> {
    if envelope.len() <= NONCE_LEN {
        return Err(VaultError::Crypto("truncated ciphertext envelope".into()));
    }
    let (nonce_bytes, ct) = envelope.split_at(NONCE_LEN);
    let cipher = XChaCha20Poly1305::new((&key.0).into());
    let nonce = XNonce::from_slice(nonce_bytes);
    cipher
        .decrypt(nonce, Payload { msg: ct, aad })
        .map_err(|_| VaultError::Crypto("decryption failed (wrong key or tampered data)".into()))
}
