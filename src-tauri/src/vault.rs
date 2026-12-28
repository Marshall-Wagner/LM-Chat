// The database together with the optional vault (passphrase encryption at rest).
//
// Both live behind one lock on purpose. If a passphrase change could run between
// encrypting a value and writing it, that row would end up under a key that no
// longer exists.

use crate::crypto::{self, Crypto, VaultKeys, Verified};
use crate::cherry::{Chat, Translation};
use crate::db::Db;

const MIN_PASSPHRASE_LEN: usize = 8;

enum Key {
    /// Encryption is not enabled; values are stored as plaintext.
    Off,
    /// Encryption is enabled but the passphrase has not been entered yet.
    Locked,
    Unlocked(Crypto),
}

impl Key {
    fn enc(&self, plain: &str) -> Result<String, String> {
        match self {
            _ if plain.is_empty() => Ok(String::new()),
            Key::Off => Ok(plain.to_string()),
            Key::Locked => Err("the vault is locked".into()),
            Key::Unlocked(c) => c.encrypt(plain),
        }
    }
}

pub struct Store {
    pub db: Db,
    key: Key,
}

#[derive(serde::Serialize)]
pub struct VaultStatus {
    enabled: bool,
    unlocked: bool,
}

impl Store {
    pub fn new(db: Db) -> Result<Self, String> {
        let enabled = db.vault_get()?.is_some_and(|v| v.enabled);
        Ok(Self { db, key: if enabled { Key::Locked } else { Key::Off } })
    }

    /// Prepare a sensitive value for storage. Fails rather than ever falling
    /// back to plaintext while encryption is enabled.
    pub fn enc(&self, plain: &str) -> Result<String, String> {
        self.key.enc(plain)
    }

    /// Add chats from another program, given with their ids there. Returns how many were new.
    pub fn import_chats(&mut self, chats: &[(String, Chat)]) -> Result<usize, String> {
        self.db.import_chats(chats, |text| self.key.enc(text))
    }

    pub fn import_translations(&mut self, translations: &[Translation]) -> Result<usize, String> {
        self.db.import_translations(translations, |text| self.key.enc(text))
    }

    /// Read back a value stored with `enc`.
    pub fn dec(&self, stored: &str) -> Result<String, String> {
        match &self.key {
            _ if stored.is_empty() => Ok(String::new()),
            Key::Off => Ok(stored.to_string()),
            Key::Locked => Err("the vault is locked".into()),
            Key::Unlocked(c) if crypto::looks_encrypted(stored) => c.decrypt(stored),
            // Older versions could leave the odd plaintext row behind.
            Key::Unlocked(_) => Ok(stored.to_string()),
        }
    }

    pub fn status(&self) -> VaultStatus {
        VaultStatus {
            enabled: !matches!(self.key, Key::Off),
            unlocked: !matches!(self.key, Key::Locked),
        }
    }

    /// Enable encryption and encrypt all existing data.
    pub fn setup(&mut self, passphrase: &str) -> Result<(), String> {
        check_length(passphrase)?;
        if !matches!(self.key, Key::Off) {
            return Err("encryption is already enabled".into());
        }
        self.rekey(None, passphrase)?;
        self.wipe_old_data()
    }

    /// Unlock with the passphrase. Vaults from the first version, whose key could
    /// be read from the database file, are re-encrypted here. Returns a notice
    /// for the user when that happened.
    pub fn unlock(&mut self, passphrase: &str) -> Result<Option<String>, String> {
        let (keys, verified) = self.verify(passphrase)?;
        if verified == Verified::Current {
            self.key = Key::Unlocked(keys.crypto);
            return Ok(None);
        }
        if let Err(e) = self.rekey(Some(&keys.crypto), passphrase) {
            // Nothing was changed, so the old key still opens everything.
            self.key = Key::Unlocked(keys.crypto);
            return Ok(Some(format!("Could not upgrade your encryption; it will be retried at the next unlock: {e}")));
        }
        Ok(Some(match self.wipe_old_data() {
            Ok(()) => "Your encryption was upgraded to fix a security flaw. Copies of the database made before \
                       now can still be read without your passphrase, so delete any you don't need."
                .into(),
            Err(e) => e,
        }))
    }

    pub fn change(&mut self, old: &str, new: &str) -> Result<(), String> {
        check_length(new)?;
        let (keys, _) = self.verify(old)?;
        self.rekey(Some(&keys.crypto), new)?;
        self.wipe_old_data()
    }

    /// Disable encryption and store everything as plaintext again.
    pub fn disable(&mut self, passphrase: &str) -> Result<(), String> {
        let (keys, _) = self.verify(passphrase)?;
        self.db.rekey(Some(&keys.crypto), None)?;
        self.key = Key::Off;
        Ok(())
    }

    fn verify(&self, passphrase: &str) -> Result<(VaultKeys, Verified), String> {
        let vault = self.db.vault_get()?.filter(|v| v.enabled).ok_or("encryption is not enabled")?;
        let keys = VaultKeys::derive(passphrase, &vault.salt);
        let verified = keys.check(&vault.verifier).ok_or("wrong passphrase")?;
        Ok((keys, verified))
    }

    /// Move all data to a fresh key for `passphrase` and start using it.
    fn rekey(&mut self, old: Option<&Crypto>, passphrase: &str) -> Result<(), String> {
        let salt = crypto::new_salt();
        let keys = VaultKeys::derive(passphrase, &salt);
        self.db.rekey(old, Some((&keys.crypto, &salt, &keys.verifier)))?;
        self.key = Key::Unlocked(keys.crypto);
        Ok(())
    }

