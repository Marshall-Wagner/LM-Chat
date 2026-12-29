// Reads chats and translations from Cherry Studio 2. Its database is only read, never
// changed, and Cherry Studio may be running.

use crate::images;
use rusqlite::{config::DbConfig, params, Connection, OpenFlags, Row};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::Duration;

const FILE: &str = "cherrystudio.sqlite";

/// Pictures larger than this are left out.
const MAX_PICTURE: u64 = 20 * 1024 * 1024;

const UNKNOWN_FORMAT: &str = "LM Chat can't read this data. It comes from another program, or from a version of Cherry Studio that LM Chat doesn't know.";

/// What there is to import.
#[derive(Debug, Default, PartialEq, serde::Serialize)]
pub struct Found {
    pub chats: usize,
    pub translations: usize,
    /// Chats and translations that were imported before
    pub before: usize,
    /// Chats that can't be read
    pub unreadable: usize,
}

pub struct Chat {
    pub title: String,
    pub created_at: i64,
    pub messages: Vec<Message>,
}

pub struct Message {
    pub role: &'static str, // user | assistant
    pub text: String,
    pub created_at: i64,
}

pub struct Translation {
    pub id: String,
    /// Empty if it was detected
    pub source_lang: String,
    pub target_lang: String,
    pub source: String,
    pub result: String,
    pub created_at: i64,
}

/// Where Cherry Studio keeps its database on this computer. None if there is none.
pub fn find() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    if cfg!(windows) {
        find_in(&var("USERPROFILE")?, &var("APPDATA")?)
    } else {
        let home = var("HOME")?;
        find_in(&home, &var("XDG_CONFIG_HOME").filter(|dir| dir.is_absolute()).unwrap_or_else(|| home.join(".config")))
    }
}

fn find_in(home: &Path, app_data: &Path) -> Option<PathBuf> {
    // Users can move the data folder. It is saved per copy of the program.
    let config = std::fs::read(home.join(".cherrystudio").join("boot-config.json")).unwrap_or_default();
    let config: Value = serde_json::from_slice(&config).unwrap_or_default();
    let moved = config["app.user_data_path"].as_object().into_iter().flat_map(|dirs| dirs.values()).filter_map(Value::as_str).map(PathBuf::from);
    moved
        .chain([app_data.join("CherryStudio")])
        .map(|dir| dir.join("Data").join(FILE))
        .find(|file| is_local(file) && file.is_file())
}

pub struct Cherry {
    conn: Connection,
    /// Where it keeps copies of attached files
    files: PathBuf,
}

impl Cherry {
    pub fn open(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Err("The Cherry Studio database was not found.".into());
        }
        // While Cherry Studio runs, SQLite coordinates the two programs through the -wal file.
        // Without one, opening the database the usual way would create it.
        let mut wal = path.as_os_str().to_owned();
        wal.push("-wal");
        let mode = if Path::new(&wal).exists() { "mode=ro" } else { "mode=ro&immutable=1" };
        let name = path.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/").replace('%', "%25").replace('?', "%3f").replace('#', "%23");
        let slash = if name.starts_with('/') { "" } else { "/" };
        let open = || -> rusqlite::Result<Connection> {
            let conn = Connection::open_with_flags(
                format!("file://{slash}{name}?{mode}"),
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            conn.busy_timeout(Duration::from_secs(5))?;
            conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
            // Read everything as it is now, even if Cherry Studio saves something meanwhile.
            conn.execute_batch("BEGIN; SELECT COUNT(*) FROM sqlite_schema;")?;
            Ok(conn)
        };
        let conn = open().map_err(|e| format!("Could not open the Cherry Studio database: {e}"))?;
        let files = path.parent().unwrap_or(path).join("Files");
        Ok(Self { conn, files })
    }

    /// `before` has the ids of what was imported already.
    pub fn look(&self, before: &HashSet<String>) -> Result<Found, String> {
        let mut found = Found::default();
        for id in self.chats()? {
            if before.contains(&id) {
                found.before += 1;
                continue;
            }
            match self.chat(&id, false) {
                Ok(Some(_)) => found.chats += 1,
                Ok(None) => {}
                Err(_) => found.unreadable += 1,
            }
        }
        if found.unreadable > 0 && found.chats + found.before == 0 {
            return Err(UNKNOWN_FORMAT.into());
        }
        let translations = self.translations()?;
        found.translations = translations.iter().filter(|t| !before.contains(&t.id)).count();
        found.before += translations.len() - found.translations;
        Ok(found)
    }

