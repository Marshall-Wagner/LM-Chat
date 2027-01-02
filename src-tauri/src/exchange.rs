// What backups and syncing have in common: chats, translations and so on as a list of
// records, and how they are added to what is there already.
//
// Everything has an id (uid) that is the same on all devices. Merging the same record twice
// changes nothing. If two devices changed the same thing, the later change counts, and a
// deletion counts unless something was added to the chat after it. The Android app follows
// the same rules, in Exchange.kt.

use crate::db::now_ms;
use crate::prices;
use crate::vault::Store;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::Ipv4Addr;
use std::sync::Mutex;

/// Goes up when older versions could no longer read the records.
pub const VERSION: u32 = 1;

/// A message with several large pictures stays far below this.
const MAX_RECORD: u32 = 256 * 1024 * 1024;

/// Messages of a chat are saved in parts of about this size, to not need too much memory.
const PART: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Record {
    /// The first one in a backup
    Head { version: u32, app: String, device: String, created_at: i64 },
    Server {
        name: String,
        address: String,
        kind: String,
        /// Its API key. Never in a backup, and only between devices if the user wants that.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
    },
    Persona(Persona),
    /// Its messages follow.
    Chat(Chat),
    Message(Message),
    Translation(Translation),
    /// Ids of what was imported from Cherry Studio
    Imported { ids: Vec<String> },
    // Only between devices
    Hello { version: u32, device: String, pairs: bool },
    Paired { id: String, key: String, device: String },
    Manifest(Manifest),
    Report { counts: Counts },
    Failed { message: String },
    Done,
    /// From a newer version, which makes sure that it is not essential
    #[serde(other)]
    Unknown,
}

