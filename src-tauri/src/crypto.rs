// Passphrase encryption for stored values.
//
// The passphrase is stretched with argon2id, then HKDF splits the 32-byte output
// into two independent values:
//   * verifier       -> stored on disk to check the passphrase on unlock
//   * encryption key -> only ever in memory, used for AES-256-GCM row values
//
// The raw argon2 output must never be stored, because the encryption key can be
// derived from it. The first version did store it as the verifier; see
// `Verified::Legacy`.
//
// Ciphertext format on disk: "hex(nonce):hex(ciphertext)".

use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use argon2::Argon2;
use hkdf::Hkdf;
use rand::{Rng, RngCore};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const SALT_LEN: usize = 16;
const M_COST: u32 = 19 * 1024; // KiB
const T_COST: u32 = 2;
const PARALLELISM: u32 = 1;

/// Stretch a passphrase into the raw argon2id output (32 bytes).
pub fn derive_key(passphrase: &str, salt: &[u8]) -> Zeroizing<[u8; 32]> {
    let argon2 = Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        argon2::Params::new(M_COST, T_COST, PARALLELISM, Some(32)).expect("valid params"),
    );
    let mut out = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(passphrase.as_bytes(), salt, &mut *out)
        .expect("argon2 hashing failed");
    out
}

/// Make a key for one purpose out of a secret.
pub fn expand(raw: &[u8], info: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(None, raw).expand(info, &mut out).expect("hkdf expand failed");
    out
}

const KEY_INFO: &[u8] = b"lmchat-encryption-key-v1";
const VERIFIER_INFO: &[u8] = b"lmchat-verifier-v2";
const BACKUP_INFO: &[u8] = b"lmchat-backup-key-v1";

/// Everything derived from a passphrase and salt.
pub struct VaultKeys {
    pub crypto: Crypto,
    /// Safe to store: reveals neither the passphrase nor the encryption key.
    pub verifier: [u8; 32],
    raw: Zeroizing<[u8; 32]>,
}

#[derive(Debug, PartialEq)]
pub enum Verified {
    Current,
    /// Right passphrase, but the vault stores the raw argon2 output, so anyone
    /// with the file can decrypt it. Must be re-encrypted under a new salt.
    Legacy,
}

impl VaultKeys {
    pub fn derive(passphrase: &str, salt: &[u8]) -> Self {
        let raw = derive_key(passphrase, salt);
        Self { crypto: Crypto::new(expand(&*raw, KEY_INFO)), verifier: expand(&*raw, VERIFIER_INFO), raw }
    }

    /// Constant-time check against the stored verifier. None = wrong passphrase.
    pub fn check(&self, stored: &[u8]) -> Option<Verified> {
        if self.verifier.as_slice().ct_eq(stored).into() {
            Some(Verified::Current)
        } else if self.raw.as_slice().ct_eq(stored).into() {
            Some(Verified::Legacy)
        } else {
            None
        }
    }
}

pub fn new_salt() -> [u8; SALT_LEN] {
    let mut s = [0u8; SALT_LEN];
    rand::thread_rng().fill_bytes(&mut s);
    s
}

/// A new code for backups: 30 digits, about as hard to guess as a 100-bit key.
pub fn new_code() -> String {
    let mut rng = rand::thread_rng();
    (0..CODE_LEN).map(|_| char::from(b'0' + rng.gen_range(0..10))).collect()
}

pub const CODE_LEN: usize = 30;

/// The key for one backup file. Every file has its own salt and so its own key.
pub fn backup_key(code: &str, salt: &[u8]) -> Crypto {
    Crypto::new(expand(&*derive_key(code, salt), BACKUP_INFO))
}

/// The key is wiped from memory when this is dropped.
pub struct Crypto {
    key: Zeroizing<[u8; 32]>,
}

impl Crypto {
    pub fn new(key: [u8; 32]) -> Self {
        Self { key: Zeroizing::new(key) }
    }

    fn cipher(&self) -> Aes256Gcm {
        Aes256Gcm::new((&*self.key).into())
    }

    /// Returns "hex(nonce):hex(ciphertext)".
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

    /// Encrypt one block of a file whose key is used for nothing else. Its number is the nonce,
    /// so blocks can't change places, and the last one is marked, so none can be missing.
    pub fn seal(&self, number: u64, last: bool, block: &[u8]) -> Result<Vec<u8>, String> {
        self.cipher().encrypt(&block_nonce(number, last), block).map_err(|e| e.to_string())
    }

    /// None if it was changed or the key is wrong.
    pub fn unseal(&self, number: u64, last: bool, block: &[u8]) -> Option<Vec<u8>> {
        self.cipher().decrypt(&block_nonce(number, last), block).ok()
    }
}

fn block_nonce(number: u64, last: bool) -> Nonce<aes_gcm::aead::consts::U12> {
    let mut nonce = [0u8; NONCE_LEN];
    nonce[3] = last.into();
    nonce[4..].copy_from_slice(&number.to_be_bytes());
    nonce.into()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/// Whether a stored value has the shape `encrypt` produces. Ordinary text that
/// happens to contain a colon does not.
pub fn looks_encrypted(s: &str) -> bool {
    let is_hex = |s: &str| s.len() % 2 == 0 && s.bytes().all(|b| b.is_ascii_hexdigit());
    s.split_once(':')
        .is_some_and(|(n, c)| n.len() == NONCE_LEN * 2 && c.len() >= TAG_LEN * 2 && is_hex(n) && is_hex(c))
}

pub fn unhex(s: &str) -> Result<Vec<u8>, String> {
    // Slicing below is by byte, so non-ASCII text would panic.
    if s.len() % 2 != 0 || !s.is_ascii() {
        return Err("not a hex string".into());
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
    fn check_passphrase() {
        let salt = new_salt();
        let keys = VaultKeys::derive("correct horse", &salt);
        assert_eq!(keys.check(&keys.verifier), Some(Verified::Current));
        assert_eq!(keys.check(derive_key("correct horse", &salt).as_slice()), Some(Verified::Legacy));
        assert_eq!(VaultKeys::derive("wrong horse", &salt).check(&keys.verifier), None);
        assert_eq!(keys.check(&[]), None);
    }

    #[test]
    fn stored_verifier_does_not_give_the_key() {
        let keys = VaultKeys::derive("correct horse", &new_salt());
        let ct = keys.crypto.encrypt("secret").unwrap();
        assert!(Crypto::new(keys.verifier).decrypt(&ct).is_err());
        assert!(Crypto::new(expand(&keys.verifier, KEY_INFO)).decrypt(&ct).is_err());
    }

    #[test]
    fn ordinary_text_is_not_ciphertext() {
        let c = Crypto::new([7u8; 32]);
        assert!(looks_encrypted(&c.encrypt("x").unwrap()));
        for text in ["", "note: hi", "你好: hi", "I\u{2019}d try this: one", "ab:cd", "12:30"] {
            assert!(!looks_encrypted(text), "{text}");
            assert!(c.decrypt(text).is_err(), "{text}");
        }
    }
}
