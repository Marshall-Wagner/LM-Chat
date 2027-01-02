// SQLite storage layer. When the vault is enabled, the columns in `SENSITIVE`
// hold AES-256-GCM ciphertext produced by `crypto::Crypto`; otherwise plaintext, except
// for API keys, which `keychain` protects then.

use crate::cherry::{Chat, Translation};
use crate::crypto::{looks_encrypted, Crypto};
use crate::keychain;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub struct Db {
    /// For this file, and for `exchange`, which reads and adds whole chats.
    pub(crate) conn: Connection,
}

/// Not serializable, so that the API key can't end up in the window by accident.
#[derive(Debug, Clone)]
pub struct ProviderRow {
    pub id: i64,
    pub name: String,
    pub base_url: String,
    /// For `Store::dec_key` (may be empty)
    pub api_key_enc: String,
    pub kind: String, // "openai" | "ollama" | ...
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationRow {
    pub id: i64,
    pub title: String,
    /// Encrypted when the vault is on
    pub system_prompt: String,
    pub provider_id: Option<i64>,
    pub model: Option<String>,
    pub temperature: f64,
    pub created_at: i64,
    pub kind: String, // chat | agent
    /// Assistant or agent in use: a built-in name or "custom:<id>"
    pub persona: Option<String>,
    /// Folder the agent may work in
    pub folder: Option<String>,
    /// Which steps of an agent need the user's approval: ask (all of them) | auto (not the
    /// safe ones) | auto_git (not the git commands that only look either)
    pub approval: String,
    /// What an agent does with the next message: act | plan
    pub stage: String,
    /// Used for planning instead of the ones above. None until the user picks one.
    pub plan_provider_id: Option<i64>,
    pub plan_model: Option<String>,
}

/// An assistant or agent made by the user.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersonaRow {
    pub id: i64,
    pub kind: String, // chat | agent
    pub name: String,
    /// Encrypted when the vault is on
    pub system_prompt: String,
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageRow {
    pub id: i64,
    pub conversation_id: i64,
    pub role: String, // user | assistant | system | tool
    /// encrypted content (may be empty)
    pub content_enc: String,
    pub created_at: i64,
    /// Replies only: length and speed, if known.
    pub tokens: Option<i64>,
    pub tokens_per_sec: Option<f64>,
    /// Estimated cost in US dollars, if the price was known.
    pub cost: Option<f64>,
    /// "plan" if it is an agent's plan.
    pub stage: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslationRow {
    pub id: i64,
    /// Empty if the model had to detect it
    pub source_lang: String,
    pub target_lang: String,
    /// Both texts are encrypted when the vault is on
    pub source: String,
    pub result: String,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct VaultRow {
    pub enabled: bool,
    pub salt: Vec<u8>,
    pub verifier: Vec<u8>,
}

/// (table, column) pairs that are encrypted when the vault is enabled.
const SENSITIVE: [(&str, &str); 7] = [
    ("providers", "api_key_enc"),
    ("conversations", "system_prompt_enc"),
    ("messages", "content_enc"),
    ("personas", "system_prompt_enc"),
    ("translations", "source_enc"),
    ("translations", "result_enc"),
    ("secrets", "value_enc"),
];

/// The time of a new message, ?4, unless the chat ?1 has a later one from a device whose clock is fast.
const NEXT_TIME: &str = "MAX(?4, COALESCE((SELECT MAX(created_at) + 1 FROM messages WHERE conversation_id=?1), 0))";

/// Tables whose values the system protects while the vault is off.
fn has_keys(table: &str) -> bool {
    ["providers", "secrets"].contains(&table)
}

/// The time in SQL, like `now_ms`.
const NOW: &str = "CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)";

/// Chats, messages and so on have an id that is the same on all devices, and for each one that
/// is deleted the database remembers when. That is what backups and syncing go by.
fn track_changes(conn: &Connection) -> rusqlite::Result<()> {
    for table in ["conversations", "messages", "translations", "personas"] {
        conn.execute_batch(&format!(
            "UPDATE {table} SET uid = lower(hex(randomblob(16))) WHERE uid IS NULL;
             CREATE UNIQUE INDEX IF NOT EXISTS {table}_uid ON {table}(uid);
             CREATE TRIGGER IF NOT EXISTS {table}_new AFTER INSERT ON {table} WHEN new.uid IS NULL BEGIN
                 UPDATE {table} SET uid = lower(hex(randomblob(16))) WHERE id = new.id;
             END;"
        ))?;
    }
    // Later than anything this device knows about the chat, even if a clock is wrong.
    let messages = "(SELECT MAX(created_at) FROM messages WHERE conversation_id = old.id)";
    for (table, last) in [
        ("conversations", format!("MAX(old.created_at, old.edited_at, COALESCE({messages}, 0))")),
        ("translations", "MAX(old.created_at, old.edited_at)".into()),
        ("personas", "old.edited_at".into()),
    ] {
        conn.execute_batch(&format!(
            "CREATE TRIGGER IF NOT EXISTS {table}_gone BEFORE DELETE ON {table} BEGIN
                 INSERT OR REPLACE INTO deleted (uid, at) VALUES (old.uid, MAX({NOW}, {last} + 1));
             END;"
        ))?;
    }
    conn.execute_batch("CREATE INDEX IF NOT EXISTS messages_of_conversation ON messages(conversation_id, created_at)")
}

/// Messages are sorted by time since they can come from another device. Before that, their ids
/// decided, and the clock can have been wrong at times.
fn sort_times(conn: &Connection) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare("SELECT id, conversation_id, created_at FROM messages ORDER BY conversation_id, id")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<Vec<(i64, i64, i64)>, _>>()?;
    let (mut chat, mut last) = (None, 0);
    for (id, conversation_id, created_at) in rows {
        if chat != Some(conversation_id) {
            (chat, last) = (Some(conversation_id), created_at);
        } else if created_at < last {
            conn.execute("UPDATE messages SET created_at=?1 WHERE id=?2", params![last, id])?;
        }
        last = last.max(created_at);
    }
    Ok(())
}

impl Db {
    pub fn open(path: &std::path::Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut conn = Connection::open(path).map_err(|e| e.to_string())?;
        // Overwrite deleted and replaced values instead of leaving them readable
        // in unused parts of the file.
        conn.pragma_update(None, "secure_delete", true).map_err(|e| e.to_string())?;
        let is_new: bool = conn.query_row("SELECT NOT EXISTS (SELECT 1 FROM sqlite_master)", [], |r| r.get(0)).map_err(|e| e.to_string())?;
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS providers (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                base_url TEXT NOT NULL,
                api_key_enc TEXT NOT NULL DEFAULT '',
                kind TEXT NOT NULL DEFAULT 'openai'
            );
            CREATE TABLE IF NOT EXISTS conversations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL DEFAULT 'New chat',
                system_prompt_enc TEXT NOT NULL DEFAULT '',
                provider_id INTEGER,
                model TEXT,
                temperature REAL NOT NULL DEFAULT 0.7,
                created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                conversation_id INTEGER NOT NULL,
                role TEXT NOT NULL,
                content_enc TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS personas (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                kind TEXT NOT NULL,
                name TEXT NOT NULL,
                system_prompt_enc TEXT NOT NULL DEFAULT '',
                tools TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS translations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                source_lang TEXT NOT NULL,
                target_lang TEXT NOT NULL,
                source_enc TEXT NOT NULL,
                result_enc TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            -- Ids that imported chats and translations had in the other program
            CREATE TABLE IF NOT EXISTS imported (
                id TEXT PRIMARY KEY
            );
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS vault (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                enabled INTEGER NOT NULL DEFAULT 0,
                salt BLOB NOT NULL DEFAULT x'',
                verifier BLOB NOT NULL DEFAULT x''
            );
            -- The code for backups, and the keys of paired phones
            CREATE TABLE IF NOT EXISTS secrets (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE,
                value_enc TEXT NOT NULL
            );
            -- What was deleted, and when
            CREATE TABLE IF NOT EXISTS deleted (
                uid TEXT PRIMARY KEY,
                at INTEGER NOT NULL
            );
            "#,
        )
        .map_err(|e| e.to_string())?;
        // Columns added after the first version.
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let mut has_ids = true;
        for (table, column, kind) in [
            ("messages", "tokens", "INTEGER"),
            ("messages", "tokens_per_sec", "REAL"),
            ("messages", "cost", "REAL"),
            ("conversations", "kind", "TEXT NOT NULL DEFAULT 'chat'"),
            ("conversations", "persona", "TEXT"),
            ("conversations", "folder", "TEXT"),
            ("conversations", "approval", "TEXT NOT NULL DEFAULT 'ask'"),
            ("conversations", "stage", "TEXT NOT NULL DEFAULT 'act'"),
            ("conversations", "plan_provider_id", "INTEGER"),
            ("conversations", "plan_model", "TEXT"),
            ("messages", "stage", "TEXT"),
            ("conversations", "uid", "TEXT"),
            ("conversations", "edited_at", "INTEGER NOT NULL DEFAULT 0"),
            ("messages", "uid", "TEXT"),
            ("translations", "uid", "TEXT"),
            ("translations", "edited_at", "INTEGER NOT NULL DEFAULT 0"),
            ("personas", "uid", "TEXT"),
            ("personas", "edited_at", "INTEGER NOT NULL DEFAULT 0"),
        ] {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
                    params![table, column],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            if !exists {
                tx.execute(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"), [])
                    .map_err(|e| e.to_string())?;
                has_ids &= column != "uid";
            }
        }
        if !has_ids {
            sort_times(&tx).map_err(|e| e.to_string())?;
        }
        track_changes(&tx).map_err(|e| e.to_string())?;
        if is_new {
            tx.execute("INSERT INTO settings (key, value) VALUES (?1, '1')", params![crate::vault::ASK]).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(Self { conn })
    }

    // Vault

    pub fn vault_get(&self) -> Result<Option<VaultRow>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT enabled, salt, verifier FROM vault WHERE id=1")
            .map_err(|e| e.to_string())?;
        let row = stmt
            .query_map([], |r| {
                Ok(VaultRow {
                    enabled: r.get::<_, i64>(0)? != 0,
                    salt: r.get(1)?,
                    verifier: r.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?
            .next()
            .transpose()
            .map_err(|e| e.to_string())?;
        Ok(row)
    }

    /// Convert every sensitive value from the `old` key to the `new` one and
    /// update the vault row to match. None means plaintext / vault disabled; the
    /// new vault is given as (key, salt, verifier).
    ///
    /// Runs in a single transaction: after an error or crash everything is still
    /// under the old key, never a mix.
    pub fn rekey(&mut self, old: Option<&Crypto>, new: Option<(&Crypto, &[u8], &[u8])>) -> Result<(), String> {
        let sql_err = |e: rusqlite::Error| e.to_string();
        let tx = self.conn.transaction().map_err(sql_err)?;
        for (table, col) in SENSITIVE {
            let api_keys = has_keys(table);
            let rows: Vec<(i64, String)> = tx
                .prepare(&format!("SELECT id, {col} FROM {table} WHERE {col} <> ''"))
                .map_err(sql_err)?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(sql_err)?
                .collect::<Result<_, _>>()
                .map_err(sql_err)?;
            let mut update = tx.prepare(&format!("UPDATE {table} SET {col}=?1 WHERE id=?2")).map_err(sql_err)?;
            for (id, stored) in rows {
                let plain = match old {
                    Some(c) if looks_encrypted(&stored) => c.decrypt(&stored),
                    _ if api_keys => keychain::reveal(&stored),
                    _ => Ok(stored),
                };
                let plain = match plain {
                    Ok(plain) => plain,
                    // It was unreadable before. The rest can still be converted.
                    Err(e) => {
                        eprintln!("vault: {table}.{col} row {id} could not be read and was left as it is: {e}");
                        continue;
                    }
                };
                let value = match new {
                    Some((c, _, _)) => c.encrypt(&plain)?,
                    None if api_keys => keychain::protect(&plain),
                    None => plain,
                };
                update.execute(params![value, id]).map_err(sql_err)?;
            }
        }
        let (salt, verifier) = new.map_or((&[][..], &[][..]), |(_, salt, verifier)| (salt, verifier));
        tx.execute(
            "INSERT INTO vault (id, enabled, salt, verifier) VALUES (1, ?1, ?2, ?3) \
             ON CONFLICT(id) DO UPDATE SET enabled=excluded.enabled, salt=excluded.salt, verifier=excluded.verifier",
            params![new.is_some(), salt, verifier],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)
    }

    /// Rebuild the file, dropping leftovers from before `secure_delete` was on.
    pub fn vacuum(&self) -> Result<(), String> {
        self.conn.execute_batch("VACUUM").map_err(|e| e.to_string())
    }

    // Providers

    pub fn list_providers(&self) -> Result<Vec<ProviderRow>, String> {
        let mut stmt = self.conn.prepare("SELECT id, name, base_url, api_key_enc, kind FROM providers ORDER BY id").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ProviderRow {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    base_url: r.get(2)?,
                    api_key_enc: r.get(3)?,
                    kind: r.get(4)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, rusqlite::Error>>()
            .map_err(|e| e.to_string())?;
        Ok(rows)
    }

    pub fn add_provider(&self, name: &str, base_url: &str, api_key_enc: &str, kind: &str) -> Result<i64, String> {
        self.conn
            .execute(
                "INSERT INTO providers (name, base_url, api_key_enc, kind) VALUES (?1, ?2, ?3, ?4)",
                params![name, base_url, api_key_enc, kind],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_provider(&self, id: i64, name: &str, base_url: &str, api_key_enc: &str, kind: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE providers SET name=?1, base_url=?2, api_key_enc=?3, kind=?4 WHERE id=?5",
                params![name, base_url, api_key_enc, kind, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_provider(&self, id: i64) -> Result<(), String> {
        self.conn.execute("DELETE FROM providers WHERE id=?1", params![id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    // Conversations

    pub fn list_conversations(&self) -> Result<Vec<ConversationRow>, String> {
        let mut stmt = self.conn.prepare("SELECT id, title, system_prompt_enc, provider_id, model, temperature, created_at, kind, persona, folder, approval, stage, plan_provider_id, plan_model FROM conversations ORDER BY created_at DESC").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ConversationRow {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    system_prompt: r.get(2)?,
                    provider_id: r.get(3)?,
                    model: r.get(4)?,
                    temperature: r.get(5)?,
                    created_at: r.get(6)?,
                    kind: r.get(7)?,
                    persona: r.get(8)?,
                    folder: r.get(9)?,
                    approval: r.get(10)?,
                    stage: r.get(11)?,
                    plan_provider_id: r.get(12)?,
                    plan_model: r.get(13)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, rusqlite::Error>>()
            .map_err(|e| e.to_string())?;
        Ok(rows)
    }

    pub fn add_conversation(&self, title: &str, system_prompt_enc: &str, kind: &str) -> Result<i64, String> {
        let now = now_ms();
        self.conn
            .execute(
                "INSERT INTO conversations (title, system_prompt_enc, created_at, edited_at, kind) VALUES (?1, ?2, ?3, ?3, ?4)",
                params![title, system_prompt_enc, now, kind],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Changes only the fields that are given.
    pub fn patch_conversation(
        &self,
        id: i64,
        title: Option<&str>,
        system_prompt_enc: Option<&str>,
        provider_id: Option<i64>,
        model: Option<&str>,
        temperature: Option<f64>,
        persona: Option<&str>,
    ) -> Result<(), String> {
        // The server is not the same on every device, so it doesn't count as a change of the chat.
        let set = |column: &str, value: Option<&dyn rusqlite::ToSql>| match value {
            Some(value) => self
                .conn
                .execute(&format!("UPDATE conversations SET {column}=?1 WHERE id=?2 AND {column} IS NOT ?1"), params![value, id])
                .map_err(|e| e.to_string()),
            None => Ok(0),
        };
        set("provider_id", provider_id.as_ref().map(|v| v as _))?;
        let changed = set("title", title.as_ref().map(|v| v as _))?
            + set("system_prompt_enc", system_prompt_enc.as_ref().map(|v| v as _))?
            + set("model", model.as_ref().map(|v| v as _))?
            + set("persona", persona.as_ref().map(|v| v as _))?
            + set("temperature", temperature.as_ref().map(|v| v as _))?;
        if changed == 0 {
            return Ok(());
        }
        // The newest change counts when devices sync.
        self.conn
            .execute("UPDATE conversations SET edited_at=MAX(?1, edited_at + 1) WHERE id=?2", params![now_ms(), id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_folder(&self, id: i64, folder: &str) -> Result<(), String> {
        self.conn
            .execute("UPDATE conversations SET folder=?1 WHERE id=?2", params![folder, id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_approval(&self, id: i64, approval: &str) -> Result<(), String> {
        self.conn
            .execute("UPDATE conversations SET approval=?1 WHERE id=?2", params![approval, id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_stage(&self, id: i64, stage: &str) -> Result<(), String> {
        self.conn.execute("UPDATE conversations SET stage=?1 WHERE id=?2", params![stage, id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_plan_model(&self, id: i64, provider_id: i64, model: &str) -> Result<(), String> {
        self.conn
            .execute("UPDATE conversations SET plan_provider_id=?1, plan_model=?2 WHERE id=?3", params![provider_id, model, id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_conversation(&self, id: i64) -> Result<(), String> {
        // In this order, because what remembers the deletion looks at the messages.
        self.conn.execute("DELETE FROM conversations WHERE id=?1", params![id]).map_err(|e| e.to_string())?;
        self.conn.execute("DELETE FROM messages WHERE conversation_id=?1", params![id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    // Assistants and agents

    pub fn list_personas(&self) -> Result<Vec<PersonaRow>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, kind, name, system_prompt_enc, tools FROM personas ORDER BY id")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                let tools: String = r.get(4)?;
                Ok(PersonaRow {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    name: r.get(2)?,
                    system_prompt: r.get(3)?,
                    tools: tools.split(',').filter(|t| !t.is_empty()).map(String::from).collect(),
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(rows)
    }

    /// Add a persona, or replace the one with this id. Returns its id.
    pub fn save_persona(&self, id: Option<i64>, kind: &str, name: &str, system_prompt_enc: &str, tools: &[String]) -> Result<i64, String> {
        self.conn
            .execute(
                "INSERT INTO personas (id, kind, name, system_prompt_enc, tools, edited_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT(id) DO UPDATE SET name=excluded.name, system_prompt_enc=excluded.system_prompt_enc, tools=excluded.tools, \
                 edited_at=MAX(excluded.edited_at, edited_at + 1)",
                params![id, kind, name, system_prompt_enc, tools.join(","), now_ms()],
            )
            .map_err(|e| e.to_string())?;
        Ok(id.unwrap_or_else(|| self.conn.last_insert_rowid()))
    }

    pub fn delete_persona(&self, id: i64) -> Result<(), String> {
        self.conn.execute("DELETE FROM personas WHERE id=?1", params![id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    // Messages

    pub fn list_messages(&self, conversation_id: i64) -> Result<Vec<MessageRow>, String> {
        let mut stmt = self.conn.prepare("SELECT id, conversation_id, role, content_enc, created_at, tokens, tokens_per_sec, cost, stage FROM messages WHERE conversation_id=?1 ORDER BY created_at, id").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![conversation_id], |r| {
                Ok(MessageRow {
                    id: r.get(0)?,
                    conversation_id: r.get(1)?,
                    role: r.get(2)?,
                    content_enc: r.get(3)?,
                    created_at: r.get(4)?,
                    tokens: r.get(5)?,
                    tokens_per_sec: r.get(6)?,
                    cost: r.get(7)?,
                    stage: r.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, rusqlite::Error>>()
            .map_err(|e| e.to_string())?;
        Ok(rows)
    }

    pub fn add_message(&self, conversation_id: i64, role: &str, content_enc: &str) -> Result<i64, String> {
        let now = now_ms();
        self.conn
            .execute(
                &format!("INSERT INTO messages (conversation_id, role, content_enc, created_at) VALUES (?1, ?2, ?3, {NEXT_TIME})"),
                params![conversation_id, role, content_enc, now],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Does nothing if the conversation was deleted in the meantime.
    pub fn add_reply(
        &self,
        conversation_id: i64,
        content_enc: &str,
        tokens: Option<i64>,
        tokens_per_sec: Option<f64>,
        cost: Option<f64>,
        stage: Option<&str>,
    ) -> Result<(), String> {
        self.conn
            .execute(
                &format!(
                    "INSERT INTO messages (conversation_id, role, content_enc, created_at, tokens, tokens_per_sec, cost, stage) \
                     SELECT ?1, 'assistant', ?2, {NEXT_TIME}, ?3, ?5, ?6, ?7 WHERE EXISTS (SELECT 1 FROM conversations WHERE id=?1)"
                ),
                params![conversation_id, content_enc, tokens, now_ms(), tokens_per_sec, cost, stage],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // Translations

    /// Newest first.
    pub fn list_translations(&self) -> Result<Vec<TranslationRow>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, source_lang, target_lang, source_enc, result_enc, created_at FROM translations ORDER BY created_at DESC, id DESC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(TranslationRow {
                    id: r.get(0)?,
                    source_lang: r.get(1)?,
                    target_lang: r.get(2)?,
                    source: r.get(3)?,
                    result: r.get(4)?,
                    created_at: r.get(5)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(rows)
    }

    /// Returns the id and time of the new entry.
    pub fn add_translation(&self, source_lang: &str, target_lang: &str, source_enc: &str, result_enc: &str) -> Result<(i64, i64), String> {
        let now = now_ms();
        self.conn
            .execute(
                "INSERT INTO translations (source_lang, target_lang, source_enc, result_enc, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![source_lang, target_lang, source_enc, result_enc, now],
            )
            .map_err(|e| e.to_string())?;
        Ok((self.conn.last_insert_rowid(), now))
    }

    /// None deletes all of them.
    pub fn delete_translation(&self, id: Option<i64>) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM translations WHERE ?1 IS NULL OR id=?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // Import

    /// Ids of everything that was imported, also of what the user deleted since.
    pub fn imported(&self) -> Result<HashSet<String>, String> {
        let mut stmt = self.conn.prepare("SELECT id FROM imported").map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }

    /// For a restored backup, so that the same things are not imported twice.
    pub fn remember_imported(&self, ids: &[String]) -> Result<(), String> {
        let tx = self.conn.unchecked_transaction().map_err(|e| e.to_string())?;
        for id in ids {
            tx.execute("INSERT OR IGNORE INTO imported (id) VALUES (?1)", params![id]).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// Adds all of them or, after an error, none. Skips those that were imported before.
    /// Returns how many were new.
    pub fn import_chats(&mut self, chats: &[(String, Chat)], enc: impl Fn(&str) -> Result<String, String>) -> Result<usize, String> {
        let sql_err = |e: rusqlite::Error| e.to_string();
        let tx = self.conn.transaction().map_err(sql_err)?;
        let mut new = 0;
        for (id, chat) in chats {
            if tx.execute("INSERT OR IGNORE INTO imported (id) VALUES (?1)", params![id]).map_err(sql_err)? == 0 {
                continue;
            }
            new += 1;
            tx.execute("INSERT INTO conversations (title, created_at) VALUES (?1, ?2)", params![chat.title, chat.created_at]).map_err(sql_err)?;
            let conversation_id = tx.last_insert_rowid();
            let mut add = tx
                .prepare_cached("INSERT INTO messages (conversation_id, role, content_enc, created_at) VALUES (?1, ?2, ?3, ?4)")
                .map_err(sql_err)?;
            let mut time = 0;
            for m in &chat.messages {
                time = m.created_at.max(time); // they are in the right order already
                add.execute(params![conversation_id, m.role, enc(&m.text)?, time]).map_err(sql_err)?;
            }
        }
        tx.commit().map_err(sql_err)?;
        Ok(new)
    }

    /// Like `import_chats`.
    pub fn import_translations(&mut self, translations: &[Translation], enc: impl Fn(&str) -> Result<String, String>) -> Result<usize, String> {
        let sql_err = |e: rusqlite::Error| e.to_string();
        let tx = self.conn.transaction().map_err(sql_err)?;
        let mut new = 0;
        for t in translations {
            if tx.execute("INSERT OR IGNORE INTO imported (id) VALUES (?1)", params![t.id]).map_err(sql_err)? == 0 {
                continue;
            }
            new += 1;
            tx.execute(
                "INSERT INTO translations (source_lang, target_lang, source_enc, result_enc, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![t.source_lang, t.target_lang, enc(&t.source)?, enc(&t.result)?, t.created_at],
            )
            .map_err(sql_err)?;
        }
        tx.commit().map_err(sql_err)?;
        Ok(new)
    }

    /// The time now as the user's clock shows it.
    pub fn local_time(&self, format: &str) -> Result<String, String> {
        self.conn.query_row("SELECT strftime(?1, 'now', 'localtime')", [format], |r| r.get(0)).map_err(|e| e.to_string())
    }

    // Secrets

    /// Names and values, for `Store::dec_key`.
    pub fn list_secrets(&self) -> Result<Vec<(String, String)>, String> {
        let mut stmt = self.conn.prepare("SELECT name, value_enc FROM secrets ORDER BY id").map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }

    pub fn save_secret(&self, name: &str, value_enc: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO secrets (name, value_enc) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET value_enc=excluded.value_enc",
                params![name, value_enc],
            )
            .map(drop)
            .map_err(|e| e.to_string())
    }

    pub fn delete_secret(&self, name: &str) -> Result<(), String> {
        self.conn.execute("DELETE FROM secrets WHERE name=?1", params![name]).map(drop).map_err(|e| e.to_string())
    }

    // Settings

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, String> {
        let mut stmt = self.conn.prepare("SELECT value FROM settings WHERE key=?1").map_err(|e| e.to_string())?;
        let mut rows = stmt.query_map(params![key], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
        match rows.next() {
            Some(v) => Ok(Some(v.map_err(|e| e.to_string())?)),
            None => Ok(None),
        }
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![key, value],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Add to this month's estimated spending. Kept apart from the messages, so deleting
    /// a chat doesn't change it.
    pub fn add_spending(&self, cost: f64) -> Result<(), String> {
        if cost > 0.0 {
            self.conn
                .execute(
                    "INSERT INTO settings (key, value) VALUES ('spent:' || strftime('%Y-%m', 'now', 'localtime'), ?1) \
                     ON CONFLICT(key) DO UPDATE SET value = CAST(value AS REAL) + excluded.value",
                    params![cost],
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Estimated spending this month, and in total.
    pub fn spending(&self) -> Result<(f64, f64), String> {
        self.conn
            .query_row(
                "SELECT TOTAL(CASE WHEN key = 'spent:' || strftime('%Y-%m', 'now', 'localtime') THEN CAST(value AS REAL) END), \
                 TOTAL(CAST(value AS REAL)) FROM settings WHERE key LIKE 'spent:%'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| e.to_string())
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

/// Database file for tests, removed on drop. Open stores must be dropped first.
#[cfg(test)]
pub struct TempDb(std::path::PathBuf);

#[cfg(test)]
impl TempDb {
    pub fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("lmchat-test-{}-{name}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Self(path)
    }

    pub fn path(&self) -> &std::path::Path {
        &self.0
    }

    pub fn open(&self) -> Db {
        Db::open(&self.0).unwrap()
    }
}

#[cfg(test)]
impl Drop for TempDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump(db: &Db) -> (String, Vec<String>, bool) {
        (
            db.list_providers().unwrap()[0].api_key_enc.clone(),
            db.list_messages(1).unwrap().into_iter().map(|m| m.content_enc).collect(),
            db.vault_get().unwrap().is_some_and(|v| v.enabled),
        )
    }

    #[test]
    fn failed_rekey_changes_nothing() {
        let tmp = TempDb::new("rollback");
        let mut db = tmp.open();
        db.add_provider("p", "http://x", "sk-key", "openai").unwrap();
        for text in ["one", "two", "three"] {
            db.add_message(1, "user", text).unwrap();
        }
        // Fail on the last message, after the provider and two messages were converted.
        db.conn
            .execute_batch(
                "CREATE TRIGGER boom BEFORE UPDATE ON messages WHEN old.id = 3 \
                 BEGIN SELECT RAISE(ABORT, 'boom'); END",
            )
            .unwrap();
        let (a, b) = (Crypto::new([1; 32]), Crypto::new([2; 32]));

        let before = dump(&db);
        assert!(db.rekey(None, Some((&a, &[1; 16], &[1; 32]))).is_err());
        assert_eq!(dump(&db), before);

        db.conn.execute_batch("DROP TRIGGER boom").unwrap();
        db.rekey(None, Some((&a, &[1; 16], &[1; 32]))).unwrap();
        db.conn
            .execute_batch(
                "CREATE TRIGGER boom BEFORE UPDATE ON messages WHEN old.id = 3 \
                 BEGIN SELECT RAISE(ABORT, 'boom'); END",
            )
            .unwrap();
        let before = dump(&db);
        assert!(db.rekey(Some(&a), Some((&b, &[2; 16], &[2; 32]))).is_err());
        assert_eq!(dump(&db), before);
        assert_eq!(a.decrypt(&before.1[2]).unwrap(), "three");
    }

    #[test]
    fn opens_databases_from_before_reply_stats() {
        let tmp = TempDb::new("columns");
        Connection::open(tmp.path())
            .unwrap()
            .execute_batch(
                "CREATE TABLE messages (id INTEGER PRIMARY KEY AUTOINCREMENT, conversation_id INTEGER NOT NULL, \
                 role TEXT NOT NULL, content_enc TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL); \
                 INSERT INTO messages (conversation_id, role, content_enc, created_at) VALUES (1, 'assistant', 'old', 0);",
            )
            .unwrap();
        let db = tmp.open();
        db.add_reply(1, "for a deleted conversation", None, None, None, None).unwrap();
        assert_eq!(db.add_conversation("t", "", "agent"), Ok(1));
        db.set_folder(1, "C:\\work").unwrap();
        db.add_reply(1, "new", Some(42), Some(12.5), Some(0.25), Some("plan")).unwrap();
        assert_eq!(db.list_conversations().unwrap()[0].approval, "ask");
        db.set_approval(1, "auto").unwrap();
        assert_eq!((db.list_conversations().unwrap()[0].stage.as_str(), db.list_conversations().unwrap()[0].plan_model.as_deref()), ("act", None));
        db.set_stage(1, "plan").unwrap();
        db.set_plan_model(1, 7, "small").unwrap();
        let chat = &tmp.open().list_conversations().unwrap()[0];
        assert_eq!((chat.stage.as_str(), chat.plan_provider_id, chat.plan_model.as_deref()), ("plan", Some(7), Some("small")));
        assert_eq!((chat.folder.as_deref(), chat.approval.as_str()), (Some("C:\\work"), "auto"));
        let rows = tmp.open().list_messages(1).unwrap(); // opening twice must work too
        let got: Vec<_> = rows.iter().map(|m| (m.content_enc.as_str(), m.tokens, m.tokens_per_sec, m.cost)).collect();
        assert_eq!(rows.iter().map(|m| m.stage.as_deref()).collect::<Vec<_>>(), [None, Some("plan")]);
        assert_eq!(got, [("old", None, None, None), ("new", Some(42), Some(12.5), Some(0.25))]);
    }

    #[test]
    fn older_databases_get_ids_and_a_fixed_order() {
        let tmp = TempDb::new("ids");
        {
            let conn = Connection::open(tmp.path()).unwrap();
            conn.execute_batch(
                "CREATE TABLE conversations (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL DEFAULT 'New chat', \
                 system_prompt_enc TEXT NOT NULL DEFAULT '', provider_id INTEGER, model TEXT, temperature REAL NOT NULL DEFAULT 0.7, created_at INTEGER NOT NULL); \
                 CREATE TABLE messages (id INTEGER PRIMARY KEY AUTOINCREMENT, conversation_id INTEGER NOT NULL, \
                 role TEXT NOT NULL, content_enc TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL); \
                 INSERT INTO conversations (title, created_at) VALUES ('a', 5), ('b', 6); \
                 INSERT INTO messages (conversation_id, role, content_enc, created_at) VALUES \
                 (1, 'user', 'one', 100), (2, 'user', 'other', 7), (1, 'assistant', 'two', 90), (1, 'user', 'three', 95), (1, 'assistant', 'four', 110);",
            )
            .unwrap();
        }
        let texts = |db: &Db| db.list_messages(1).unwrap().into_iter().map(|m| (m.content_enc, m.created_at)).collect::<Vec<_>>();
        let uids = |db: &Db| -> Vec<String> {
            let mut stmt = db.conn.prepare("SELECT uid FROM messages UNION ALL SELECT uid FROM conversations").unwrap();
            let rows = stmt.query_map([], |r| r.get(0)).unwrap();
            rows.collect::<Result<_, _>>().unwrap()
        };
        let db = tmp.open();
        let expected = [("one".to_string(), 100), ("two".into(), 100), ("three".into(), 100), ("four".into(), 110)];
        assert_eq!(texts(&db), expected);
        let before = uids(&db);
        assert_eq!(before.iter().collect::<HashSet<_>>().len(), 7);
        drop(db);
        let db = tmp.open();
        assert_eq!((uids(&db), texts(&db)), (before, expected.into()), "they stay the same");

        // Statements of earlier versions of the app still work, and what is deleted is remembered.
        db.conn.execute("INSERT INTO conversations (title, created_at) VALUES ('c', 9)", []).unwrap();
        assert_eq!(db.conn.last_insert_rowid(), 3);
        assert_eq!(uids(&db).len(), 8);
        let gone: String = db.conn.query_row("SELECT uid FROM conversations WHERE id=1", [], |r| r.get(0)).unwrap();
        let start = now_ms();
        db.delete_conversation(1).unwrap();
        let (uid, at): (String, i64) = db.conn.query_row("SELECT uid, at FROM deleted", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(uid, gone);
        // The clock that SQLite reads on Windows only moves every 16 ms.
        assert!((start - 20..=now_ms()).contains(&at), "{at} {start}");
        assert!(texts(&db).is_empty());
    }

    #[test]
    fn only_real_changes_count_as_an_edit() {
        let tmp = TempDb::new("edits");
        let db = tmp.open();
        let id = db.add_conversation("t", "prompt", "chat").unwrap();
        let edited = || db.conn.query_row("SELECT edited_at FROM conversations", [], |r| r.get::<_, i64>(0)).unwrap();
        db.patch_conversation(id, None, None, None, Some("gemma"), Some(0.5), Some("general")).unwrap();
        let before = edited();
        db.patch_conversation(id, Some("t"), Some("prompt"), Some(4), Some("gemma"), Some(0.5), Some("general")).unwrap();
        assert_eq!(edited(), before);
        db.patch_conversation(id, Some("new"), None, None, None, None, None).unwrap();
        assert!(edited() > before);
        let row = &db.list_conversations().unwrap()[0];
        assert_eq!((row.title.as_str(), row.provider_id, row.model.as_deref(), row.system_prompt.as_str()), ("new", Some(4), Some("gemma"), "prompt"));
    }

    #[test]
    fn spending_adds_up() {
        let tmp = TempDb::new("spending");
        let db = tmp.open();
        assert_eq!(db.spending(), Ok((0.0, 0.0)));
        db.set_setting("spent:2020-01", "1.5").unwrap();
        for cost in [0.25, 0.0, 0.5] {
            db.add_spending(cost).unwrap();
        }
        assert_eq!(db.spending(), Ok((0.75, 2.25)));
    }
}