/// An assistant, agent or command made by the user
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Persona {
    pub uid: String,
    pub kind: String,
    pub name: String,
    pub prompt: String,
    #[serde(default)]
    pub tools: Vec<String>,
    pub edited_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chat {
    pub uid: String,
    pub kind: String, // chat | agent
    pub title: String,
    #[serde(default)]
    pub prompt: String,
    /// The name of a built-in one or "custom:<uid>"
    #[serde(default)]
    pub persona: Option<String>,
    /// Address of the server
    #[serde(default)]
    pub server: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    pub temperature: f64,
    #[serde(default)]
    pub folder: Option<String>,
    pub created_at: i64,
    /// Last change of the title or the settings
    pub edited_at: i64,
    /// Last change or message
    pub active_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub uid: String,
    pub role: String,
    /// Pictures are in here as markdown with a data URL.
    pub text: String,
    pub created_at: i64,
    #[serde(default)]
    pub tokens: Option<i64>,
    #[serde(default)]
    pub speed: Option<f64>,
    #[serde(default)]
    pub cost: Option<f64>,
    #[serde(default)]
    pub stage: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Translation {
    pub uid: String,
    /// Empty if the model had to detect it
    pub from: String,
    pub to: String,
    pub source: String,
    pub result: String,
    pub created_at: i64,
    #[serde(default)]
    pub edited_at: i64,
}

/// What a device has, so that the other one only sends what is missing. Agents stay on the computer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub chats: Vec<ChatState>,
    pub translations: Vec<String>,
    pub personas: Vec<(String, i64)>,
    pub deleted: Vec<(String, i64)>,
    /// The phone may send its API keys as well.
    #[serde(default)]
    pub keys: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatState {
    pub uid: String,
    pub edited_at: i64,
    pub messages: Vec<String>,
}

/// What was new
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counts {
    pub chats: usize,
    pub messages: usize,
    pub translations: usize,
    pub personas: usize,
    pub servers: usize,
    /// Chats, translations and assistants that were deleted
    pub deleted: usize,
    /// Messages and the like that could not be decrypted
    pub unreadable: usize,
}

impl Counts {
    pub fn add(&mut self, other: Counts) {
        self.chats += other.chats;
        self.messages += other.messages;
        self.translations += other.translations;
        self.personas += other.personas;
        self.servers += other.servers;
        self.deleted += other.deleted;
        self.unreadable += other.unreadable;
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum From {
    /// The user wants things back, also what was deleted since.
    Backup,
    Device,
}

pub fn write_record(out: &mut impl Write, record: &Record) -> Result<(), String> {
    let json = serde_json::to_vec(record).map_err(|e| e.to_string())?;
    let length = u32::try_from(json.len()).ok().filter(|n| *n <= MAX_RECORD).ok_or("a message is too large")?;
    out.write_all(&length.to_be_bytes()).and_then(|()| out.write_all(&json)).map_err(|e| e.to_string())
}

/// None at the end.
pub fn read_record(input: &mut impl Read) -> Result<Option<Record>, String> {
    const DAMAGED: &str = "The data could not be read.";
    let mut head = Vec::with_capacity(4);
    input.take(4).read_to_end(&mut head).map_err(|e| e.to_string())?;
    if head.is_empty() {
        return Ok(None);
    }
    let length = u32::from_be_bytes(head.try_into().map_err(|_| DAMAGED)?);
    if length > MAX_RECORD {
        return Err(DAMAGED.into());
    }
    let mut json = Vec::new();
    input.take(length.into()).read_to_end(&mut json).map_err(|e| e.to_string())?;
    if json.len() != length as usize {
        return Err(DAMAGED.into());
    }
    serde_json::from_slice(&json).map(Some).map_err(|_| DAMAGED.into())
}

fn sql(e: rusqlite::Error) -> String {
    e.to_string()
}

/// The last change of a chat or the last message in it
const ACTIVE_AT: &str =
    "MAX(c.created_at, c.edited_at, COALESCE((SELECT MAX(created_at) FROM messages WHERE conversation_id = c.id), 0))";

fn is_uid(uid: &str) -> bool {
    uid.len() == 32 && uid.bytes().all(|b| b.is_ascii_hexdigit())
}

fn deleted_at(conn: &Connection, uid: &str) -> Result<Option<i64>, String> {
    conn.query_row("SELECT at FROM deleted WHERE uid=?1", [uid], |r| r.get(0)).optional().map_err(sql)
}

/// The host of an address, and everything else that counts: scheme, port and path. The "/v1" at
/// the end is optional on the phone.
fn parts(address: &str) -> Option<(String, String)> {
    let url = reqwest::Url::parse(address.trim()).ok().filter(|url| ["http", "https"].contains(&url.scheme()))?;
    let path = url.path().trim_end_matches('/');
    let path = path.strip_suffix("/v1").unwrap_or(path);
    Some((url.host_str()?.to_lowercase(), format!("{}:{}{path}", url.scheme(), url.port_or_known_default()?)))
}

fn is_this_device(host: &str) -> bool {
    host == "localhost" || host.starts_with("127.") || host == "[::1]"
}

/// Where an address leads to, as a text to compare. `own` are the addresses of this computer.
pub fn place(address: &str, own: &[Ipv4Addr]) -> Option<String> {
    let (host, rest) = parts(address)?;
    let is_here = is_this_device(&host) || own.iter().any(|ip| ip.to_string() == host);
    Some(format!("{} {rest}", if is_here { "localhost" } else { &host }))
}

/// Whether two addresses could lead to the same server. The computer calls itself localhost,
/// which a phone can't.
fn same_server(a: &str, b: &str) -> bool {
    let (Some((host_a, rest_a)), Some((host_b, rest_b))) = (parts(a), parts(b)) else { return false };
    let this = is_this_device;
    rest_a == rest_b && (host_a == host_b || (this(&host_a) || this(&host_b)) && prices::is_local(&host_a) && prices::is_local(&host_b))
}

/// The phone finds out on its own where the interface of a server is.
pub fn with_version(address: &str) -> String {
    let address = address.trim();
    let is_bare = reqwest::Url::parse(address).is_ok_and(|url| url.path() == "/");
    if is_bare { format!("{}/v1", address.trim_end_matches('/')) } else { address.to_string() }
}

impl Store {
    fn must_be_open(&self) -> Result<(), String> {
        if self.status().unlocked { Ok(()) } else { Err("LM Chat is locked.".into()) }
    }

    // Reading

    /// Ids of all chats, oldest first.
    fn chat_ids(&self) -> Result<Vec<i64>, String> {
        let mut stmt = self.db.conn.prepare("SELECT id FROM conversations ORDER BY created_at, id").map_err(sql)?;
        let rows = stmt.query_map([], |r| r.get(0)).map_err(sql)?;
        rows.collect::<Result<_, _>>().map_err(sql)
    }

    /// A chat with its messages, except for those in `skip`. None if it is gone. Also returns
    /// how many messages could not be decrypted.
    fn chat_records(&self, id: i64, skip: &HashSet<&str>) -> Result<Option<(Chat, Vec<Message>, usize)>, String> {
        self.must_be_open()?;
        let conn = &self.db.conn;
        let found = conn
            .query_row(
                &format!(
                    "SELECT c.uid, c.kind, c.title, c.system_prompt_enc, \
                     CASE WHEN c.persona LIKE 'custom:%' THEN (SELECT 'custom:' || uid FROM personas WHERE 'custom:' || id = c.persona) ELSE c.persona END, \
                     (SELECT base_url FROM providers WHERE id = c.provider_id), c.model, c.temperature, c.folder, c.created_at, c.edited_at, {ACTIVE_AT} \
                     FROM conversations c WHERE c.id=?1"
                ),
                [id],
                |r| {
                    Ok(Chat {
                        uid: r.get(0)?,
                        kind: r.get(1)?,
                        title: r.get(2)?,
                        prompt: r.get(3)?,
                        persona: r.get(4)?,
                        server: r.get(5)?,
                        model: r.get(6)?,
                        temperature: r.get(7)?,
                        folder: r.get(8)?,
                        created_at: r.get(9)?,
                        edited_at: r.get(10)?,
                        active_at: r.get(11)?,
                    })
                },
            )
            .optional()
            .map_err(sql)?;
        let Some(mut chat) = found else { return Ok(None) };
        let mut unreadable = 0;
        chat.prompt = self.dec(&chat.prompt).unwrap_or_else(|_| {
            unreadable += 1;
            String::new()
        });

        let mut stmt = conn
            .prepare(
                "SELECT uid, role, content_enc, created_at, tokens, tokens_per_sec, cost, stage \
                 FROM messages WHERE conversation_id=?1 ORDER BY created_at, id",
            )
            .map_err(sql)?;
        let rows = stmt
            .query_map([id], |r| {
                Ok(Message {
                    uid: r.get(0)?,
                    role: r.get(1)?,
                    text: r.get(2)?,
                    created_at: r.get(3)?,
                    tokens: r.get(4)?,
                    speed: r.get(5)?,
                    cost: r.get(6)?,
                    stage: r.get(7)?,
                })
            })
            .map_err(sql)?;
        let mut messages = Vec::new();
        for message in rows {
            let message = message.map_err(sql)?;
            if skip.contains(message.uid.as_str()) {
                continue;
            }
            match self.dec(&message.text) {
                Ok(text) => messages.push(Message { text, ..message }),
                Err(_) => unreadable += 1,
            }
        }
        Ok(Some((chat, messages, unreadable)))
    }

    fn persona_records(&self) -> Result<Vec<Persona>, String> {
        self.must_be_open()?;
        let mut stmt = self.db.conn.prepare("SELECT uid, kind, name, system_prompt_enc, tools, edited_at FROM personas ORDER BY id").map_err(sql)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Persona {
                    uid: r.get(0)?,
                    kind: r.get(1)?,
                    name: r.get(2)?,
                    prompt: r.get(3)?,
                    tools: r.get::<_, String>(4)?.split(',').filter(|t| !t.is_empty()).map(String::from).collect(),
                    edited_at: r.get(5)?,
                })
            })
            .map_err(sql)?;
        rows.map(|p| p.map_err(sql).and_then(|p| Ok(Persona { prompt: self.dec(&p.prompt)?, ..p }))).collect()
    }

    /// Except for those in `skip`, and how many could not be decrypted.
    fn translation_records(&self, skip: &HashSet<&str>) -> Result<(Vec<Translation>, usize), String> {
        self.must_be_open()?;
        let mut stmt = self
            .db
            .conn
            .prepare("SELECT uid, source_lang, target_lang, source_enc, result_enc, created_at, edited_at FROM translations ORDER BY created_at, id")
            .map_err(sql)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Translation {
                    uid: r.get(0)?,
                    from: r.get(1)?,
                    to: r.get(2)?,
                    source: r.get(3)?,
                    result: r.get(4)?,
                    created_at: r.get(5)?,
                    edited_at: r.get(6)?,
                })
            })
            .map_err(sql)?;
        let (mut translations, mut unreadable) = (Vec::new(), 0);
        for t in rows {
            let t = t.map_err(sql)?;
            if skip.contains(t.uid.as_str()) {
                continue;
            }
            match (self.dec(&t.source), self.dec(&t.result)) {
                (Ok(source), Ok(result)) => translations.push(Translation { source, result, ..t }),
                _ => unreadable += 1,
            }
        }
        Ok((translations, unreadable))
    }

    /// What this device has that others may know.
    pub fn manifest(&self) -> Result<Manifest, String> {
        self.must_be_open()?;
        let conn = &self.db.conn;
        let pairs = |query: &str| -> Result<Vec<(String, i64)>, String> {
            let mut stmt = conn.prepare(query).map_err(sql)?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)?;
            rows.collect::<Result<_, _>>().map_err(sql)
        };
        let mut messages: HashMap<i64, Vec<String>> = HashMap::new();
        for (uid, chat) in pairs("SELECT uid, conversation_id FROM messages WHERE role IN ('user', 'assistant')")? {
            messages.entry(chat).or_default().push(uid);
        }
        let mut stmt = conn.prepare("SELECT id, uid, edited_at FROM conversations WHERE kind='chat'").map_err(sql)?;
        let chats = stmt
            .query_map([], |r| {
                Ok(ChatState { messages: messages.remove(&r.get(0)?).unwrap_or_default(), uid: r.get(1)?, edited_at: r.get(2)? })
            })
            .map_err(sql)?
            .collect::<Result<_, _>>()
            .map_err(sql)?;
        Ok(Manifest {
            chats,
            translations: pairs("SELECT uid, 0 FROM translations")?.into_iter().map(|(uid, _)| uid).collect(),
            personas: pairs("SELECT uid, edited_at FROM personas WHERE kind='chat'")?,
            deleted: pairs("SELECT uid, at FROM deleted")?,
            keys: false,
        })
    }

    // Writing

    /// Delete what was deleted on another device, unless it was used again after that.
    pub fn apply_deletions(&self, deleted: &[(String, i64)]) -> Result<Counts, String> {
        let tx = self.db.conn.unchecked_transaction().map_err(sql)?;
        let mut counts = Counts::default();
        let find = |query: &str, uid: &str| -> Result<Option<(i64, i64)>, String> {
            tx.prepare_cached(query).and_then(|mut q| q.query_row([uid], |r| Ok((r.get(0)?, r.get(1)?))).optional()).map_err(sql)
        };
        let chat = format!("SELECT c.id, {ACTIVE_AT} FROM conversations c WHERE c.uid=?1 AND c.kind='chat'");
        for (uid, at) in deleted.iter().filter(|(uid, _)| is_uid(uid)) {
            let known = deleted_at(&tx, uid)?;
            if known.is_some_and(|known| known >= *at) {
                continue;
            }
            if let Some((id, active_at)) = find(&chat, uid)? {
                if active_at > *at {
                    continue;
                }
                tx.execute("DELETE FROM conversations WHERE id=?1", [id]).map_err(sql)?;
                tx.execute("DELETE FROM messages WHERE conversation_id=?1", [id]).map_err(sql)?;
                counts.deleted += 1;
            } else if let Some((id, active_at)) = find("SELECT id, MAX(created_at, edited_at) FROM translations WHERE uid=?1", uid)? {
                if active_at > *at {
                    continue;
                }
                tx.execute("DELETE FROM translations WHERE id=?1", [id]).map_err(sql)?;
                counts.deleted += 1;
            } else if let Some((id, edited_at)) = find("SELECT id, edited_at FROM personas WHERE uid=?1 AND kind='chat'", uid)? {
                if edited_at > *at {
                    continue;
                }
                tx.execute("DELETE FROM personas WHERE id=?1", [id]).map_err(sql)?;
                counts.deleted += 1;
            } else {
                // The phone deletes a reply when the user asks for another one.
                tx.execute("DELETE FROM messages WHERE uid=?1", [uid]).map_err(sql)?;
            }
            tx.execute("INSERT OR REPLACE INTO deleted (uid, at) VALUES (?1, ?2)", params![uid, at]).map_err(sql)?;
        }
        tx.commit().map_err(sql)?;
        Ok(counts)
    }

    /// Add a chat and these messages of it, or what is new of them.
    fn merge_chat(&self, chat: &Chat, messages: &[Message], from: From) -> Result<Counts, String> {
        self.must_be_open()?;
        let mut counts = Counts::default();
        if !is_uid(&chat.uid) || !["chat", "agent"].contains(&chat.kind.as_str()) || from == From::Device && chat.kind != "chat" {
            return Ok(counts);
        }
        let tx = self.db.conn.unchecked_transaction().map_err(sql)?;
        let persona: Option<String> = match chat.persona.as_deref() {
            Some(p) => match p.strip_prefix("custom:") {
                Some(uid) => tx.query_row("SELECT 'custom:' || id FROM personas WHERE uid=?1", [uid], |r| r.get(0)).optional().map_err(sql)?,
                None => Some(p.into()),
            },
            None => None,
        };
        let temperature = if chat.temperature.is_finite() { chat.temperature.clamp(0.0, 2.0) } else { 0.7 };
        let local: Option<(i64, i64, String)> = tx
            .query_row("SELECT id, edited_at, system_prompt_enc FROM conversations WHERE uid=?1", [&chat.uid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()
            .map_err(sql)?;
        let providers = self.db.list_providers()?;
        // The very same address first. Another computer at home can have a server like the one here.
        let provider = chat.server.as_ref().and_then(|server| {
            let exact = providers.iter().find(|p| parts(server).is_some_and(|parts_of| parts(&p.base_url) == Some(parts_of)));
            exact.or_else(|| providers.iter().find(|p| same_server(&p.base_url, server))).map(|p| p.id)
        });
        let id = match local {
            Some((id, edited_at, prompt)) => {
                if chat.edited_at > edited_at {
                    let same_prompt = self.dec(&prompt).is_ok_and(|p| p == chat.prompt);
                    tx.execute(
                        "UPDATE conversations SET title=?1, system_prompt_enc=?2, model=COALESCE(?3, model), temperature=?4, \
                         persona=CASE WHEN ?5 IS NULL AND ?6 THEN persona ELSE ?5 END, edited_at=?7, provider_id=COALESCE(?8, provider_id) WHERE id=?9",
                        params![chat.title, self.enc(&chat.prompt)?, chat.model, temperature, persona, same_prompt, chat.edited_at, provider, id],
                    )
                    .map_err(sql)?;
                }
                id
            }
            None => {
                let deleted = deleted_at(&tx, &chat.uid)?;
                if from == From::Device && deleted.is_some_and(|at| at >= chat.active_at) {
                    return Ok(counts);
                }
                // So that it isn't deleted again by a device that heard of the deletion.
                let edited_at = if deleted.is_some() && from == From::Backup { now_ms().max(chat.edited_at) } else { chat.edited_at };
                tx.execute(
                    "INSERT INTO conversations (uid, kind, title, system_prompt_enc, provider_id, model, temperature, persona, folder, created_at, edited_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        chat.uid,
                        chat.kind,
                        chat.title,
                        self.enc(&chat.prompt)?,
                        provider,
                        chat.model,
                        temperature,
                        persona,
                        chat.folder,
                        chat.created_at,
                        edited_at
                    ],
                )
                .map_err(sql)?;
                let id = tx.last_insert_rowid();
                tx.execute("DELETE FROM deleted WHERE uid=?1", [&chat.uid]).map_err(sql)?;
                counts.chats += 1;
                id
            }
        };
        {
            let mut add = tx
                .prepare(
                    "INSERT INTO messages (uid, conversation_id, role, content_enc, created_at, tokens, tokens_per_sec, cost, stage) \
                     SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9 WHERE NOT EXISTS (SELECT 1 FROM deleted WHERE uid=?1) \
                     ON CONFLICT(uid) DO NOTHING",
                )
                .map_err(sql)?;
            for m in messages {
                if !is_uid(&m.uid) || !["user", "assistant", "system", "tool"].contains(&m.role.as_str()) {
                    continue;
                }
                counts.messages += add
                    .execute(params![m.uid, id, m.role, self.enc(&m.text)?, m.created_at, m.tokens, m.speed, m.cost, m.stage])
                    .map_err(sql)?;
            }
        }
        tx.commit().map_err(sql)?;
        Ok(counts)
    }

    fn merge_persona(&self, p: &Persona, from: From) -> Result<Counts, String> {
        self.must_be_open()?;
        let conn = &self.db.conn;
        let known = ["chat", "agent", "command", "translate"].contains(&p.kind.as_str());
        if !is_uid(&p.uid) || !known || from == From::Device && p.kind != "chat" {
            return Ok(Counts::default());
        }
        let local: Option<i64> = conn.query_row("SELECT edited_at FROM personas WHERE uid=?1", [&p.uid], |r| r.get(0)).optional().map_err(sql)?;
        if let Some(edited_at) = local {
            if p.edited_at > edited_at {
                conn.execute(
                    "UPDATE personas SET name=?1, system_prompt_enc=?2, tools=?3, edited_at=?4 WHERE uid=?5",
                    params![p.name, self.enc(&p.prompt)?, p.tools.join(","), p.edited_at, p.uid],
                )
                .map_err(sql)?;
            }
            return Ok(Counts::default());
        }
        let deleted = deleted_at(conn, &p.uid)?;
        // There is only one translator. A new text for it would replace the one in use.
        let taken = p.kind == "translate" && self.db.list_personas()?.iter().any(|other| other.kind == "translate");
        if taken || from == From::Device && deleted.is_some_and(|at| at >= p.edited_at) {
            return Ok(Counts::default());
        }
        let edited_at = if deleted.is_some() && from == From::Backup { now_ms().max(p.edited_at) } else { p.edited_at };
        conn.execute(
            "INSERT INTO personas (uid, kind, name, system_prompt_enc, tools, edited_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![p.uid, p.kind, p.name, self.enc(&p.prompt)?, p.tools.join(","), edited_at],
        )
        .map_err(sql)?;
        conn.execute("DELETE FROM deleted WHERE uid=?1", [&p.uid]).map_err(sql)?;
        Ok(Counts { personas: 1, ..Counts::default() })
    }

    fn merge_translation(&self, t: &Translation, from: From) -> Result<Counts, String> {
        self.must_be_open()?;
        let conn = &self.db.conn;
        let deleted = deleted_at(conn, &t.uid)?;
        if !is_uid(&t.uid) || from == From::Device && deleted.is_some_and(|at| at >= t.created_at.max(t.edited_at)) {
            return Ok(Counts::default());
        }
        let edited_at = if deleted.is_some() && from == From::Backup { now_ms().max(t.edited_at) } else { t.edited_at };
        let new = conn
            .execute(
                "INSERT INTO translations (uid, source_lang, target_lang, source_enc, result_enc, created_at, edited_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(uid) DO NOTHING",
                params![t.uid, t.from, t.to, self.enc(&t.source)?, self.enc(&t.result)?, t.created_at, edited_at],
            )
            .map_err(sql)?;
        conn.execute("DELETE FROM deleted WHERE uid=?1", [&t.uid]).map_err(sql)?;
        Ok(Counts { translations: new, ..Counts::default() })
    }

    /// Only adds servers that are not there yet.
    fn merge_server(&self, name: &str, address: &str, kind: &str) -> Result<Counts, String> {
        if self.db.list_providers()?.iter().any(|p| same_server(&p.base_url, address)) || reqwest::Url::parse(address).is_err() {
            return Ok(Counts::default());
        }
        self.db.add_provider(name, &with_version(address), "", kind)?;
        Ok(Counts { servers: 1, ..Counts::default() })
    }
}

