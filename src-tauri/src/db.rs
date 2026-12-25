// SQLite storage layer. Sensitive fields (api_key, message content) are stored
// as AES-256-GCM ciphertext produced by `crypto::Crypto`.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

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
    /// encrypted system prompt (may be empty)
    pub system_prompt_enc: String,
    pub provider_id: Option<i64>,
    pub model: Option<String>,
    pub temperature: f64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageRow {
    pub id: i64,
    pub conversation_id: i64,
    pub role: String, // user | assistant | system | tool
    /// encrypted content (may be empty)
    pub content_enc: String,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct VaultRow {
    pub enabled: bool,
    pub salt: Vec<u8>,
    pub verifier: Vec<u8>,
}

/// Decrypt a stored value if it looks like ciphertext; otherwise return as-is.
fn decrypt_or_plain(crypto: &crate::crypto::Crypto, val: &str) -> String {
    if val.is_empty() || !val.contains(':') {
        return val.to_string();
    }
    crypto.decrypt(val).unwrap_or_else(|_| val.to_string())
}

impl Db {
    pub fn open(path: &std::path::Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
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
        Ok(Self { conn })
    }

    // ---- vault (optional encryption at rest) ----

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

    pub fn vault_set(&self, enabled: bool, salt: &[u8], verifier: &[u8]) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO vault (id, enabled, salt, verifier) VALUES (1, ?1, ?2, ?3) \
                 ON CONFLICT(id) DO UPDATE SET enabled=excluded.enabled, salt=excluded.salt, verifier=excluded.verifier",
                params![enabled as i64, salt, verifier],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Re-encrypt every sensitive value with `crypto` (used when enabling or
    /// changing the passphrase). Values are decrypted first; anything that is
    /// already plaintext (no ':' separator) is kept as-is.
    pub fn reencrypt_all(&self, crypto: &crate::crypto::Crypto) -> Result<(), String> {
        // providers.api_key_enc
        {
            let mut stmt = self
                .conn
                .prepare("SELECT id, api_key_enc FROM providers")
                .map_err(|e| e.to_string())?;
            let rows: Vec<(i64, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            for (id, val) in rows {
                let plain = decrypt_or_plain(crypto, &val);
                let new_val = if plain.is_empty() { String::new() } else { crypto.encrypt(&plain)? };
                self.conn
                    .execute("UPDATE providers SET api_key_enc=?1 WHERE id=?2", params![new_val, id])
                    .map_err(|e| e.to_string())?;
            }
        }

        // conversations.system_prompt_enc
        {
            let mut stmt = self
                .conn
                .prepare("SELECT id, system_prompt_enc FROM conversations")
                .map_err(|e| e.to_string())?;
            let rows: Vec<(i64, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            for (id, val) in rows {
                let plain = decrypt_or_plain(crypto, &val);
                let new_val = if plain.is_empty() { String::new() } else { crypto.encrypt(&plain)? };
                self.conn
                    .execute("UPDATE conversations SET system_prompt_enc=?1 WHERE id=?2", params![new_val, id])
                    .map_err(|e| e.to_string())?;
            }
        }

        // messages.content_enc
        {
            let mut stmt = self
                .conn
                .prepare("SELECT id, content_enc FROM messages")
                .map_err(|e| e.to_string())?;
            let rows: Vec<(i64, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            for (id, val) in rows {
                let plain = decrypt_or_plain(crypto, &val);
                let new_val = if plain.is_empty() { String::new() } else { crypto.encrypt(&plain)? };
                self.conn
                    .execute("UPDATE messages SET content_enc=?1 WHERE id=?2", params![new_val, id])
                    .map_err(|e| e.to_string())?;
            }
        }

        Ok(())
    }

    /// Decrypt every sensitive value back to plaintext (used when disabling).
    pub fn decrypt_all(&self, crypto: &crate::crypto::Crypto) -> Result<(), String> {
        let tables = [
            ("providers", "api_key_enc"),
            ("conversations", "system_prompt_enc"),
            ("messages", "content_enc"),
        ];
        for (table, col) in tables {
            let sql = format!("SELECT id, {} FROM {}", col, table);
            let mut stmt = self.conn.prepare(&sql).map_err(|e| e.to_string())?;
            let rows: Vec<(i64, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            for (id, val) in rows {
                let plain = decrypt_or_plain(crypto, &val);
                self.conn
                    .execute(&format!("UPDATE {} SET {}=?1 WHERE id=?2", table, col), params![plain, id])
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    // ---- providers ----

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

    // ---- conversations ----

    pub fn list_conversations(&self) -> Result<Vec<ConversationRow>, String> {
        let mut stmt = self.conn.prepare("SELECT id, title, system_prompt_enc, provider_id, model, temperature, created_at FROM conversations ORDER BY created_at DESC").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ConversationRow {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    system_prompt_enc: r.get(2)?,
                    provider_id: r.get(3)?,
                    model: r.get(4)?,
                    temperature: r.get(5)?,
                    created_at: r.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, rusqlite::Error>>()
            .map_err(|e| e.to_string())?;
        Ok(rows)
    }

    pub fn add_conversation(&self, title: &str, system_prompt_enc: &str) -> Result<i64, String> {
        let now = now_ms();
        self.conn
            .execute(
                "INSERT INTO conversations (title, system_prompt_enc, created_at) VALUES (?1, ?2, ?3)",
                params![title, system_prompt_enc, now],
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
        if let Some(temp) = temperature {
            self.conn
                .execute("UPDATE conversations SET temperature=?1 WHERE id=?2", params![temp, id])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn delete_conversation(&self, id: i64) -> Result<(), String> {
        self.conn.execute("DELETE FROM messages WHERE conversation_id=?1", params![id]).map_err(|e| e.to_string())?;
        self.conn.execute("DELETE FROM conversations WHERE id=?1", params![id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    // ---- messages ----

    pub fn list_messages(&self, conversation_id: i64) -> Result<Vec<MessageRow>, String> {
        let mut stmt = self.conn.prepare("SELECT id, conversation_id, role, content_enc, created_at FROM messages WHERE conversation_id=?1 ORDER BY id").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![conversation_id], |r| {
                Ok(MessageRow {
                    id: r.get(0)?,
                    conversation_id: r.get(1)?,
                    role: r.get(2)?,
                    content_enc: r.get(3)?,
                    created_at: r.get(4)?,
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

    // ---- settings (fallback chain etc.) ----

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
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}