    /// The ids of all chats, oldest first.
    pub fn chats(&self) -> Result<Vec<String>, String> {
        self.rows("SELECT id FROM topic WHERE deleted_at IS NULL ORDER BY created_at, id", |r| r.get(0))
    }

    /// A chat as Cherry Studio shows it: of several answers to a message, only the one that
    /// is picked there. None if there is nothing in it.
    pub fn chat(&self, id: &str, pictures: bool) -> Result<Option<Chat>, String> {
        struct Node {
            parent: Option<String>,
            role: String,
            data: String,
            created_at: i64,
        }
        let (title, created_at, active): (String, i64, Option<String>) = self
            .conn
            .query_row("SELECT name, created_at, active_node_id FROM topic WHERE id=?1", params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(unknown)?;
        let mut newest = None;
        let mut nodes = HashMap::new();
        let mut stmt = self
            .conn
            .prepare("SELECT id, parent_id, role, data, created_at FROM message WHERE topic_id=?1 AND deleted_at IS NULL ORDER BY created_at, id")
            .map_err(unknown)?;
        let rows = stmt
            .query_map(params![id], |r| {
                Ok((r.get::<_, String>(0)?, Node { parent: r.get(1)?, role: r.get(2)?, data: r.get(3)?, created_at: r.get(4)? }))
            })
            .map_err(unknown)?;
        for row in rows {
            let (id, node) = row.map_err(unknown)?;
            newest = Some(id.clone());
            nodes.insert(id, node);
        }

        let mut next = active.filter(|id| nodes.contains_key(id)).or(newest);
        let mut messages = Vec::new();
        // Taking each message out of the map also ends this if they should go in a circle.
        while let Some(node) = next.and_then(|id| nodes.remove(&id)) {
            let role = match node.role.as_str() {
                "user" => Some("user"),
                "assistant" => Some("assistant"),
                "system" | "root" => None,
                _ => return Err(UNKNOWN_FORMAT.into()),
            };
            if let Some(role) = role {
                let text = self.text(&node.data, pictures)?;
                if !text.is_empty() {
                    messages.push(Message { role, text, created_at: node.created_at });
                }
            }
            next = node.parent;
        }
        messages.reverse();
        let title = Some(title.trim()).filter(|t| !t.is_empty()).unwrap_or("Imported chat").chars().take(200).collect();
        Ok((!messages.is_empty()).then_some(Chat { title, created_at, messages }))
    }

    /// Translated texts, oldest first. Translated files are left out, only their names are saved.
    pub fn translations(&self) -> Result<Vec<Translation>, String> {
        self.rows(
            "SELECT h.id, COALESCE(s.value, h.source_language, ''), COALESCE(t.value, h.target_language, ''), \
             h.source_text, h.target_text, h.created_at FROM translate_history h \
             LEFT JOIN translate_language s ON s.lang_code = h.source_language \
             LEFT JOIN translate_language t ON t.lang_code = h.target_language \
             WHERE h.kind = 'text' AND h.source_text <> '' AND h.target_text <> '' ORDER BY h.created_at, h.id",
            |r| {
                Ok(Translation {
                    id: r.get(0)?,
                    source_lang: language(r.get(1)?),
                    target_lang: language(r.get(2)?),
                    source: r.get(3)?,
                    result: r.get(4)?,
                    created_at: r.get(5)?,
                })
            },
        )
    }

    fn rows<T>(&self, sql: &str, read: impl FnMut(&Row) -> rusqlite::Result<T>) -> Result<Vec<T>, String> {
        let mut stmt = self.conn.prepare(sql).map_err(unknown)?;
        let rows = stmt.query_map([], read).map_err(unknown)?;
        rows.collect::<Result<_, _>>().map_err(unknown)
    }

    /// What a message says. Its thinking, tool calls and errors are left out. Without
    /// `pictures`, a note takes their place.
    fn text(&self, data: &str, pictures: bool) -> Result<String, String> {
        let data: Value = serde_json::from_str(data).map_err(|_| UNKNOWN_FORMAT)?;
        let parts = data["parts"].as_array().ok_or(UNKNOWN_FORMAT)?;
        let (mut texts, mut images) = (Vec::new(), Vec::new());
        for part in parts {
            let content = || part["data"]["content"].as_str().unwrap_or_default().trim().to_string();
            match part["type"].as_str().ok_or(UNKNOWN_FORMAT)? {
                "text" => texts.push(part["text"].as_str().ok_or(UNKNOWN_FORMAT)?.trim().to_string()),
                "data-code" if !content().is_empty() => {
                    texts.push(format!("```{}\n{}\n```", part["data"]["language"].as_str().unwrap_or_default(), content()));
                }
                "data-translation" | "data-compact" => texts.push(content()),
                "file" => {
                    let name = part["filename"].as_str().filter(|n| !n.is_empty()).unwrap_or("unnamed");
                    if !part["mediaType"].as_str().is_some_and(|t| t.starts_with("image/")) {
                        texts.push(format!("[File: {name}]"));
                    } else if let Some(url) = pictures.then(|| self.picture(part)).flatten() {
                        images.push(format!("![image {}]({url})", images.len() + 1));
                    } else {
                        texts.push(format!("[Picture: {name}]"));
                    }
                }
                _ => {}
            }
        }
        texts.push(images.join("\n"));
        texts.retain(|t| !t.is_empty());
        Ok(texts.join("\n\n"))
    }

    /// The data URL of an attached picture. None if it is gone or can't be shown.
    fn picture(&self, part: &Value) -> Option<String> {
        let url = part["url"].as_str().unwrap_or_default();
        if url.starts_with("data:") {
            return images::data_url(&images::bytes(url).ok()?);
        }
        let read = |path: &Path| {
            let size = is_local(path).then(|| std::fs::metadata(path).ok())??.len();
            images::data_url(&(size <= MAX_PICTURE).then(|| std::fs::read(path).ok())??)
        };
        let entry = || {
            let id = part["providerMetadata"]["cherry"]["fileEntryId"].as_str()?;
            let sql = "SELECT ext, external_path FROM file_entry WHERE id=?1";
            let (ext, external): (Option<String>, Option<String>) = self.conn.query_row(sql, params![id], |r| Ok((r.get(0)?, r.get(1)?))).ok()?;
            Some(external.map_or_else(|| self.files.join(ext.map_or_else(|| id.to_string(), |ext| format!("{id}.{ext}"))), PathBuf::from))
        };
        let saved = reqwest::Url::parse(url).ok().and_then(|url| url.to_file_path().ok());
        // The second place helps if the data folder was moved.
        saved.and_then(|path| read(&path)).or_else(|| read(&entry()?))
    }
}

/// Whether this is a full path, and on Windows one on a drive. Others could make Windows sign
/// in to another computer.
fn is_local(path: &Path) -> bool {
    let on_drive = matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)));
    path.is_absolute() && (on_drive || cfg!(not(windows)))
}