/// Pass on everything for a backup, one record after the other. In between, the app can go on
/// using the database.
pub fn export(state: &Mutex<Store>, head: Record, put: &mut dyn FnMut(&Record) -> Result<(), String>) -> Result<Counts, String> {
    let mut counts = Counts::default();
    put(&head)?;
    let (servers, personas, imported, chats) = {
        let store = state.lock().unwrap();
        (store.db.list_providers()?, store.persona_records()?, store.db.imported()?, store.chat_ids()?)
    };
    for p in servers {
        put(&Record::Server { name: p.name, address: p.base_url, kind: p.kind, key: None })?;
        counts.servers += 1;
    }
    for p in personas {
        put(&Record::Persona(p))?;
        counts.personas += 1;
    }
    if !imported.is_empty() {
        put(&Record::Imported { ids: imported.into_iter().collect() })?;
    }
    for id in chats {
        let found = state.lock().unwrap().chat_records(id, &HashSet::new())?;
        let Some((chat, messages, unreadable)) = found else { continue };
        put(&Record::Chat(chat))?;
        counts.chats += 1;
        counts.messages += messages.len();
        counts.unreadable += unreadable;
        for m in messages {
            put(&Record::Message(m))?;
        }
    }
    let (translations, unreadable) = state.lock().unwrap().translation_records(&HashSet::new())?;
    counts.translations = translations.len();
    counts.unreadable += unreadable;
    for t in translations {
        put(&Record::Translation(t))?;
    }
    Ok(counts)
}

