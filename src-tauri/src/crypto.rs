// Optional passphrase-based encryption at rest.
//
// When the vault is enabled, a user passphrase is stretched with argon2id
// (pure software — no DPAPI dependency). The 32-byte argon2 output serves two
// purposes:
//   * verifier hash  -> stored on disk to check the passphrase on unlock
//   * encryption key -> HKDF(argon2_output) used for AES-256-GCM row values
//
// Ciphertext format on disk: "hex(nonce):hex(ciphertext)".

use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use argon2::Argon2;
use hkdf::Hkdf;
use rand::RngCore;
use sha2::Sha256;
use subtle::ConstantTimeEq;

const NONCE_LEN: usize = 12;
const SALT_LEN: usize = 16;
// Argon2id parameters (~19 MiB, fast enough for interactive unlock).
const M_COST: u32 = 19 * 1024; // 19456 KiB
const T_COST: u32 = 2;
const PARALLELISM: u32 = 1;

/// Stretch a passphrase into the raw argon2id output (32 bytes).
pub fn derive_key(passphrase: &str, salt: &[u8]) -> [u8; 32] {
    let argon2 = Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        argon2::Params::new(M_COST, T_COST, PARALLELISM, Some(32)).expect("valid params"),
    );
    let mut out = [0u8; 32];
    argon2
        .hash_password_into(passphrase.as_bytes(), salt, &mut out)
        .expect("argon2 hashing failed");
    out
}

/// Derive the AES-256 key from the argon2 output via HKDF-SHA256.
pub fn encrypt_key_from_argon2(raw: &[u8; 32]) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(None, raw);
    let mut key = [0u8; 32];
    hk.expand(b"lmchat-encryption-key-v1", &mut key)
        .expect("hkdf expand failed");
    key
}

/// Convert a byte slice to a fixed-size array (for aes-gcm KeyInit).
fn to_array<const N: usize>(bytes: &[u8]) -> [u8; N] {
    bytes.try_into().expect("array length mismatch")
}

/// Generate a fresh random salt for the vault.
pub fn new_salt() -> [u8; SALT_LEN] {
    let mut s = [0u8; SALT_LEN];
    rand::thread_rng().fill_bytes(&mut s);
    s
}

/// Constant-time check of a passphrase against a stored verifier hash.
pub fn verify(passphrase: &str, salt: &[u8], stored_verifier: &[u8]) -> bool {
    let raw = derive_key(passphrase, salt);
    raw.as_slice().ct_eq(stored_verifier).into()
}

/// AES-256-GCM encryptor bound to a 32-byte key.
pub struct Crypto {
    key: [u8; 32],
}

impl Crypto {
    pub fn new(key: [u8; 32]) -> Self {
        Self { key }
    }

    fn cipher(&self) -> Aes256Gcm {
        let key_array = to_array::<32>(&self.key);
        Aes256Gcm::new((&key_array).into())
    }

    /// Encrypt `plaintext` → "hex(nonce):hex(ciphertext)".
    pub fn encrypt(&self, plaintext: &str) -> Result<String, String> {
        let mut nonce_bytes = [0u8; NONCE_LEN];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::try_from(&nonce_bytes[..]).map_err(|e| e.to_string())?;
        let ct = self
            .cipher()
            .encrypt(&nonce, plaintext.as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(format!("{}:{}", hex(&nonce_bytes), hex(&ct)))
    }

    pub fn decrypt(&self, packed: &str) -> Result<String, String> {
        let (n, c) = packed.split_once(':').ok_or("bad ciphertext format")?;
        let nonce_bytes = unhex(n)?;
        let ct = unhex(c)?;
        if nonce_bytes.len() != NONCE_LEN {
            return Err("bad nonce length".into());
        }
        let nonce = Nonce::try_from(&nonce_bytes[..]).map_err(|e| e.to_string())?;
        let pt = self
            .cipher()
            .decrypt(&nonce, ct.as_ref())
            .map_err(|e| e.to_string())?;
        String::from_utf8(pt).map_err(|e| e.to_string())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn unhex(s: &str) -> Result<Vec<u8>, String> {
    if s.len() % 2 != 0 {
        return Err("odd hex length".into());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|e| e.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_encrypt_decrypt() {
        let c = Crypto::new([7u8; 32]);
        let ct = c.encrypt("hello world").unwrap();
        assert_eq!(c.decrypt(&ct).unwrap(), "hello world");
    }

    #[test]
    fn verify_passphrase() {
        let salt = new_salt();
        let raw = derive_key("correct horse", &salt);
        assert!(verify("correct horse", &salt, &raw));
        assert!(!verify("wrong horse", &salt, &raw));
    }
}