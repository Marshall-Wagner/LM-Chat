mod agent_tools;
mod context;
mod crypto;
mod db;
mod providers;

use std::sync::Mutex;
use tauri::{Emitter, Manager, State};

struct AppState {
    db: Mutex<db::Db>,
    /// Some(key) when the vault is enabled AND unlocked; None otherwise.
    crypto: Mutex<Option<crypto::Crypto>>,
    unlocked: std::sync::atomic::AtomicBool,
}

// ---- helpers ----

fn enc(state: &AppState, s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    let guard = state.crypto.lock().unwrap();
    match guard.as_ref() {
        Some(c) => c.encrypt(s).unwrap_or_else(|_| s.to_string()),
        None => s.to_string(),
    }
}

fn dec(state: &AppState, s: &str) -> String {
    if s.is_empty() || !s.contains(':') {
        return s.to_string();
    }
    let guard = state.crypto.lock().unwrap();
    match guard.as_ref() {
        Some(c) => c.decrypt(s).unwrap_or_else(|_| s.to_string()),
        None => s.to_string(),
    }
}

// ---- provider commands ----

#[tauri::command]
fn list_providers(state: State<AppState>) -> Result<Vec<db::ProviderRow>, String> {
    state.db.lock().unwrap().list_providers()
}

#[tauri::command]
fn add_provider(
    state: State<AppState>,
    name: String,
    base_url: String,
    api_key: String,
    kind: String,
) -> Result<i64, String> {
    let enc_val = enc(&state, &api_key);
    state.db.lock().unwrap().add_provider(&name, &base_url, &enc_val, &kind)
}

#[tauri::command]
fn update_provider(
    state: State<AppState>,
    id: i64,
    name: String,
    base_url: String,
    api_key: String,
    kind: String,
) -> Result<(), String> {
    let enc_val = enc(&state, &api_key);
    // Blank key on an update means "keep the existing key" (the form shows a
    // placeholder instead of the secret, so users often save without re-typing).
    let existing = state.db.lock().unwrap().list_providers()?;
    let final_val = if enc_val.is_empty() {
        existing
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.api_key_enc.clone())
            .unwrap_or_default()
    } else {
        enc_val
    };
    state.db.lock().unwrap().update_provider(id, &name, &base_url, &final_val, &kind)
}

#[tauri::command]
fn delete_provider(state: State<AppState>, id: i64) -> Result<(), String> {
    state.db.lock().unwrap().delete_provider(id)
}

/// Return the decrypted API key for a provider so the frontend can use it
/// for model listing / connection tests. Empty string when none is set.
#[tauri::command]
fn provider_api_key(state: State<AppState>, id: i64) -> Result<String, String> {
    let providers = state.db.lock().unwrap().list_providers()?;
    let p = providers
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "provider not found".to_string())?;
    Ok(dec(&state, &p.api_key_enc))
}

#[tauri::command]
async fn test_connection(base_url: String, api_key: String) -> Result<usize, String> {
    providers::test_connection(&base_url, &api_key).await
}

#[tauri::command]
async fn fetch_models(base_url: String, api_key: String) -> Result<Vec<providers::ModelInfo>, String> {
    providers::fetch_models(&base_url, &api_key).await
}

// ---- conversation commands ----

#[tauri::command]
fn list_conversations(state: State<AppState>) -> Result<Vec<db::ConversationRow>, String> {
    state.db.lock().unwrap().list_conversations()
}

#[tauri::command]
fn add_conversation(state: State<AppState>, title: String, system_prompt: String) -> Result<i64, String> {
    let enc_val = enc(&state, &system_prompt);
    state.db.lock().unwrap().add_conversation(&title, &enc_val)
}

#[tauri::command]
fn update_conversation(
    state: State<AppState>,
    id: i64,
    title: String,
    system_prompt: String,
    provider_id: Option<i64>,
    model: Option<String>,
    temperature: f64,
) -> Result<(), String> {
    let enc_val = enc(&state, &system_prompt);
    state.db.lock().unwrap().update_conversation(id, &title, &enc_val, provider_id, model.as_deref(), temperature)
}

