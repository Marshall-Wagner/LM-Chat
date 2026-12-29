// Protects API keys while passphrase encryption is off, so that a copy of the database
// alone doesn't give them away. Other programs of the same user can still get at them.
//
// Windows encrypts each key for the user account (DPAPI). On Linux the keyring of the
// desktop keeps one random key, and the API keys are encrypted with that.

/// Fetch what is needed from the keyring. The system may ask the user to unlock it, so this
/// can take a while. Until it has worked, `protect` returns the text as it is.
pub fn open() {
    system::open();
}

pub fn is_protected(stored: &str) -> bool {
    stored.starts_with(system::MARK)
}

/// Returns the plain text if the system can't protect it.
pub fn protect(plain: &str) -> String {
    match system::protect(plain) {
        Some(value) => format!("{}{value}", system::MARK),
        None => plain.to_string(),
    }
}

/// Read back what `protect` returned.
pub fn reveal(stored: &str) -> Result<String, String> {
    match stored.strip_prefix(system::MARK) {
        Some(value) => system::reveal(value).ok_or_else(|| system::UNREADABLE.into()),
        None => Ok(stored.to_string()),
    }
}

#[cfg(windows)]
mod system {
    use crate::crypto::{hex, unhex};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    use zeroize::Zeroize;

    pub const MARK: &str = "dpapi:";
    pub const UNREADABLE: &str = "it was saved on another computer or by another user. Enter it again under Settings.";

    pub fn open() {}

    pub fn protect(plain: &str) -> Option<String> {
        convert(plain.as_bytes(), true).map(|bytes| hex(&bytes))
    }

    pub fn reveal(value: &str) -> Option<String> {
        String::from_utf8(convert(&unhex(value).ok()?, false)?).ok()
    }

    fn convert(bytes: &[u8], protect: bool) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB { cbData: bytes.len().try_into().ok()?, pbData: bytes.as_ptr().cast_mut() };
        let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        // SAFETY: the input is only read, and stays valid during the call. After a success the
        // output is a block of `cbData` bytes that belongs to us until it is freed.
        unsafe {
            let ok = if protect {
                CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
            } else {
                CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
            };
            if ok == 0 || output.pbData.is_null() {
                return None;
            }
            let block = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
            let result = block.to_vec();
            block.zeroize();
            LocalFree(output.pbData.cast());
            Some(result)
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use crate::crypto::{Crypto, hex, unhex};
    use rand::RngCore;
    use secret_service::blocking::SecretService;
    use secret_service::{EncryptionType, Error};
    use std::collections::HashMap;
    use std::sync::Mutex;
    use zeroize::Zeroizing;

    pub const MARK: &str = "keyring:";
    pub const UNREADABLE: &str =
        "the keyring of this system is locked or was reset. Unlock it and try again, or enter the API key again under Settings.";

    static KEY: Mutex<Option<Crypto>> = Mutex::new(None);
    /// Held while the user may be looking at a question of the system. `KEY` never is.
    static OPENING: Mutex<()> = Mutex::new(());

    pub fn open() {
        let _one_at_a_time = OPENING.lock().unwrap();
        if KEY.lock().unwrap().is_some() {
            return;
        }
        match key_from_keyring() {
            Ok(key) => *KEY.lock().unwrap() = Some(key),
            Err(e) => eprintln!("keyring: {e}"),
        }
    }

    pub fn protect(plain: &str) -> Option<String> {
        KEY.lock().unwrap().as_ref()?.encrypt(plain).ok()
    }

    pub fn reveal(value: &str) -> Option<String> {
        KEY.lock().unwrap().as_ref()?.decrypt(value).ok()
    }

    /// Makes the key the first time.
    fn key_from_keyring() -> Result<Crypto, Error> {
        let attributes = HashMap::from([("application", "com.lmchat.app"), ("use", "api-keys")]);
        let service = SecretService::connect(EncryptionType::Dh)?;
        let mut found = service.search_items(attributes.clone())?;
        let item = match found.unlocked.pop() {
            Some(item) => Some(item),
            None => found.locked.pop(),
        };
        if let Some(item) = item {
            if item.is_locked()? {
                item.unlock()?;
            }
            let saved = Zeroizing::new(item.get_secret()?);
            let key = std::str::from_utf8(&saved).ok().and_then(|text| unhex(text).ok()).and_then(|bytes| bytes.try_into().ok());
            return key.map(Crypto::new).ok_or(Error::Crypto("the saved key is damaged"));
        }

        let mut key = Zeroizing::new([0u8; 32]);
        rand::thread_rng().fill_bytes(&mut *key);
        let collection = service.get_default_collection()?;
        if collection.is_locked()? {
            collection.unlock()?;
        }
        // As text, because not every keyring copes with other data.
        let text = Zeroizing::new(hex(&*key));
        collection.create_item("LM Chat (protects the saved API keys)", attributes, text.as_bytes(), false, "text/plain")?;
        Ok(Crypto::new(*key))
    }

    /// Needs a keyring that is unlocked. See linux.yml.
    #[test]
    #[ignore]
    fn the_real_keyring() {
        let forget = || *KEY.lock().unwrap() = None;
        assert_eq!(super::protect("sk-key"), "sk-key", "nothing to protect it with yet");
        open();
        let stored = super::protect("sk-key");
        assert!(super::is_protected(&stored) && !stored.contains("sk-key"));
        forget();
        assert!(super::reveal(&stored).is_err());
        open();
        assert_eq!(super::reveal(&stored), Ok("sk-key".into()), "a restart has to find the same key");
        forget();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_stays_readable() {
        assert!(!is_protected("sk-key") && !is_protected(""));
        assert_eq!((reveal("sk-key"), reveal("")), (Ok("sk-key".into()), Ok(String::new())));
    }

    #[test]
    fn damaged_values_are_errors() {
        for value in ["", "zz", "00", "abc", "0102030405060708"] {
            assert!(reveal(&format!("{}{value}", system::MARK)).is_err(), "{value}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_protects_keys() {
        let stored = protect("sk-kéy");
        assert!(is_protected(&stored) && !stored.contains("sk-k"));
        assert_eq!(reveal(&stored), Ok("sk-kéy".into()));
        assert_ne!(protect("sk-kéy"), stored);
        let last = if stored.ends_with('0') { "1" } else { "0" };
        assert!(reveal(&format!("{}{last}", &stored[..stored.len() - 1])).is_err());
    }
}