/// Pass on what the other device doesn't have, given its manifest.
pub fn send_missing(state: &Mutex<Store>, theirs: &Manifest, put: &mut dyn FnMut(&Record) -> Result<(), String>) -> Result<(), String> {
    let ours = state.lock().unwrap().manifest()?;
    let gone: HashSet<&str> = theirs.deleted.iter().map(|(uid, _)| uid.as_str()).collect();

    let known: HashMap<&str, i64> = theirs.personas.iter().map(|(uid, at)| (uid.as_str(), *at)).collect();
    let personas = state.lock().unwrap().persona_records()?;
    for p in personas.into_iter().filter(|p| p.kind == "chat" && known.get(p.uid.as_str()).is_none_or(|at| p.edited_at > *at)) {
        put(&Record::Persona(p))?;
    }

    let known: HashMap<&str, &ChatState> = theirs.chats.iter().map(|c| (c.uid.as_str(), c)).collect();
    for chat in ours.chats {
        let other = known.get(chat.uid.as_str());
        let has: HashSet<&str> = other.iter().flat_map(|c| &c.messages).map(String::as_str).chain(gone.iter().copied()).collect();
        let is_news = match other {
            Some(other) => chat.edited_at > other.edited_at || chat.messages.iter().any(|m| !has.contains(m.as_str())),
            None => !chat.messages.is_empty(),
        };
        if !is_news {
            continue;
        }
        let found = {
            let store = state.lock().unwrap();
            let id = store.db.conn.query_row("SELECT id FROM conversations WHERE uid=?1", [&chat.uid], |r| r.get(0)).optional().map_err(sql)?;
            id.map(|id| store.chat_records(id, &has)).transpose()?.flatten()
        };
        let Some((chat, messages, _)) = found else { continue };
        put(&Record::Chat(Chat { folder: None, ..chat }))?;
        for m in messages.into_iter().filter(|m| ["user", "assistant"].contains(&m.role.as_str())) {
            put(&Record::Message(m))?;
        }
    }

    let known: HashSet<&str> = theirs.translations.iter().map(String::as_str).collect();
    let (translations, _) = state.lock().unwrap().translation_records(&known)?;
    for t in translations {
        put(&Record::Translation(t))?;
    }
    Ok(())
}

