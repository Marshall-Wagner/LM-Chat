// Syncs servers with the Android app.
//
// They have no ids. Two are the same if their addresses lead to the same place. One that is
// missing on the other device is added there. After that, its name and API key follow when they
// change, but deleting it only counts on one device. API keys are only synced if the user has
// turned that on here. The Android app follows the same rules, in Servers.kt.

use crate::exchange::{place, with_version, Counts, Record};
use crate::vault::Store;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::net::Ipv4Addr;

/// Setting: "1" if API keys are synced as well
pub const SYNC_KEYS: &str = "sync_keys";

/// What a phone said about a server the last time, to notice what was changed there. None
/// stands for nothing so far.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Heard {
    name: Option<String>,
    /// Not the key itself, only what is needed to compare it
    key: Option<String>,
}

/// Every server that was here or came from the phone, by the place where it is. One that is
/// in this list but not here anymore was deleted here.
pub type Known = BTreeMap<String, Heard>;

/// The servers during one sync with a phone
pub struct Servers {
    pub known: Known,
    pub with_keys: bool,
    /// Addresses of this computer, which a phone uses instead of localhost
    own: Vec<Ipv4Addr>,
}

fn fingerprint(key: &str) -> String {
    crate::crypto::hex(&Sha256::digest(key)[..16])
}

/// Whether an address has a name and password in it
fn has_password(address: &str) -> bool {
    reqwest::Url::parse(address.trim()).is_ok_and(|url| !url.username().is_empty() || url.password().is_some())
}

impl Servers {
    pub fn new(store: &Store, mut known: Known, own: Vec<Ipv4Addr>) -> Result<Self, String> {
        for p in store.db.list_providers()? {
            if let Some(place) = place(&p.base_url, &own) {
                known.entry(place).or_default();
            }
        }
        let with_keys = store.db.get_setting(SYNC_KEYS)?.as_deref() == Some("1");
        Ok(Self { known, with_keys, own })
    }

    /// All servers, for the phone. It finds out on its own what is new.
    pub fn records(&self, store: &Store) -> Result<Vec<Record>, String> {
        let mut places = HashSet::new();
        let mut records = Vec::new();
        for p in store.db.list_providers()? {
            let is_new = place(&p.base_url, &self.own).is_some_and(|place| places.insert(place));
            if !is_new || !self.with_keys && has_password(&p.base_url) {
                continue;
            }
            // One that can't be read is left out. The user is told when it is used.
            let key = self.with_keys.then(|| store.dec_key(&p.api_key_enc).ok()).flatten().filter(|key| !key.is_empty());
            records.push(Record::Server { name: p.name, address: p.base_url, kind: p.kind, key });
        }
        Ok(records)
    }

    /// Add or change a server of the phone. In a sync, localhost always is this computer.
    pub fn take(&mut self, store: &Store, name: &str, address: &str, kind: &str, key: Option<&str>) -> Result<Counts, String> {
        let Some(place_here) = place(address, &self.own) else { return Ok(Counts::default()) };
        let key = key.filter(|key| self.with_keys && !key.is_empty());
        let print = key.map(fingerprint);

        let last = self.known.get(&place_here).cloned();
        let heard = self.known.entry(place_here.clone()).or_default();
        heard.name = Some(name.into());
        heard.key = print.clone().or(heard.key.take());

        let local = store.db.list_providers()?.into_iter().find(|p| place(&p.base_url, &self.own).as_ref() == Some(&place_here));
        let Some(p) = local else {
            if last.is_some() {
                return Ok(Counts::default()); // It was deleted here.
            }
            store.db.add_provider(name, &self.address_here(address), &store.enc_key(key.unwrap_or_default())?, kind)?;
            return Ok(Counts { servers: 1, ..Counts::default() });
        };
        let last = last.unwrap_or_default();
        let new_name = last.name.is_some_and(|last| last != name) && p.name != name;
        let new_key = key.filter(|key| match &last.key {
            None => p.api_key_enc.is_empty(),
            last => *last != print && store.dec_key(&p.api_key_enc).ok().as_deref() != Some(*key),
        });
        if !new_name && new_key.is_none() {
            return Ok(Counts::default());
        }
        let stored = new_key.map_or(Ok(p.api_key_enc), |key| store.enc_key(key))?;
        store.db.update_provider(p.id, if new_name { name } else { &p.name }, &p.base_url, &stored, &p.kind)?;
        Ok(Counts { servers: 1, ..Counts::default() })
    }

