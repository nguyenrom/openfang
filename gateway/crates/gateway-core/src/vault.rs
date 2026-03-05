//! Credential Vault — AES-256-GCM encryption for channel credentials at rest.
//!
//! Encrypts sensitive data (page tokens, API keys, etc.) before storing in PostgreSQL.
//! Decrypts on-the-fly when starting adapters.

use aes_gcm::{
    aead::{Aead, KeyInit, OsRng},
    Aes256Gcm, Key, Nonce,
};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use tracing::info;

/// Nonce size for AES-256-GCM (96 bits / 12 bytes).
const NONCE_SIZE: usize = 12;

/// Credential vault for encrypting/decrypting channel credentials.
#[derive(Clone)]
pub struct CredentialVault {
    cipher: Aes256Gcm,
}

impl CredentialVault {
    /// Create a vault from a 32-byte hex-encoded key.
    ///
    /// Generate a key: `openssl rand -hex 32`
    pub fn from_hex_key(hex_key: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let key_bytes = hex::decode(hex_key)?;
        if key_bytes.len() != 32 {
            return Err("Key must be exactly 32 bytes (64 hex chars)".into());
        }
        let key = Key::<Aes256Gcm>::from_slice(&key_bytes);
        let cipher = Aes256Gcm::new(key);
        Ok(Self { cipher })
    }

    /// Create a vault from environment variable `CREDENTIAL_ENCRYPTION_KEY`.
    pub fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        let key = std::env::var("CREDENTIAL_ENCRYPTION_KEY")
            .map_err(|_| "CREDENTIAL_ENCRYPTION_KEY not set")?;
        Self::from_hex_key(&key)
    }

    /// Create a vault with an auto-generated key (for development/testing).
    pub fn generate() -> Self {
        let mut key_bytes = [0u8; 32];
        OsRng.fill_bytes(&mut key_bytes);
        let key = Key::<Aes256Gcm>::from_slice(&key_bytes);
        let cipher = Aes256Gcm::new(key);
        info!("Generated ephemeral encryption key (dev mode)");
        Self { cipher }
    }

    /// Encrypt plaintext bytes. Returns nonce + ciphertext concatenated.
    pub fn encrypt(&self, plaintext: &[u8]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut nonce_bytes = [0u8; NONCE_SIZE];
        OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);

        let ciphertext = self
            .cipher
            .encrypt(nonce, plaintext)
            .map_err(|e| format!("Encryption failed: {e}"))?;

        // Output: [12-byte nonce][ciphertext]
        let mut output = Vec::with_capacity(NONCE_SIZE + ciphertext.len());
        output.extend_from_slice(&nonce_bytes);
        output.extend_from_slice(&ciphertext);
        Ok(output)
    }

    /// Decrypt nonce + ciphertext back to plaintext.
    pub fn decrypt(&self, data: &[u8]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        if data.len() < NONCE_SIZE {
            return Err("Data too short to contain nonce".into());
        }
        let (nonce_bytes, ciphertext) = data.split_at(NONCE_SIZE);
        let nonce = Nonce::from_slice(nonce_bytes);

        let plaintext = self
            .cipher
            .decrypt(nonce, ciphertext)
            .map_err(|e| format!("Decryption failed: {e}"))?;

        Ok(plaintext)
    }

    /// Encrypt a JSON value and return base64-encoded string for DB storage.
    pub fn encrypt_json(
        &self,
        value: &serde_json::Value,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let json_bytes = serde_json::to_vec(value)?;
        let encrypted = self.encrypt(&json_bytes)?;
        Ok(base64_encode(&encrypted))
    }

    /// Decrypt a base64-encoded string back to JSON.
    pub fn decrypt_json(
        &self,
        encoded: &str,
    ) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        let encrypted = base64_decode(encoded)?;
        let plaintext = self.decrypt(&encrypted)?;
        let value = serde_json::from_slice(&plaintext)?;
        Ok(value)
    }
}

fn base64_encode(data: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(data.len() * 4 / 3 + 4);
    // Simple base64 using standard library-compatible approach
    // In production, use the `base64` crate
    for chunk in data.chunks(3) {
        let b = match chunk.len() {
            3 => ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32),
            2 => ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8),
            1 => (chunk[0] as u32) << 16,
            _ => 0,
        };
        let chars: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        s.push(chars[((b >> 18) & 0x3F) as usize] as char);
        s.push(chars[((b >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            s.push(chars[((b >> 6) & 0x3F) as usize] as char);
        } else {
            s.push('=');
        }
        if chunk.len() > 2 {
            s.push(chars[(b & 0x3F) as usize] as char);
        } else {
            s.push('=');
        }
    }
    s
}

fn base64_decode(encoded: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let chars = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = Vec::new();
    let bytes: Vec<u8> = encoded
        .bytes()
        .filter(|&b| b != b'\n' && b != b'\r' && b != b' ')
        .collect();

    for chunk in bytes.chunks(4) {
        if chunk.len() < 2 {
            break;
        }
        let val = |b: u8| -> u32 {
            if b == b'=' { return 0; }
            chars.iter().position(|&c| c == b).unwrap_or(0) as u32
        };
        let b0 = val(chunk[0]);
        let b1 = val(chunk[1]);
        let b2 = if chunk.len() > 2 { val(chunk[2]) } else { 0 };
        let b3 = if chunk.len() > 3 { val(chunk[3]) } else { 0 };
        let n = (b0 << 18) | (b1 << 12) | (b2 << 6) | b3;
        output.push((n >> 16) as u8);
        if chunk.len() > 2 && chunk[2] != b'=' {
            output.push((n >> 8) as u8);
        }
        if chunk.len() > 3 && chunk[3] != b'=' {
            output.push(n as u8);
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encrypt_decrypt_roundtrip() {
        let vault = CredentialVault::generate();
        let plaintext = b"super-secret-page-token-EAA123";
        let encrypted = vault.encrypt(plaintext).unwrap();
        let decrypted = vault.decrypt(&encrypted).unwrap();
        assert_eq!(plaintext.as_slice(), decrypted.as_slice());
    }

    #[test]
    fn test_encrypt_decrypt_json() {
        let vault = CredentialVault::generate();
        let creds = serde_json::json!({
            "page_token": "EAAtest123",
            "verify_token": "my_verify"
        });
        let encoded = vault.encrypt_json(&creds).unwrap();
        let decoded = vault.decrypt_json(&encoded).unwrap();
        assert_eq!(creds, decoded);
    }

    #[test]
    fn test_base64_roundtrip() {
        let data = b"hello world 1234567890";
        let encoded = base64_encode(data);
        let decoded = base64_decode(&encoded).unwrap();
        assert_eq!(data.as_slice(), decoded.as_slice());
    }

    #[test]
    fn test_different_encryptions_differ() {
        let vault = CredentialVault::generate();
        let plaintext = b"same-data";
        let enc1 = vault.encrypt(plaintext).unwrap();
        let enc2 = vault.encrypt(plaintext).unwrap();
        // Different nonces = different ciphertext
        assert_ne!(enc1, enc2);
        // But both decrypt to same plaintext
        assert_eq!(
            vault.decrypt(&enc1).unwrap(),
            vault.decrypt(&enc2).unwrap()
        );
    }
}
