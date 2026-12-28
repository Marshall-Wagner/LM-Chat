// SQLite storage layer. When the vault is enabled, the columns in `SENSITIVE`
// hold AES-256-GCM ciphertext produced by `crypto::Crypto`; otherwise plaintext.

use crate::cherry::{Chat, Translation};
use crate::crypto::{looks_encrypted, Crypto};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub struct Db {
    conn: Connection,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderRow {
    pub id: i64,
    pub name: String,
    pub base_url: String,
    /// encrypted api key (may be empty)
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
    /// Which steps of an agent need the user's approval: ask (all of them) | auto (not the safe ones)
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
const SENSITIVE: [(&str, &str); 6] = [
    ("providers", "api_key_enc"),
    ("conversations", "system_prompt_enc"),
    ("messages", "content_enc"),
    ("personas", "system_prompt_enc"),
    ("translations", "source_enc"),
    ("translations", "result_enc"),
];

impl Db {
    pub fn open(path: &std::path::Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        // Overwrite deleted and replaced values instead of leaving them readable
        // in unused parts of the file.
        conn.pragma_update(None, "secure_delete", true).map_err(|e| e.to_string())?;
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
            "#,
        )
        .map_err(|e| e.to_string())?;
        // Columns added after the first version.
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
        ] {
            let exists: bool = conn
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
                    params![table, column],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            if !exists {
                conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"), [])
                    .map_err(|e| e.to_string())?;
            }
        }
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
                    Some(c) if looks_encrypted(&stored) => match c.decrypt(&stored) {
                        Ok(plain) => plain,
                        // Damaged earlier and unreadable already. Leave it alone
                        // so it can't block the rest — but say so, or the gap
                        // stays invisible.
                        Err(e) => {
                            eprintln!("vault: {table}.{col} row {id} could not be decrypted and was left as it is: {e}");
                            continue;
                        }
                    },
                    _ => stored,
                };
                let value = match new {
                    Some((c, _, _)) => c.encrypt(&plain)?,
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
                "INSERT INTO conversations (title, system_prompt_enc, created_at, kind) VALUES (?1, ?2, ?3, ?4)",
                params![title, system_prompt_enc, now, kind],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_conversation(&self, id: i64, title: &str, system_prompt_enc: &str, provider_id: Option<i64>, model: Option<&str>, temperature: f64) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE conversations SET title=?1, system_prompt_enc=?2, provider_id=?3, model=?4, temperature=?5 WHERE id=?6",
                params![title, system_prompt_enc, provider_id, model, temperature, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Update only the fields given (None = leave unchanged).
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
        if let Some(t) = title {
            self.conn
                .execute("UPDATE conversations SET title=?1 WHERE id=?2", params![t, id])
                .map_err(|e| e.to_string())?;
        }
        if let Some(sp) = system_prompt_enc {
            self.conn
                .execute("UPDATE conversations SET system_prompt_enc=?1 WHERE id=?2", params![sp, id])
                .map_err(|e| e.to_string())?;
        }
        if let Some(pid) = provider_id {
            self.conn
                .execute("UPDATE conversations SET provider_id=?1 WHERE id=?2", params![pid, id])
                .map_err(|e| e.to_string())?;
        }
        if let Some(m) = model {
            self.conn
                .execute("UPDATE conversations SET model=?1 WHERE id=?2", params![m, id])
                .map_err(|e| e.to_string())?;
        }
        if let Some(p) = persona {
            self.conn
                .execute("UPDATE conversations SET persona=?1 WHERE id=?2", params![p, id])
                .map_err(|e| e.to_string())?;
        }
        if let Some(temp) = temperature {
            self.conn
                .execute("UPDATE conversations SET temperature=?1 WHERE id=?2", params![temp, id])
                .map_err(|e| e.to_string())?;
        }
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
        self.conn.execute("DELETE FROM messages WHERE conversation_id=?1", params![id]).map_err(|e| e.to_string())?;
        self.conn.execute("DELETE FROM conversations WHERE id=?1", params![id]).map_err(|e| e.to_string())?;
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
                "INSERT INTO personas (id, kind, name, system_prompt_enc, tools) VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(id) DO UPDATE SET name=excluded.name, system_prompt_enc=excluded.system_prompt_enc, tools=excluded.tools",
                params![id, kind, name, system_prompt_enc, tools.join(",")],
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
        let mut stmt = self.conn.prepare("SELECT id, conversation_id, role, content_enc, created_at, tokens, tokens_per_sec, cost, stage FROM messages WHERE conversation_id=?1 ORDER BY id").map_err(|e| e.to_string())?;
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
                "INSERT INTO messages (conversation_id, role, content_enc, created_at) VALUES (?1, ?2, ?3, ?4)",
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
                "INSERT INTO messages (conversation_id, role, content_enc, created_at, tokens, tokens_per_sec, cost, stage) \
                 SELECT ?1, 'assistant', ?2, ?3, ?4, ?5, ?6, ?7 WHERE EXISTS (SELECT 1 FROM conversations WHERE id=?1)",
                params![conversation_id, content_enc, now_ms(), tokens, tokens_per_sec, cost, stage],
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
            for m in &chat.messages {
                add.execute(params![conversation_id, m.role, enc(&m.text)?, m.created_at]).map_err(sql_err)?;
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