/// Patch selected conversation fields; only the `Some` values are written.
#[tauri::command]
fn patch_conversation(
    state: State<AppState>,
    id: i64,
    title: Option<String>,
    system_prompt: Option<String>,
    provider_id: Option<i64>,
    model: Option<String>,
    temperature: Option<f64>,
) -> Result<(), String> {
    let sp_enc = system_prompt.as_deref().map(|s| enc(&state, s));
    state.db.lock().unwrap().patch_conversation(
        id,
        title.as_deref(),
        sp_enc.as_deref(),
        provider_id,
        model.as_deref(),
        temperature,
    )
}

#[tauri::command]
fn delete_conversation(state: State<AppState>, id: i64) -> Result<(), String> {
    state.db.lock().unwrap().delete_conversation(id)
}

// ---- message commands ----

#[derive(serde::Serialize)]
struct PlainMessage {
    id: i64,
    conversation_id: i64,
    role: String,
    content: String,
    created_at: i64,
}

#[tauri::command]
fn list_messages(state: State<AppState>, conversation_id: i64) -> Result<Vec<PlainMessage>, String> {
    let rows = state.db.lock().unwrap().list_messages(conversation_id)?;
    Ok(rows
        .into_iter()
        .map(|r| PlainMessage {
            id: r.id,
            conversation_id: r.conversation_id,
            role: r.role,
            content: dec(&state, &r.content_enc),
            created_at: r.created_at,
        })
        .collect())
}

#[tauri::command]
fn add_message(state: State<AppState>, conversation_id: i64, role: String, content: String) -> Result<i64, String> {
    let enc_val = enc(&state, &content);
    state.db.lock().unwrap().add_message(conversation_id, &role, &enc_val)
}

// ---- settings commands (fallback chain etc.) ----

#[tauri::command]
fn get_setting(state: State<AppState>, key: String) -> Result<Option<String>, String> {
    state.db.lock().unwrap().get_setting(&key)
}

#[tauri::command]
fn set_setting(state: State<AppState>, key: String, value: String) -> Result<(), String> {
    state.db.lock().unwrap().set_setting(&key, &value)
}

// ---- vault commands (optional encryption at rest) ----

#[derive(serde::Serialize)]
struct VaultStatus {
    enabled: bool,
    unlocked: bool,
}

#[tauri::command]
fn vault_status(state: State<AppState>) -> Result<VaultStatus, String> {
    let db = state.db.lock().unwrap();
    let v = db.vault_get()?;
    Ok(VaultStatus {
        enabled: v.as_ref().map(|v| v.enabled).unwrap_or(false),
        unlocked: state.unlocked.load(std::sync::atomic::Ordering::SeqCst),
    })
}