    /// A server on this computer is at localhost, which stays right when the network changes.
    fn address_here(&self, address: &str) -> String {
        let address = with_version(address);
        let Ok(mut url) = reqwest::Url::parse(&address) else { return address };
        let is_own = url.host_str().is_some_and(|host| self.own.iter().any(|ip| ip.to_string() == host));
        if is_own && url.set_host(Some("localhost")).is_ok() { url.to_string() } else { address }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::TempDb;

    const PC: &str = "192.168.1.5";

    struct Computer {
        store: Store,
        known: Known,
    }

    impl Computer {
        fn new(tmp: &TempDb) -> Self {
            Self { store: Store::new(tmp.open()).unwrap(), known: Known::new() }
        }

        fn add(&self, name: &str, address: &str, key: &str) -> i64 {
            self.store.db.add_provider(name, address, &self.store.enc_key(key).unwrap(), "lm-studio").unwrap()
        }

        /// One sync with a phone that has these servers. Returns what was new.
        fn sync(&mut self, sent: &[(&str, &str, &str)]) -> usize {
            let mut servers = Servers::new(&self.store, self.known.clone(), vec![PC.parse().unwrap()]).unwrap();
            let mut new = 0;
            for (name, address, key) in sent {
                new += servers.take(&self.store, name, address, "openai-compatible", Some(key)).unwrap().servers;
            }
            self.known = servers.known;
            new
        }

        fn all(&self) -> Vec<(String, String, String)> {
            let key = |stored: &str| self.store.dec_key(stored).unwrap();
            self.store.db.list_providers().unwrap().into_iter().map(|p| (p.name, p.base_url, key(&p.api_key_enc))).collect()
        }

        fn sent(&self) -> Vec<Record> {
            Servers::new(&self.store, Known::new(), vec![PC.parse().unwrap()]).unwrap().records(&self.store).unwrap()
        }
    }

    fn row(name: &str, address: &str, key: &str) -> (String, String, String) {
        (name.into(), address.into(), key.into())
    }

    #[test]
    fn adds_what_is_missing_once() {
        let tmp = TempDb::new("servers-add");
        let mut pc = Computer::new(&tmp);
        pc.add("LM Studio", "http://localhost:1234/v1", "");
        let phone = [
            ("My PC", "http://192.168.1.5:1234", ""),          // the same one
            ("Ollama", "http://localhost:11434", ""),          // on this computer as well
            ("vLLM", "http://192.168.1.5:8000", ""),           // and this one
            ("Other PC", "http://192.168.1.20:1234", ""),      // looks like the first one, but is another computer
            ("Online", "https://api.example.com/v1/", "sk-1"), // its key is not wanted
            ("Odd", "file:///etc/passwd", ""),
        ];
        assert_eq!(pc.sync(&phone), 4);
        let expected = [
            row("LM Studio", "http://localhost:1234/v1", ""),
            row("Ollama", "http://localhost:11434/v1", ""),
            row("vLLM", "http://localhost:8000/v1", ""),
            row("Other PC", "http://192.168.1.20:1234/v1", ""),
            row("Online", "https://api.example.com/v1/", ""),
        ];
        assert_eq!(pc.all(), expected);
        assert_eq!(pc.sync(&phone), 0, "nothing is left to do");

        // One that is deleted here stays away, whether it came from the phone or not.
        pc.store.db.delete_provider(1).unwrap();
        pc.store.db.delete_provider(2).unwrap();
        assert_eq!(pc.sync(&phone), 0);
        assert_eq!(pc.all(), expected[2..]);
        // After pairing again, it is like the first time.
        pc.known.clear();
        assert_eq!(pc.sync(&phone), 2);
    }

    #[test]
    fn follows_changes_of_the_phone() {
        let tmp = TempDb::new("servers-change");
        let mut pc = Computer::new(&tmp);
        pc.store.db.set_setting(SYNC_KEYS, "1").unwrap();
        pc.add("Work", "https://work.example/v1", "sk-pc");
        pc.add("Home", "https://home.example/v1", "");
        const WORK: &str = "https://work.example";
        const HOME: &str = "https://home.example";
        assert_eq!(pc.sync(&[("Job", WORK, "sk-phone"), ("House", HOME, "sk-home")]), 1, "a missing key is added, nothing else changes");
        assert_eq!(pc.all(), [row("Work", "https://work.example/v1", "sk-pc"), row("Home", "https://home.example/v1", "sk-home")]);

        assert_eq!(pc.sync(&[("Office", WORK, "sk-new"), ("House", HOME, "sk-home")]), 1);
        assert_eq!(pc.all()[0], row("Office", "https://work.example/v1", "sk-new"));
        assert_eq!(pc.sync(&[("Office", WORK, "sk-new"), ("House", HOME, "sk-home")]), 0);

        // Without keys, the last one is still remembered.
        pc.store.db.set_setting(SYNC_KEYS, "0").unwrap();
        assert_eq!(pc.sync(&[("Office", WORK, "sk-3"), ("House", HOME, "")]), 0);
        pc.store.db.set_setting(SYNC_KEYS, "1").unwrap();
        pc.store.db.update_provider(1, "Mine", "https://work.example/v1", &pc.store.enc_key("sk-mine").unwrap(), "x").unwrap();
        assert_eq!(pc.sync(&[("Office", WORK, "sk-new")]), 0, "what was changed here stays");
        assert_eq!(pc.all()[0], row("Mine", "https://work.example/v1", "sk-mine"));
    }

    #[test]
    fn keys_are_only_sent_if_the_user_wants_that() {
        let tmp = TempDb::new("servers-send");
        let mut pc = Computer::new(&tmp);
        pc.add("LM Studio", "http://localhost:1234/v1", "");
        pc.add("Online", "https://api.example.com/v1", "sk-1");
        pc.add("Online again", "https://api.example.com", "sk-2");
        pc.add("Proxy", "https://me:pass@proxy.example/v1", "");
        let server = |name: &str, address: &str, key: Option<&str>| Record::Server {
            name: name.into(),
            address: address.into(),
            kind: "lm-studio".into(),
            key: key.map(String::from),
        };
        let mut expected = vec![server("LM Studio", "http://localhost:1234/v1", None), server("Online", "https://api.example.com/v1", None)];
        assert_eq!(pc.sent(), expected);
        pc.store.db.set_setting(SYNC_KEYS, "1").unwrap();
        pc.store.setup("maple canyon orbit").unwrap();
        expected[1] = server("Online", "https://api.example.com/v1", Some("sk-1"));
        expected.push(server("Proxy", "https://me:pass@proxy.example/v1", None));
        assert_eq!(pc.sent(), expected);

        // What is remembered doesn't contain the keys.
        pc.sync(&[("Online", "https://api.example.com/v1", "sk-1"), ("New", "https://new.example", "sk-new")]);
        assert_eq!(pc.all().last(), Some(&row("New", "https://new.example/v1", "sk-new")));
        assert!(!serde_json::to_string(&pc.known).unwrap().contains("sk-"));
    }
}
