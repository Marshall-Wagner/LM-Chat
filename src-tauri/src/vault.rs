// The database together with the optional vault (passphrase encryption at rest).
//
// Both live behind one lock on purpose. If a passphrase change could run between
// encrypting a value and writing it, that row would end up under a key that no
// longer exists.

use crate::crypto::{self, Crypto, VaultKeys, Verified};
use crate::cherry::{Chat, Translation};
use crate::db::Db;
use crate::keychain;

/// What OWASP recommends if there is no second factor. Vaults made with a shorter one before still open.
const MIN_PASSPHRASE_LEN: usize = 15;

/// Setting: "1" in a new database, until the user has decided whether to use a passphrase
pub const ASK: &str = "ask_encryption";

/// Parts that make a passphrase longer but hardly any harder to guess.
const COMMON_WORDS: [&str; 14] = [
    "password", "passphrase", "passwort", "qwertyuiop", "qwerty", "asdfghjkl", "zxcvbnm", "letmein", "welcome", "iloveyou",
    "admin", "secret", "lmchat", "lm chat",
];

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
    pub enabled: bool,
    pub unlocked: bool,
    /// A new user still has to decide whether to use a passphrase.
    pub ask: bool,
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

    /// Like `enc`, for API keys. Without a passphrase, the system protects them.
    pub fn enc_key(&self, plain: &str) -> Result<String, String> {
        match self.key {
            Key::Off if !plain.is_empty() => Ok(keychain::protect(plain)),
            _ => self.enc(plain),
        }
    }

    /// Read back an API key stored with `enc_key`.
    pub fn dec_key(&self, stored: &str) -> Result<String, String> {
        match self.key {
            // Turning encryption on leaves a key alone if it can't be read at that time.
            Key::Off | Key::Unlocked(_) if !crypto::looks_encrypted(stored) => keychain::reveal(stored),
            _ => self.dec(stored),
        }
        .map_err(|e| format!("Could not read the saved API key: {e}"))
    }

    /// How a stored API key is protected: none (there is no key) | passphrase | system | plain
    pub fn key_protection(&self, stored: &str) -> &'static str {
        match stored {
            "" => "none",
            _ if keychain::is_protected(stored) => "system",
            _ if self.status().enabled && crypto::looks_encrypted(stored) => "passphrase",
            _ => "plain",
        }
    }

    /// Everything that was stored with `enc_key`.
    fn stored_keys(&self) -> Result<Vec<String>, String> {
        let secrets = self.db.list_secrets()?.into_iter().map(|(_, value)| value);
        Ok(self.db.list_providers()?.into_iter().map(|p| p.api_key_enc).chain(secrets).collect())
    }

    /// Whether the keyring of the system is needed to read the saved API keys.
    pub fn reads_keyring(&self) -> Result<bool, String> {
        Ok(self.stored_keys()?.iter().any(|key| keychain::is_protected(key)))
    }

    /// Whether `protect_keys` has something to do.
    pub fn has_plain_keys(&self) -> Result<bool, String> {
        Ok(matches!(self.key, Key::Off) && self.stored_keys()?.iter().any(|key| self.key_protection(key) == "plain"))
    }

    /// The code for backups, or what belongs to a paired phone. None if there is no such secret.
    pub fn secret(&self, name: &str) -> Result<Option<String>, String> {
        let found = self.db.list_secrets()?.into_iter().find(|(n, _)| n == name);
        found.map(|(_, stored)| self.dec_key(&stored).map_err(|e| e.replace("saved API key", "saved code"))).transpose()
    }

    pub fn save_secret(&self, name: &str, value: &str) -> Result<(), String> {
        self.db.save_secret(name, &self.enc_key(value)?)
    }

    /// Protect the API keys that earlier versions saved as plain text.
    pub fn protect_keys(&self) -> Result<(), String> {
        if !self.has_plain_keys()? {
            return Ok(());
        }
        let mut changed = false;
        for p in self.db.list_providers()? {
            if self.key_protection(&p.api_key_enc) != "plain" {
                continue;
            }
            let value = keychain::protect(&p.api_key_enc);
            if keychain::is_protected(&value) {
                self.db.update_provider(p.id, &p.name, &p.base_url, &value, &p.kind)?;
                changed = true;
            }
        }
        for (name, stored) in self.db.list_secrets()? {
            let value = if self.key_protection(&stored) == "plain" { keychain::protect(&stored) } else { continue };
            if keychain::is_protected(&value) {
                self.db.save_secret(&name, &value)?;
                changed = true;
            }
        }
        // The plain text may still be in unused parts of the file.
        if changed { self.db.vacuum() } else { Ok(()) }
    }

    pub fn status(&self) -> VaultStatus {
        VaultStatus {
            enabled: !matches!(self.key, Key::Off),
            unlocked: !matches!(self.key, Key::Locked),
            ask: matches!(self.key, Key::Off) && self.db.get_setting(ASK).is_ok_and(|v| v.as_deref() == Some("1")),
        }
    }

    /// The new user has decided.
    pub fn asked(&self) -> Result<(), String> {
        self.db.set_setting(ASK, "0")
    }

    /// Enable encryption and encrypt all existing data.
    pub fn setup(&mut self, passphrase: &str) -> Result<(), String> {
        check_passphrase(passphrase)?;
        if !matches!(self.key, Key::Off) {
            return Err("encryption is already enabled".into());
        }
        self.rekey(None, passphrase)?;
        self.asked()?;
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

    /// Forget the key until the passphrase is entered again.
    pub fn lock(&mut self) {
        if !matches!(self.key, Key::Off) {
            self.key = Key::Locked;
        }
    }

    pub fn change(&mut self, old: &str, new: &str) -> Result<(), String> {
        check_passphrase(new)?;
        let (keys, _) = self.verify(old)?;
        self.rekey(Some(&keys.crypto), new)?;
        self.wipe_old_data()
    }

    /// Disable encryption and store everything as plaintext again, except for API keys.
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

fn check_passphrase(passphrase: &str) -> Result<(), String> {
    if passphrase.chars().count() < MIN_PASSPHRASE_LEN {
        return Err(format!("The passphrase needs at least {MIN_PASSPHRASE_LEN} characters. Four or more random words are a good choice."));
    }
    if too_simple(passphrase) {
        return Err("This passphrase is easy to guess. Four or more random words are a good choice.".into());
    }
    Ok(())
}

/// Finds only the plainest cases, such as "aaaaaaaaaaaaaaa", "123456789012345" and "passwordpassword".
fn too_simple(passphrase: &str) -> bool {
    let mut text = passphrase.to_lowercase();
    for word in COMMON_WORDS {
        text = text.replace(word, "");
    }
    let chars: Vec<char> = text.chars().collect();
    let repeats = (1..=chars.len() / 2).any(|n| chars.iter().skip(n).zip(&chars).all(|(a, b)| a == b));
    // Neighbours in the alphabet, or the same character again, add next to nothing.
    let steps = chars.windows(2).filter(|w| (w[0] as i64 - w[1] as i64).abs() > 1).count();
    repeats || steps < 7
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
        s.db.save_secret("code", "12345 67890").unwrap();
        s
    }

    fn assert_readable(s: &Store) {
        assert_eq!(s.dec_key(&s.db.list_providers().unwrap()[0].api_key_enc).unwrap(), "sk-key");
        assert_eq!((s.secret("code"), s.secret("other")), (Ok(Some("12345 67890".into())), Ok(None)));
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
        assert!(crypto::looks_encrypted(&s.db.list_secrets().unwrap()[0].1));
        assert!(crypto::looks_encrypted(&s.db.list_personas().unwrap()[0].system_prompt));
        assert!(crypto::looks_encrypted(&s.db.list_conversations().unwrap()[0].system_prompt));
    }

    #[test]
    fn only_new_users_are_asked_and_only_once() {
        let tmp = TempDb::new("ask");
        let open = || Store::new(tmp.open()).unwrap();
        assert!(open().status().ask);
        assert!(open().status().ask, "until there is an answer");
        open().asked().unwrap();
        assert!(!open().status().ask);

        let tmp = TempDb::new("ask-encrypt");
        let mut s = Store::new(tmp.open()).unwrap();
        assert!(s.setup("too short").is_err() && s.status().ask);
        s.setup("maple canyon orbit").unwrap();
        assert!(!s.status().ask);
        s.disable("maple canyon orbit").unwrap();
        assert!(!s.status().ask);

        // Made by an earlier version
        let tmp = TempDb::new("ask-older");
        rusqlite::Connection::open(tmp.path()).unwrap().execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);").unwrap();
        assert!(!Store::new(tmp.open()).unwrap().status().ask);
    }

    #[test]
    fn full_lifecycle_keeps_data() {
        let tmp = TempDb::new("lifecycle");
        let mut s = filled(&tmp);
        s.setup("maple canyon orbit").unwrap();
        assert_all_encrypted(&s);
        assert_readable(&s);
        assert!(s.setup("another good passphrase").unwrap_err().contains("already"));
        s.lock();
        assert!(s.status().enabled && !s.status().unlocked);
        assert!(s.enc("x").is_err() && s.enc_key("x").is_err());
        assert!(s.dec(&s.db.list_messages(1).unwrap()[0].content_enc).is_err());
        assert!(s.dec_key(&s.db.list_providers().unwrap()[0].api_key_enc).is_err());
        assert_eq!(s.unlock("maple canyon orbit"), Ok(None));
        assert_readable(&s);
        drop(s);

        let mut s = Store::new(tmp.open()).unwrap();
        assert!(!s.status().unlocked);
        assert!(s.enc("x").is_err(), "must not store plaintext while locked");
        assert!(s.unlock("wrong").is_err());
        assert_eq!(s.unlock("maple canyon orbit"), Ok(None));
        assert_readable(&s);

        assert!(s.change("wrong", "velvet harbor tulip").is_err());
        s.change("maple canyon orbit", "velvet harbor tulip").unwrap();
        assert_all_encrypted(&s);
        assert_readable(&s);
        drop(s);

        let mut s = Store::new(tmp.open()).unwrap();
        assert!(s.unlock("maple canyon orbit").is_err());
        s.unlock("velvet harbor tulip").unwrap();
        s.disable("velvet harbor tulip").unwrap();
        assert!(!s.status().enabled);
        assert_readable(&s);
        assert_eq!(s.db.list_messages(1).unwrap()[0].content_enc, "plain");
        s.lock();
        assert!(s.status().unlocked, "there is nothing to lock without a passphrase");
    }

    #[test]
    fn passphrases_that_are_too_weak() {
        for weak in ["", "short", "fourteen chars", "ééééééééééééé", "aaaaaaaaaaaaaaaaaaaa", "123456789012345678", "abcdefghijklmnopqrst",
            "passwordpassword", "MyPassword12345", "qwertyuiop123456", "abc123abc123abc123", "x7!x7!x7!x7!x7!x7!"]
        {
            assert!(check_passphrase(weak).is_err(), "{weak}");
        }
        for good in ["maple canyon orbit", "correct horse battery staple", "Tr0ub4dor&3-xK9q", "грушевый компот зимой", "my password is a purple whale"] {
            assert_eq!(check_passphrase(good), Ok(()), "{good}");
        }
    }

    /// `protect` leaves the text alone if the system has no keyring, as on the test server.
    #[test]
    fn the_system_protects_api_keys_without_a_passphrase() {
        let tmp = TempDb::new("system");
        let mut s = filled(&tmp);
        assert!(s.has_plain_keys().unwrap());
        s.protect_keys().unwrap();
        let stored = |s: &Store| s.db.list_providers().unwrap()[0].api_key_enc.clone();
        let protected = keychain::is_protected(&stored(&s));
        assert_eq!(protected, cfg!(windows));
        assert_eq!((s.has_plain_keys(), s.reads_keyring()), (Ok(!protected), Ok(protected)));
        assert_eq!(s.key_protection(&stored(&s)), if protected { "system" } else { "plain" });
        assert_eq!(keychain::is_protected(&s.enc_key("sk-new").unwrap()), protected);
        assert_eq!((s.enc_key(""), s.key_protection("")), (Ok(String::new()), "none"));
        assert_readable(&s);

        s.setup("maple canyon orbit").unwrap();
        assert_all_encrypted(&s);
        assert_eq!(s.key_protection(&stored(&s)), "passphrase");
        assert_eq!((s.has_plain_keys(), s.reads_keyring()), (Ok(false), Ok(false)));
        assert_readable(&s);
        s.disable("maple canyon orbit").unwrap();
        assert_eq!(keychain::is_protected(&stored(&s)), protected);
        assert_readable(&s);
        drop(s);
        let bytes = std::fs::read(tmp.path()).unwrap();
        assert_eq!(bytes.windows(6).any(|w| w == b"sk-key"), !protected);
        assert_eq!(bytes.windows(11).any(|w| w == b"12345 67890"), !protected);
    }

    #[cfg(windows)]
    #[test]
    fn a_key_from_another_computer_is_an_error() {
        let tmp = TempDb::new("foreign");
        let mut s = filled(&tmp);
        let foreign = "dpapi:01000000d08c9ddf0115d1118c7a00c04fc297eb";
        s.db.update_provider(1, "p", "http://x", foreign, "openai").unwrap();
        let read = |s: &Store| s.dec_key(&s.db.list_providers().unwrap()[0].api_key_enc);
        assert!(read(&s).unwrap_err().contains("Enter it again"));
        s.setup("maple canyon orbit").unwrap();
        assert!(read(&s).unwrap_err().contains("Enter it again"), "it must not be used as if it were the key");
        assert!(crypto::looks_encrypted(&s.db.list_messages(1).unwrap()[0].content_enc));
    }

    #[test]
    fn unlocking_a_first_version_vault_upgrades_it() {
        let tmp = TempDb::new("legacy");
        let mut s = filled(&tmp);
        // The first version stored the raw argon2 output as the verifier.
        let salt = crypto::new_salt();
        let raw = crypto::derive_key("pass", &salt);
        let keys = VaultKeys::derive("pass", &salt);
        s.db.rekey(None, Some((&keys.crypto, &salt, raw.as_slice()))).unwrap();
        drop(s);

        let mut s = Store::new(tmp.open()).unwrap();
        assert!(s.unlock("wrong").is_err());
        assert!(s.unlock("pass").unwrap().is_some());
        assert_all_encrypted(&s);
        assert_readable(&s);
        assert!(keys.crypto.decrypt(&s.db.list_messages(1).unwrap()[0].content_enc).is_err(), "old key must be useless");
        drop(s);

        let bytes = std::fs::read(tmp.path()).unwrap();
        assert!(!bytes.windows(raw.len()).any(|w| w == raw.as_slice()), "old key material left in the file");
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
        s.setup("maple canyon orbit").unwrap();
        drop(s);
        let bytes = std::fs::read(tmp.path()).unwrap();
        assert!(!bytes.windows(9).any(|w| w == b"TOPSECRET"));
    }
}