    fn wipe_old_data(&self) -> Result<(), String> {
        self.db
            .vacuum()
            .map_err(|e| format!("Encryption is on, but old data could not be wiped from the database file: {e}"))
    }
}

fn check_length(passphrase: &str) -> Result<(), String> {
    if passphrase.len() < MIN_PASSPHRASE_LEN {
        return Err(format!("Passphrase must be at least {MIN_PASSPHRASE_LEN} characters"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::TempDb;

    /// Texts that used to crash or confuse the "is this encrypted?" check.
    const TEXTS: [&str; 5] = ["plain", "你好: hi", "I\u{2019}d try this: one", "ab:cd", "😀 : ok"];

    fn filled(tmp: &TempDb) -> Store {
        let s = Store::new(tmp.open()).unwrap();
        s.db.add_provider("p", "http://x", "sk-key", "openai").unwrap();
        s.db.save_persona(None, "agent", "Editor", "persona prompt", &["crop_image".into(), "flip_image".into()]).unwrap();
        s.db.add_conversation("chat", "chat prompt", "chat").unwrap();
        for t in TEXTS {
            s.db.add_message(1, "user", t).unwrap();
        }
        s.db.add_translation("", "English", "hola", "hello").unwrap();
        s
    }

    fn assert_readable(s: &Store) {
        assert_eq!(s.dec(&s.db.list_providers().unwrap()[0].api_key_enc).unwrap(), "sk-key");
        let persona = &s.db.list_personas().unwrap()[0];
        assert_eq!((s.dec(&persona.system_prompt).unwrap().as_str(), persona.tools.len()), ("persona prompt", 2));
        assert_eq!(s.dec(&s.db.list_conversations().unwrap()[0].system_prompt).unwrap(), "chat prompt");
        let texts: Vec<String> =
            s.db.list_messages(1).unwrap().iter().map(|m| s.dec(&m.content_enc).unwrap()).collect();
        assert_eq!(texts, TEXTS);
        let t = &s.db.list_translations().unwrap()[0];
        assert_eq!((s.dec(&t.source).unwrap(), s.dec(&t.result).unwrap()), ("hola".into(), "hello".into()));
    }

    fn assert_all_encrypted(s: &Store) {
        assert!(s.db.list_translations().unwrap().iter().all(|t| crypto::looks_encrypted(&t.source) && crypto::looks_encrypted(&t.result)));
        assert!(s.db.list_messages(1).unwrap().iter().all(|m| crypto::looks_encrypted(&m.content_enc)));
        assert!(crypto::looks_encrypted(&s.db.list_providers().unwrap()[0].api_key_enc));
        assert!(crypto::looks_encrypted(&s.db.list_personas().unwrap()[0].system_prompt));
        assert!(crypto::looks_encrypted(&s.db.list_conversations().unwrap()[0].system_prompt));
    }

    #[test]
    fn full_lifecycle_keeps_data() {
        let tmp = TempDb::new("lifecycle");
        let mut s = filled(&tmp);
        s.setup("first passphrase").unwrap();
        assert_all_encrypted(&s);
        assert_readable(&s);
        assert!(s.setup("again").is_err());
        drop(s);

        let mut s = Store::new(tmp.open()).unwrap();
        assert!(!s.status().unlocked);
        assert!(s.enc("x").is_err(), "must not store plaintext while locked");
        assert!(s.unlock("wrong").is_err());
        assert_eq!(s.unlock("first passphrase"), Ok(None));
        assert_readable(&s);

        assert!(s.change("wrong", "second passphrase").is_err());
        s.change("first passphrase", "second passphrase").unwrap();
        assert_all_encrypted(&s);
        assert_readable(&s);
        drop(s);

        let mut s = Store::new(tmp.open()).unwrap();
        assert!(s.unlock("first passphrase").is_err());
        s.unlock("second passphrase").unwrap();
        s.disable("second passphrase").unwrap();
        assert!(!s.status().enabled);
        assert_readable(&s);
        assert_eq!(s.db.list_messages(1).unwrap()[0].content_enc, "plain");
    }

    #[test]
    fn unlocking_a_first_version_vault_upgrades_it() {
        let tmp = TempDb::new("legacy");
        let mut s = filled(&tmp);
        // The first version stored the raw argon2 output as the verifier.
        let salt = crypto::new_salt();
        let raw = crypto::derive_key("pass", &salt);
        let keys = VaultKeys::derive("pass", &salt);
        s.db.rekey(None, Some((&keys.crypto, &salt, &raw))).unwrap();
        drop(s);

        let mut s = Store::new(tmp.open()).unwrap();
        assert!(s.unlock("wrong").is_err());
        assert!(s.unlock("pass").unwrap().is_some());
        assert_all_encrypted(&s);
        assert_readable(&s);
        assert!(keys.crypto.decrypt(&s.db.list_messages(1).unwrap()[0].content_enc).is_err(), "old key must be useless");
        drop(s);

        let bytes = std::fs::read(tmp.path()).unwrap();
        assert!(!bytes.windows(raw.len()).any(|w| w == raw), "old key material left in the file");
        let mut s = Store::new(tmp.open()).unwrap();
        assert_eq!(s.unlock("pass"), Ok(None));
        assert_readable(&s);
    }

    #[test]
    fn no_plaintext_left_in_file_after_setup() {
        let tmp = TempDb::new("residue");
        let mut s = Store::new(tmp.open()).unwrap();
        for i in 0..300 {
            s.db.add_message(1, "user", &format!("TOPSECRET-{i} {}", "x".repeat(200))).unwrap();
        }
        s.setup("passphrase").unwrap();
        drop(s);
        let bytes = std::fs::read(tmp.path()).unwrap();
        assert!(!bytes.windows(9).any(|w| w == b"TOPSECRET"));
    }
}