/// Add all records up to the end or to `Done`.
pub fn merge(state: &Mutex<Store>, from: From, next: &mut dyn FnMut() -> Result<Option<Record>, String>) -> Result<Counts, String> {
    let mut counts = Counts::default();
    let mut open: Option<(Chat, Vec<Message>)> = None;
    let mut size = 0;
    loop {
        let record = next()?;
        if let Some(Record::Message(m)) = record {
            // Without a chat, something is wrong with the data. It can't be shown anywhere.
            if let Some((chat, messages)) = &mut open {
                size += m.text.len();
                messages.push(m);
                if size > PART {
                    counts.add(state.lock().unwrap().merge_chat(chat, messages, from)?);
                    messages.clear();
                    size = 0;
                }
            }
            continue;
        }
        if let Some((chat, messages)) = open.take() {
            counts.add(state.lock().unwrap().merge_chat(&chat, &messages, from)?);
            size = 0;
        }
        let store = state.lock().unwrap();
        match record {
            None | Some(Record::Done) => return Ok(counts),
            Some(Record::Failed { message }) => return Err(message),
            Some(Record::Chat(chat)) => open = Some((chat, Vec::new())),
            Some(Record::Persona(p)) => counts.add(store.merge_persona(&p, from)?),
            Some(Record::Translation(t)) => counts.add(store.merge_translation(&t, from)?),
            Some(Record::Server { name, address, kind, .. }) if from == From::Backup => counts.add(store.merge_server(&name, &address, &kind)?),
            Some(Record::Imported { ids }) if from == From::Backup => store.db.remember_imported(&ids)?,
            Some(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::TempDb;

    fn open(tmp: &TempDb) -> Mutex<Store> {
        Mutex::new(Store::new(tmp.open()).unwrap())
    }

    fn records_of(send: impl FnOnce(&mut dyn FnMut(&Record) -> Result<(), String>) -> Result<(), String>) -> Vec<Record> {
        let mut out = Vec::new();
        send(&mut |r| write_record(&mut out, r)).unwrap();
        let mut input = &out[..];
        std::iter::from_fn(|| read_record(&mut input).unwrap()).collect()
    }

    fn take(state: &Mutex<Store>, from: From, records: Vec<Record>) -> Counts {
        let mut records = records.into_iter();
        merge(state, from, &mut || Ok(records.next())).unwrap()
    }

    fn back_up(state: &Mutex<Store>) -> Vec<Record> {
        let head = Record::Head { version: VERSION, app: "test".into(), device: "test".into(), created_at: 1 };
        records_of(|put| export(state, head, put).map(drop))
    }

    /// The same steps as over the network. Returns what was new on the phone and on the computer.
    fn sync(phone: &Mutex<Store>, computer: &Mutex<Store>) -> (Counts, Counts) {
        let of_phone = phone.lock().unwrap().manifest().unwrap();
        let mut on_computer = computer.lock().unwrap().apply_deletions(&of_phone.deleted).unwrap();
        let of_computer = computer.lock().unwrap().manifest().unwrap();
        let for_phone = records_of(|put| send_missing(computer, &of_phone, put));
        let mut on_phone = phone.lock().unwrap().apply_deletions(&of_computer.deleted).unwrap();
        on_phone.add(take(phone, From::Device, for_phone));
        on_computer.add(take(computer, From::Device, records_of(|put| send_missing(phone, &of_computer, put))));
        (on_phone, on_computer)
    }

    /// Titles of the chats and the texts in them
    fn chats(state: &Mutex<Store>) -> Vec<(String, Vec<String>)> {
        let store = state.lock().unwrap();
        let mut chats: Vec<_> = store
            .db
            .list_conversations()
            .unwrap()
            .into_iter()
            .map(|c| (c.title, store.db.list_messages(c.id).unwrap().iter().map(|m| store.dec(&m.content_enc).unwrap()).collect()))
            .collect();
        chats.sort();
        chats
    }

    fn id_of(state: &Mutex<Store>, title: &str) -> i64 {
        state.lock().unwrap().db.list_conversations().unwrap().iter().find(|c| c.title == title).unwrap().id
    }

    fn add_chat(state: &Mutex<Store>, title: &str, texts: &[&str]) -> i64 {
        let store = state.lock().unwrap();
        let id = store.db.add_conversation(title, &store.enc("Be brief.").unwrap(), "chat").unwrap();
        for (i, text) in texts.iter().enumerate() {
            store.db.add_message(id, if i % 2 == 0 { "user" } else { "assistant" }, &store.enc(text).unwrap()).unwrap();
        }
        id
    }

    fn say(state: &Mutex<Store>, title: &str, text: &str) {
        let id = id_of(state, title);
        let store = state.lock().unwrap();
        store.db.add_message(id, "user", &store.enc(text).unwrap()).unwrap();
    }

    fn rename(state: &Mutex<Store>, title: &str, new: &str) {
        let id = id_of(state, title);
        state.lock().unwrap().db.patch_conversation(id, Some(new), None, None, None, None, None).unwrap();
    }

    fn delete(state: &Mutex<Store>, title: &str) {
        let id = id_of(state, title);
        state.lock().unwrap().db.delete_conversation(id).unwrap();
    }

    fn set_clock(state: &Mutex<Store>, title: &str, ahead: i64) {
        let id = id_of(state, title);
        let store = state.lock().unwrap();
        store.db.conn.execute("UPDATE messages SET created_at = created_at + ?1 WHERE conversation_id = ?2", [ahead, id]).unwrap();
    }

    const NOTHING: (Counts, Counts) = {
        let none = Counts { chats: 0, messages: 0, translations: 0, personas: 0, servers: 0, deleted: 0, unreadable: 0 };
        (none, none)
    };

    #[test]
    fn a_backup_brings_everything_back() {
        let (a, b) = (TempDb::new("backup-a"), TempDb::new("backup-b"));
        let (from, to) = (open(&a), open(&b));
        {
            let store = from.lock().unwrap();
            let db = &store.db;
            let provider = db.add_provider("Home", "http://localhost:1234/v1", "sk-secret", "lm-studio").unwrap();
            let persona = db.save_persona(None, "chat", "Poet", "Rhyme.", &[]).unwrap();
            db.save_persona(None, "agent", "Editor", "Edit.", &["crop_image".into()]).unwrap();
            db.save_persona(None, "translate", "Translator", "Be literal.", &[]).unwrap();
            let chat = db.add_conversation("Lyrics", "Rhyme.", "chat").unwrap();
            db.patch_conversation(chat, None, None, Some(provider), Some("gemma"), Some(0.4), Some(&format!("custom:{persona}"))).unwrap();
            db.add_message(chat, "user", "A line about rain\n\n![image 1](data:image/png;base64,AAAA)").unwrap();
            db.add_reply(chat, "Drops \u{1F327}", Some(3), Some(20.5), Some(0.25), None).unwrap();
            let task = db.add_conversation("Crop", "", "agent").unwrap();
            db.set_folder(task, "C:\\work").unwrap();
            db.set_approval(task, "auto").unwrap();
            db.add_reply(task, "1. Crop", None, None, None, Some("plan")).unwrap();
            db.add_translation("", "English", "hola", "hello").unwrap();
            db.remember_imported(&["cherry-1".into()]).unwrap();
        }
        let records = back_up(&from);
        assert!(!format!("{records:?}").contains("sk-secret"), "API keys are not part of a backup");

        to.lock().unwrap().setup("maple canyon orbit").unwrap();
        let counts = take(&to, From::Backup, records.clone());
        assert_eq!(counts, Counts { chats: 2, messages: 3, translations: 1, personas: 3, servers: 1, ..Counts::default() });
        assert_eq!(chats(&to), chats(&from));
        {
            let store = to.lock().unwrap();
            let rows = store.db.list_conversations().unwrap();
            let chat = rows.iter().find(|c| c.title == "Lyrics").unwrap();
            let persona = store.db.list_personas().unwrap().into_iter().find(|p| p.name == "Poet").unwrap();
            assert_eq!(chat.persona, Some(format!("custom:{}", persona.id)));
            assert_eq!((chat.model.as_deref(), chat.temperature, chat.provider_id), (Some("gemma"), 0.4, Some(1)));
            assert_eq!(store.dec(&chat.system_prompt).unwrap(), "Rhyme.");
            let reply = &store.db.list_messages(chat.id).unwrap()[1];
            assert_eq!((reply.tokens, reply.tokens_per_sec, reply.cost), (Some(3), Some(20.5), Some(0.25)));
            assert!(crate::crypto::looks_encrypted(&reply.content_enc), "it is encrypted like everything else here");
            let task = rows.iter().find(|c| c.title == "Crop").unwrap();
            assert_eq!((task.folder.as_deref(), task.approval.as_str()), (Some("C:\\work"), "ask"), "approvals are not restored");
            assert!(store.db.imported().unwrap().contains("cherry-1"));
        }
        assert_eq!(take(&to, From::Backup, records.clone()), Counts::default(), "a second time adds nothing");

        // What was deleted comes back, and a later sync doesn't delete it again.
        let phone_db = TempDb::new("backup-phone");
        let phone = open(&phone_db);
        sync(&phone, &to);
        delete(&to, "Lyrics");
        to.lock().unwrap().db.delete_translation(None).unwrap();
        sync(&phone, &to);
        assert!(chats(&phone).is_empty());
        let counts = take(&to, From::Backup, records);
        assert_eq!((counts.chats, counts.messages, counts.translations), (1, 2, 1));
        let (on_phone, _) = sync(&phone, &to);
        assert_eq!((on_phone.chats, on_phone.messages, on_phone.translations, on_phone.deleted), (1, 2, 1, 0));
        assert_eq!(sync(&phone, &to), NOTHING);
        assert_eq!(chats(&to).len(), 2);
    }

    #[test]
    fn devices_end_up_with_the_same_chats() {
        let (a, b) = (TempDb::new("sync-a"), TempDb::new("sync-b"));
        let (phone, computer) = (open(&a), open(&b));
        computer.lock().unwrap().setup("maple canyon orbit").unwrap();
        add_chat(&phone, "On the phone", &["p1", "p2"]);
        add_chat(&computer, "On the computer", &["c1", "c2"]);
        add_chat(&computer, "Empty", &[]);
        computer.lock().unwrap().db.add_conversation("A task", "", "agent").unwrap();
        computer.lock().unwrap().db.save_persona(None, "agent", "Editor", "Edit.", &[]).unwrap();
        phone.lock().unwrap().db.save_persona(None, "chat", "Poet", "Rhyme.", &[]).unwrap();
        phone.lock().unwrap().db.add_translation("German", "English", "Hallo", "Hello").unwrap();

        let (on_phone, on_computer) = sync(&phone, &computer);
        assert_eq!((on_phone.chats, on_phone.messages, on_phone.personas), (1, 2, 0), "no empty chats, tasks or agents");
        assert_eq!((on_computer.chats, on_computer.messages, on_computer.translations, on_computer.personas), (1, 2, 1, 1));
        assert_eq!(sync(&phone, &computer), NOTHING);

        // Both go on with the same chat. All messages are kept, in the order they were written.
        say(&phone, "On the computer", "later on the phone");
        std::thread::sleep(std::time::Duration::from_millis(3));
        say(&computer, "On the computer", "even later on the computer");
        rename(&computer, "On the phone", "Old name");
        std::thread::sleep(std::time::Duration::from_millis(3));
        rename(&phone, "On the phone", "New name");
        sync(&phone, &computer);
        assert_eq!(sync(&phone, &computer), NOTHING);
        let expected = [
            ("New name".to_string(), vec!["p1".to_string(), "p2".into()]),
            ("On the computer".into(), vec!["c1".into(), "c2".into(), "later on the phone".into(), "even later on the computer".into()]),
        ];
        assert_eq!(chats(&phone), expected);
        assert!(expected.iter().all(|chat| chats(&computer).contains(chat)));

        // Deleted on one of them, and used on the other one after that
        delete(&phone, "New name");
        delete(&phone, "On the computer");
        std::thread::sleep(std::time::Duration::from_millis(3));
        say(&computer, "On the computer", "still needed");
        phone.lock().unwrap().db.delete_translation(None).unwrap();
        let (on_phone, on_computer) = sync(&phone, &computer);
        assert_eq!((on_computer.deleted, on_phone.chats, on_phone.messages), (2, 1, 5));
        assert_eq!(chats(&phone)[0].1.len(), 5);
        assert!(!chats(&computer).iter().any(|(title, _)| title == "New name"));
        assert_eq!(sync(&phone, &computer), NOTHING);
    }

    #[test]
    fn a_third_device_gets_the_deletions_too() {
        let (a, b, c) = (TempDb::new("three-a"), TempDb::new("three-b"), TempDb::new("three-c"));
        let (phone, computer, tablet) = (open(&a), open(&b), open(&c));
        add_chat(&phone, "Shared", &["1", "2"]);
        sync(&phone, &computer);
        sync(&tablet, &computer);
        assert_eq!(chats(&tablet), chats(&phone));
        delete(&phone, "Shared");
        sync(&phone, &computer);
        sync(&tablet, &computer);
        assert!(chats(&tablet).is_empty() && chats(&computer).is_empty());
        assert_eq!(sync(&phone, &computer), NOTHING);
    }

    #[test]
    fn a_wrong_clock_does_no_harm() {
        let (a, b) = (TempDb::new("clock-a"), TempDb::new("clock-b"));
        let (phone, computer) = (open(&a), open(&b));
        add_chat(&phone, "Trip", &["first", "second"]);
        set_clock(&phone, "Trip", 3_600_000); // an hour ahead
        sync(&phone, &computer);
        say(&computer, "Trip", "third");
        sync(&phone, &computer);
        let texts = vec!["first".to_string(), "second".into(), "third".into()];
        assert_eq!(chats(&phone), [("Trip".to_string(), texts)]);
        // The user has seen the messages from the future, so deleting the chat includes them.
        delete(&computer, "Trip");
        sync(&phone, &computer);
        assert!(chats(&phone).is_empty());
    }

    #[test]
    fn records_from_elsewhere_are_checked() {
        let tmp = TempDb::new("odd");
        let state = open(&tmp);
        let chat = |uid: &str, kind: &str| {
            Record::Chat(Chat {
                uid: uid.into(),
                kind: kind.into(),
                title: "x".into(),
                prompt: String::new(),
                persona: Some("custom:unknown".into()),
                server: Some("not an address".into()),
                model: None,
                temperature: 99.0,
                folder: None,
                created_at: 1,
                edited_at: 1,
                active_at: 1,
            })
        };
        let message = |role: &str| {
            Record::Message(Message {
                uid: crate::crypto::hex(&crate::crypto::new_salt()),
                role: role.into(),
                text: "hi".into(),
                created_at: 1,
                tokens: None,
                speed: None,
                cost: None,
                stage: None,
            })
        };
        let good = "0123456789abcdef0123456789abcdef";
        let records = vec![
            message("user"),
            chat("'; DROP TABLE messages", "chat"),
            message("user"),
            chat("fedcba9876543210fedcba9876543210", "agent"),
            chat(good, "chat"),
            message("root"),
            message("assistant"),
            Record::Unknown,
            Record::Server { name: "s".into(), address: "http://evil.example".into(), kind: "x".into(), key: None },
        ];
        let counts = take(&state, From::Device, records);
        assert_eq!(counts, Counts { chats: 1, messages: 1, ..Counts::default() }, "devices can't send agents, and servers are not handled here");
        let store = state.lock().unwrap();
        let row = &store.db.list_conversations().unwrap()[0];
        assert_eq!((row.temperature, row.persona.as_deref(), row.provider_id), (2.0, None, None));
        assert!(store.db.list_providers().unwrap().is_empty());
        drop(store);

        assert_eq!(serde_json::from_str::<Record>(r#"{"t":"hologram","size":3}"#).unwrap(), Record::Unknown);
        assert!(read_record(&mut &[0u8, 0, 0, 9, b'{'][..]).is_err());
        assert!(read_record(&mut &[255u8, 255, 255, 255][..]).is_err());
        assert!(read_record(&mut &[0u8, 0][..]).is_err());

        state.lock().unwrap().setup("maple canyon orbit").unwrap();
        state.lock().unwrap().lock();
        assert!(merge(&state, From::Device, &mut || Ok(Some(chat(good, "chat")))).is_err(), "nothing is added while locked");
        assert!(state.lock().unwrap().manifest().is_err());
        let head = Record::Done;
        assert!(export(&state, head, &mut |_| Ok(())).is_err());
    }

    #[test]
    fn finds_the_same_server() {
        for (a, b) in [
            ("http://localhost:1234/v1", "http://192.168.1.20:1234"),
            ("http://192.168.1.20:1234/v1/", "http://192.168.1.20:1234"),
            ("https://API.example.com/v1", "https://api.example.com/"),
        ] {
            assert!(same_server(a, b) && same_server(b, a), "{a} {b}");
        }
        for (a, b) in [
            ("http://localhost:1234/v1", "http://192.168.1.20:11434"),
            ("http://localhost:1234/v1", "http://example.com:1234"),
            ("http://192.168.1.21:1234", "http://192.168.1.20:1234"),
            ("https://api.example.com/v1", "http://api.example.com/v1"),
            ("https://api.example.com/a/v1", "https://api.example.com/b/v1"),
            ("nonsense", "nonsense"),
        ] {
            assert!(!same_server(a, b), "{a} {b}");
        }
    }
}