/// The two programs name one language differently.
fn language(name: String) -> String {
    if name == "Portuguese" { "Portuguese (Portugal)".into() } else { name }
}

fn unknown(e: rusqlite::Error) -> String {
    format!("{UNKNOWN_FORMAT} ({e})")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::looks_encrypted;
    use crate::db::TempDb;
    use crate::vault::Store;
    use serde_json::json;

    /// A made-up data folder of Cherry Studio, removed on drop.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> (Self, Connection) {
            // The odd characters mean something in the address SQLite gets.
            let dir = std::env::temp_dir().join(format!("lmchat-test-{}-{name} 100%25 #1", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("Files")).unwrap();
            let conn = Connection::open(dir.join(FILE)).unwrap();
            conn.execute_batch(
                "PRAGMA journal_mode=WAL;
                 CREATE TABLE topic (id TEXT PRIMARY KEY, name TEXT NOT NULL DEFAULT '', active_node_id TEXT, created_at INTEGER NOT NULL, deleted_at INTEGER);
                 CREATE TABLE message (id TEXT PRIMARY KEY, parent_id TEXT, topic_id TEXT NOT NULL, role TEXT NOT NULL, data TEXT NOT NULL, created_at INTEGER NOT NULL, deleted_at INTEGER);
                 CREATE TABLE translate_history (id TEXT PRIMARY KEY, source_text TEXT NOT NULL, target_text TEXT NOT NULL, source_language TEXT, target_language TEXT, kind TEXT NOT NULL DEFAULT 'text', created_at INTEGER NOT NULL);
                 CREATE TABLE translate_language (lang_code TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE file_entry (id TEXT PRIMARY KEY, ext TEXT, external_path TEXT);
                 INSERT INTO translate_language VALUES ('en-us', 'English'), ('pt-pt', 'Portuguese'), ('x-elf', 'Elvish');",
            )
            .unwrap();
            (Self(dir), conn)
        }

        fn open(&self) -> Cherry {
            Cherry::open(&self.0.join(FILE)).unwrap()
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = std::fs::read_dir(&self.0).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn topic(conn: &Connection, id: &str, name: &str, active: Option<&str>, created_at: i64) {
        conn.execute("INSERT INTO topic (id, name, active_node_id, created_at) VALUES (?1, ?2, ?3, ?4)", params![id, name, active, created_at]).unwrap();
        message(conn, &format!("{id}-root"), None, id, "root", json!([]), created_at);
    }

    fn message(conn: &Connection, id: &str, parent: Option<&str>, topic: &str, role: &str, parts: Value, created_at: i64) {
        conn.execute(
            "INSERT INTO message (id, parent_id, topic_id, role, data, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, parent, topic, role, json!({ "parts": parts }).to_string(), created_at],
        )
        .unwrap();
    }

    fn text(t: &str) -> Value {
        json!([{ "type": "text", "text": t }])
    }

    /// One chat with a question and an answer.
    fn small(conn: &Connection, id: &str, created_at: i64) {
        let (q, a) = (format!("{id}-q"), format!("{id}-a"));
        topic(conn, id, &format!("Chat {id}"), Some(&a), created_at);
        message(conn, &q, Some(&format!("{id}-root")), id, "user", text("question"), created_at + 1);
        message(conn, &a, Some(&q), id, "assistant", text("answer"), created_at + 2);
    }

    fn said(chat: &Chat) -> Vec<(&str, &str)> {
        chat.messages.iter().map(|m| (m.role, m.text.as_str())).collect()
    }

    #[test]
    fn follows_the_shown_branch() {
        let (folder, conn) = Folder::new("branch");
        topic(&conn, "t", "  Trip  ", Some("a2"), 100);
        message(&conn, "q", Some("t-root"), "t", "user", text("Where to?"), 101);
        message(&conn, "a1", Some("q"), "t", "assistant", text("Rome"), 102);
        message(&conn, "a2", Some("q"), "t", "assistant", text("Oslo"), 103);
        message(&conn, "later", Some("a1"), "t", "user", text("not shown"), 104);
        let chat = folder.open().chat("t", true).unwrap().unwrap();
        assert_eq!((chat.title.as_str(), chat.created_at), ("Trip", 100));
        assert_eq!(said(&chat), [("user", "Where to?"), ("assistant", "Oslo")]);
        assert_eq!(chat.messages[1].created_at, 103);

        // Without a usable position it takes the newest message, and going in a circle must end.
        conn.execute_batch("UPDATE topic SET active_node_id='gone', name=' '; UPDATE message SET parent_id='later' WHERE id='q'").unwrap();
        let chat = folder.open().chat("t", true).unwrap().unwrap();
        assert_eq!(chat.title, "Imported chat");
        assert_eq!(said(&chat), [("user", "Where to?"), ("assistant", "Rome"), ("user", "not shown")]);
    }

    #[test]
    fn keeps_what_was_said() {
        let (folder, conn) = Folder::new("parts");
        let png = |name: &str| {
            let path = folder.0.join("Files").join(name);
            image::DynamicImage::new_rgb8(2, 2).save(&path).unwrap();
            path
        };
        let attached = reqwest::Url::from_file_path(png("a b.png")).unwrap().to_string();
        png("moved.png");
        std::fs::write(folder.0.join("Files").join("fake.png"), "not a picture").unwrap();
        let fake = reqwest::Url::from_file_path(folder.0.join("Files").join("fake.png")).unwrap().to_string();
        conn.execute("INSERT INTO file_entry (id, ext) VALUES ('moved', 'png')", []).unwrap();
        let picture = |url: &str| json!({ "type": "file", "mediaType": "image/png", "url": url, "filename": "p.png" });
        let mut moved = picture("file:///Q:/old/moved.png");
        moved["providerMetadata"] = json!({ "cherry": { "fileEntryId": "moved" } });

        topic(&conn, "t", "Parts", Some("a"), 1);
        let asked = json!([
            { "type": "text", "text": "Look" }, picture(&attached), moved, picture(&fake), picture("file://server/share/x.png"),
            { "type": "file", "mediaType": "application/pdf", "url": "file:///Q:/x.pdf", "filename": "x.pdf" },
        ]);
        message(&conn, "q", Some("t-root"), "t", "user", asked, 2);
        let answered = json!([
            { "type": "reasoning", "text": "secret thoughts" }, { "type": "step-start" }, { "type": "text", "text": "One" },
            { "type": "tool-search", "input": {} }, { "type": "data-code", "data": { "content": "x = 1", "language": "python" } },
            { "type": "data-translation", "data": { "content": "Uno", "targetLanguage": "es-es" } },
        ]);
        message(&conn, "a", Some("q"), "t", "assistant", answered, 3);
        message(&conn, "failed", Some("a"), "t", "assistant", json!([{ "type": "data-error", "data": { "message": "429" } }]), 4);
        conn.execute("UPDATE topic SET active_node_id='failed'", []).unwrap();

        let chat = folder.open().chat("t", true).unwrap().unwrap();
        assert_eq!(chat.messages.len(), 2);
        let (words, urls) = images::split(&chat.messages[0].text);
        assert_eq!(words, "Look\n\n[Picture: p.png]\n\n[Picture: p.png]\n\n[File: x.pdf]");
        assert_eq!(urls.len(), 2);
        assert!(urls.iter().all(|url| images::decode(url).unwrap().width() == 2));
        assert_eq!(chat.messages[1].text, "One\n\n```python\nx = 1\n```\n\nUno");
    }

    #[test]
    fn reads_only() {
        let (folder, conn) = Folder::new("readonly");
        small(&conn, "one", 1);
        // In use: what was saved last is still in the -wal file.
        let before = std::fs::read(folder.0.join(FILE)).unwrap();
        let cherry = folder.open();
        assert_eq!(cherry.chats().unwrap(), ["one"]);
        assert!(cherry.conn.execute("DELETE FROM topic", []).is_err());
        small(&conn, "two", 2);
        assert_eq!(cherry.chats().unwrap(), ["one"], "must not change halfway");
        drop(cherry);
        assert_eq!(folder.open().chats().unwrap(), ["one", "two"]);
        assert_eq!(std::fs::read(folder.0.join(FILE)).unwrap(), before);

        // Not in use: no files may appear next to it.
        drop(conn);
        assert_eq!(folder.names(), ["Files", FILE]);
        let before = std::fs::read(folder.0.join(FILE)).unwrap();
        let cherry = folder.open();
        assert_eq!(cherry.chats().unwrap(), ["one", "two"]);
        assert_eq!(folder.names(), ["Files", FILE]);
        drop(cherry);
        assert_eq!(folder.names(), ["Files", FILE]);
        assert_eq!(std::fs::read(folder.0.join(FILE)).unwrap(), before);
    }

    #[test]
    fn imports_once_and_encrypted() {
        let (folder, conn) = Folder::new("import");
        small(&conn, "one", 1000);
        small(&conn, "two", 2000);
        topic(&conn, "empty", "Empty", None, 3000);
        small(&conn, "deleted", 4000);
        conn.execute("UPDATE topic SET deleted_at=1 WHERE id='deleted'", []).unwrap();
        conn.execute_batch(
            "INSERT INTO translate_history VALUES ('a', 'hello', 'olá', 'en-us', 'pt-pt', 'text', 10), ('b', 'hi', 'mae', NULL, 'x-elf', 'text', 20),
             ('c', 'a.pdf', 'b.pdf', 'en-us', 'pt-pt', 'file', 30), ('d', 'x', 'y', NULL, NULL, 'text', 5)",
        )
        .unwrap();
        let tmp = TempDb::new("cherry");
        let mut store = Store::new(tmp.open()).unwrap();
        store.setup("maple canyon orbit").unwrap();
        store.db.add_translation("", "English", "own", "own").unwrap();
        let import = |store: &mut Store| {
            let cherry = folder.open();
            let found = cherry.look(&store.db.imported().unwrap()).unwrap();
            let chats: Vec<_> = cherry.chats().unwrap().into_iter().filter_map(|id| Some((id.clone(), cherry.chat(&id, true).unwrap()?))).collect();
            (found, store.import_chats(&chats).unwrap(), store.import_translations(&cherry.translations().unwrap()).unwrap())
        };
        assert_eq!(import(&mut store), (Found { chats: 2, translations: 3, before: 0, unreadable: 0 }, 2, 3));

        let chats = store.db.list_conversations().unwrap();
        assert_eq!(chats.iter().map(|c| (c.title.as_str(), c.created_at, c.kind.as_str())).collect::<Vec<_>>(), [("Chat two", 2000, "chat"), ("Chat one", 1000, "chat")]);
        let rows = store.db.list_messages(chats[0].id).unwrap();
        assert!(rows.iter().all(|m| looks_encrypted(&m.content_enc)));
        assert_eq!(rows.iter().map(|m| (m.role.as_str(), store.dec(&m.content_enc).unwrap(), m.created_at)).collect::<Vec<_>>(), [
            ("user", "question".into(), 2001),
            ("assistant", "answer".into(), 2002)
        ]);
        let rows = store.db.list_translations().unwrap();
        let rows = &rows[1..]; // without our own, which is newer
        assert!(rows.iter().all(|t| looks_encrypted(&t.source) && looks_encrypted(&t.result)));
        let got: Vec<_> = rows.iter().map(|t| (t.source_lang.as_str(), t.target_lang.as_str(), store.dec(&t.source).unwrap(), t.created_at)).collect();
        assert_eq!(got, [("", "Elvish", "hi".into(), 20), ("English", "Portuguese (Portugal)", "hello".into(), 10), ("", "", "x".into(), 5)]);

        // Again: only what is new, and nothing comes back that the user deleted.
        store.db.delete_conversation(chats[0].id).unwrap();
        small(&conn, "three", 5000);
        assert_eq!(import(&mut store), (Found { chats: 1, translations: 0, before: 5, unreadable: 0 }, 1, 0));
        assert_eq!(store.db.list_conversations().unwrap().len(), 2);
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        let (folder, conn) = Folder::new("unknown");
        let nothing = HashSet::new();
        small(&conn, "good", 1);
        small(&conn, "odd", 2);
        conn.execute("UPDATE message SET data='{\"blocks\":[]}' WHERE id='odd-a'", []).unwrap();
        assert_eq!(folder.open().look(&nothing), Ok(Found { chats: 1, unreadable: 1, ..Default::default() }));
        conn.execute("UPDATE message SET data='{\"blocks\":[]}'", []).unwrap();
        assert_eq!(folder.open().look(&nothing), Err(UNKNOWN_FORMAT.into()));
        conn.execute_batch("ALTER TABLE message RENAME COLUMN data TO content").unwrap();
        assert!(folder.open().look(&nothing).unwrap_err().starts_with(UNKNOWN_FORMAT));
        conn.execute_batch("DROP TABLE topic").unwrap();
        assert!(folder.open().look(&nothing).unwrap_err().starts_with(UNKNOWN_FORMAT));

        let other = folder.0.join("other.sqlite");
        std::fs::write(&other, "this is no database, just some text that is long enough").unwrap();
        assert!(Cherry::open(&other).is_err_and(|e| e.contains("Could not open")));
        assert!(Cherry::open(&folder.0.join("missing")).is_err_and(|e| e.contains("not found")));
    }

    #[test]
    fn finds_the_data_folder() {
        let dir = std::env::temp_dir().join(format!("lmchat-test-{}-find", std::process::id()));
        let database = |name: &str| dir.join(name).join("Data").join(FILE);
        assert_eq!(find_in(&dir, &dir), None);
        for name in ["CherryStudio", "Moved"] {
            std::fs::create_dir_all(database(name).parent().unwrap()).unwrap();
            std::fs::write(database(name), "").unwrap();
        }
        assert_eq!(find_in(&dir, &dir), Some(database("CherryStudio")));
        std::fs::create_dir_all(dir.join(".cherrystudio")).unwrap();
        let mut found = Vec::new();
        for moved in [dir.join("Moved"), dir.join("Gone")] {
            let config = json!({ "app.user_data_path": { "C:\\Cherry Studio.exe": moved } });
            std::fs::write(dir.join(".cherrystudio").join("boot-config.json"), config.to_string()).unwrap();
            found.push(find_in(&dir, &dir));
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, [Some(database("Moved")), Some(database("CherryStudio"))]);
    }

    #[test]
    fn only_reads_pictures_on_this_computer() {
        if cfg!(not(windows)) {
            for (path, ok) in [("/home/a/a.png", true), ("a.png", false), ("C:\\a.png", false), ("\\\\server\\share\\a.png", false)] {
                assert_eq!(is_local(Path::new(path)), ok, "{path}");
            }
            return;
        }
        for (path, ok) in [("C:\\a.png", true), ("\\\\server\\share\\a.png", false), ("\\\\?\\UNC\\server\\a.png", false), ("a.png", false), ("C:a.png", false), ("\\a.png", false)] {
            assert_eq!(is_local(Path::new(path)), ok, "{path}");
        }
    }
}