/// Enable encryption with a new passphrase. Existing rows are re-encrypted
/// (plaintext values pass through `decrypt_or_plain` unchanged).
#[tauri::command]
fn vault_setup(state: State<AppState>, passphrase: String) -> Result<(), String> {
    if passphrase.len() < 4 {
        return Err("Passphrase must be at least 4 characters".into());
    }
    let salt = crypto::new_salt();
    let raw = crypto::derive_key(&passphrase, &salt);
    let key = crypto::encrypt_key_from_argon2(&raw);

    let db = state.db.lock().unwrap();
    {
        let c = crypto::Crypto::new(key);
        db.reencrypt_all(&c)?;
    }
    db.vault_set(true, &salt, &raw)?;
    drop(db);

    *state.crypto.lock().unwrap() = Some(crypto::Crypto::new(key));
    state.unlocked.store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

/// Unlock an enabled vault. Verifies the passphrase against the stored hash.
#[tauri::command]
fn vault_unlock(state: State<AppState>, passphrase: String) -> Result<(), String> {
    let db = state.db.lock().unwrap();
    let v = db.vault_get()?.ok_or("vault not set up")?;
    if !v.enabled {
        return Err("encryption is not enabled".into());
    }
    if !crypto::verify(&passphrase, &v.salt, &v.verifier) {
        return Err("wrong passphrase".into());
    }
    let raw = crypto::derive_key(&passphrase, &v.salt);
    let key = crypto::encrypt_key_from_argon2(&raw);
    drop(db);

    *state.crypto.lock().unwrap() = Some(crypto::Crypto::new(key));
    state.unlocked.store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

/// Change the passphrase: verify old, re-encrypt rows with new key.
#[tauri::command]
fn vault_change(state: State<AppState>, old_passphrase: String, new_passphrase: String) -> Result<(), String> {
    if new_passphrase.len() < 4 {
        return Err("New passphrase must be at least 4 characters".into());
    }
    let db = state.db.lock().unwrap();
    let v = db.vault_get()?.ok_or("vault not set up")?;
    if !v.enabled || !crypto::verify(&old_passphrase, &v.salt, &v.verifier) {
        return Err("wrong current passphrase".into());
    }

    // Decrypt everything with the old key first.
    let old_raw = crypto::derive_key(&old_passphrase, &v.salt);
    let old_key = crypto::encrypt_key_from_argon2(&old_raw);
    {
        let c = crypto::Crypto::new(old_key);
        db.decrypt_all(&c)?;
    }

    // Re-encrypt with the new key.
    let salt = crypto::new_salt();
    let raw = crypto::derive_key(&new_passphrase, &salt);
    let key = crypto::encrypt_key_from_argon2(&raw);
    {
        let c = crypto::Crypto::new(key);
        db.reencrypt_all(&c)?;
    }
    db.vault_set(true, &salt, &raw)?;
    drop(db);

    *state.crypto.lock().unwrap() = Some(crypto::Crypto::new(key));
    state.unlocked.store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

/// Disable encryption: verify the current passphrase once, then store rows as plaintext.
#[tauri::command]
fn vault_disable(state: State<AppState>, passphrase: String) -> Result<(), String> {
    let db = state.db.lock().unwrap();
    let v = db.vault_get()?.ok_or("vault not set up")?;
    if !v.enabled || !crypto::verify(&passphrase, &v.salt, &v.verifier) {
        return Err("wrong passphrase".into());
    }
    let raw = crypto::derive_key(&passphrase, &v.salt);
    let key = crypto::encrypt_key_from_argon2(&raw);
    {
        let c = crypto::Crypto::new(key);
        db.decrypt_all(&c)?;
    }
    db.vault_set(false, &[], &[])?;
    drop(db);

    *state.crypto.lock().unwrap() = None;
    state.unlocked.store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

// ---- chat command (streaming via Tauri events) ----

#[derive(serde::Deserialize)]
struct ChatRequest {
    provider_id: i64,
    model: String,
    conversation_id: i64,
    system_prompt: String,
    temperature: f64,
    /// history as [role, content] pairs (already trimmed by frontend or here)
    messages: Vec<(String, String)>,
}

#[tauri::command]
async fn chat_send(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    req: ChatRequest,
) -> Result<String, String> {
    // Build message list for the API.
    let mut msgs = Vec::new();
    if !req.system_prompt.is_empty() {
        msgs.push(serde_json::json!({ "role": "system", "content": req.system_prompt }));
    }
    for (role, content) in &req.messages {
        msgs.push(serde_json::json!({ "role": role, "content": content }));
    }

    // Verify the requested provider exists.
    {
        let db = state.db.lock().unwrap();
        let providers = db.list_providers()?;
        if !providers.iter().any(|p| p.id == req.provider_id) {
            return Err("provider not found".into());
        }
    }

    // Save user message.
    {
        let db = state.db.lock().unwrap();
        db.add_message(req.conversation_id, "user", &enc(&state, req.messages.last().map(|m| m.1.as_str()).unwrap_or("")))?;
    }

    // Stream with fallback: try the requested provider first, then the rest in order.
    let mut full_reply = String::new();
    let providers = { state.db.lock().unwrap().list_providers()? };
    let ordered: Vec<&db::ProviderRow> = providers
        .iter()
        .filter(|p| p.id == req.provider_id)
        .chain(providers.iter().filter(|p| p.id != req.provider_id))
        .collect();

    for (idx, p) in ordered.iter().enumerate() {
        let base_url = p.base_url.clone();
        let api_key = dec(&state, &p.api_key_enc);
        let model = req.model.clone();

        let app_clone = app.clone();
        let conv_id = req.conversation_id;
        let mut full_reply_local = String::new();

        let result = {
            let mut on_chunk = |chunk: providers::ChatChunk| {
                if !chunk.delta.is_empty() {
                    full_reply_local.push_str(&chunk.delta);
                    let _ = app_clone.emit("chat-chunk", serde_json::json!({
                        "conversation_id": conv_id,
                        "delta": chunk.delta,
                        "done": chunk.done,
                    }));
                }
            };
            providers::chat_stream(&base_url, &api_key, &model, &msgs, req.temperature, None, &mut on_chunk).await
        };

        match result {
            Ok(()) => {
                full_reply = full_reply_local;
                break;
            }
            Err(e) if idx + 1 < ordered.len() => {
                let _ = app.emit("chat-fallback", serde_json::json!({
                    "conversation_id": conv_id,
                    "from": p.name,
                    "error": e,
                }));
                continue; // try next provider in the chain
            }
            Err(e) => return Err(e),
        }
    }

    // Save assistant reply.
    {
        let db = state.db.lock().unwrap();
        db.add_message(req.conversation_id, "assistant", &enc(&state, &full_reply))?;
    }

    Ok(full_reply)
}

// ---- agent tools command ----

#[tauri::command]
fn run_image_tool(name: String, args: serde_json::Value, image_b64: String) -> Result<String, String> {
    agent_tools::execute(&name, &args, &image_b64)
}

#[tauri::command]
fn get_tool_schemas() -> serde_json::Value {
    agent_tools::tool_schemas()
}

// ---- context helpers exposed to frontend ----

#[tauri::command]
fn detect_context_size(model: String, provider_metadata: Option<usize>) -> usize {
    context::detect_context_size(&model, provider_metadata)
}

/// Manual per-model context-window override. `tokens == 0` clears the override
/// so automatic detection applies again. Stored in settings as
/// `ctx_override:<model id>`.
#[tauri::command]
fn set_context_override(state: State<'_, AppState>, model: String, tokens: usize) -> Result<(), String> {
    let db = state.db.lock().unwrap();
    if tokens == 0 {
        db.set_setting(&format!("ctx_override:{model}"), "")?;
    } else {
        db.set_setting(&format!("ctx_override:{model}"), &tokens.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn trim_messages(messages: Vec<String>, budget_tokens: usize, reserve_for_reply: usize) -> Vec<usize> {
    context::trim_to_budget(&messages, budget_tokens, reserve_for_reply)
}

// ---- entry point ----

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let app_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&app_dir).map_err(|e| e.to_string())?;

            let db_path = app_dir.join("lmchat.db");
            let database = db::Db::open(&db_path)?;

            // If the vault is enabled, start locked (no key in memory yet).
            let vault_enabled = database.vault_get()?.map(|v| v.enabled).unwrap_or(false);

            app.manage(AppState {
                db: Mutex::new(database),
                crypto: Mutex::new(None),
                unlocked: std::sync::atomic::AtomicBool::new(!vault_enabled),
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_providers,
            add_provider,
            update_provider,
            delete_provider,
            provider_api_key,
            test_connection,
            fetch_models,
            list_conversations,
            add_conversation,
            update_conversation,
            patch_conversation,
            delete_conversation,
            list_messages,
            add_message,
            get_setting,
            set_setting,
            vault_status,
            vault_setup,
            vault_unlock,
            vault_change,
            vault_disable,
            chat_send,
            run_image_tool,
            get_tool_schemas,
            detect_context_size,
            set_context_override,
            trim_messages,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}