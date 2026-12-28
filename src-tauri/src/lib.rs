mod agent;
mod agent_tools;
mod context;
mod crypto;
mod db;
mod folder_tools;
mod images;
mod providers;
mod recovery;
mod runs;
mod terminal;
mod vault;

use folder_tools::{Answer, Approval, Folder};
use futures_util::future::{Abortable, BoxFuture};
use runs::Runs;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Emitter, Manager, State};

type AppState = Mutex<vault::Store>;

// Providers

#[tauri::command]
fn list_providers(state: State<AppState>) -> Result<Vec<db::ProviderRow>, String> {
    state.lock().unwrap().db.list_providers()
}

#[tauri::command]
fn add_provider(
    state: State<AppState>,
    name: String,
    base_url: String,
    api_key: String,
    kind: String,
) -> Result<i64, String> {
    let store = state.lock().unwrap();
    let enc_val = store.enc(&api_key)?;
    store.db.add_provider(&name, &base_url, &enc_val, &kind)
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
    let store = state.lock().unwrap();
    let enc_val = store.enc(&api_key)?;
    // Blank key on an update means "keep the existing key" (the form shows a
    // placeholder instead of the secret, so users often save without re-typing).
    let existing = store.db.list_providers()?;
    let final_val = if enc_val.is_empty() {
        existing
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.api_key_enc.clone())
            .unwrap_or_default()
    } else {
        enc_val
    };
    store.db.update_provider(id, &name, &base_url, &final_val, &kind)
}

#[tauri::command]
fn delete_provider(state: State<AppState>, id: i64) -> Result<(), String> {
    state.lock().unwrap().db.delete_provider(id)
}

/// Return the decrypted API key for a provider so the frontend can use it
/// for model listing / connection tests. Empty string when none is set.
#[tauri::command]
fn provider_api_key(state: State<AppState>, id: i64) -> Result<String, String> {
    let store = state.lock().unwrap();
    let providers = store.db.list_providers()?;
    let p = providers
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "provider not found".to_string())?;
    store.dec(&p.api_key_enc)
}

#[tauri::command]
async fn test_connection(base_url: String, api_key: String) -> Result<usize, String> {
    providers::test_connection(&base_url, &api_key).await
}

#[tauri::command]
async fn fetch_models(base_url: String, api_key: String) -> Result<Vec<providers::ModelInfo>, String> {
    providers::fetch_models(&base_url, &api_key).await
}

// Conversations

#[tauri::command]
fn list_conversations(state: State<AppState>) -> Result<Vec<db::ConversationRow>, String> {
    let store = state.lock().unwrap();
    let mut rows = store.db.list_conversations()?;
    for c in &mut rows {
        c.system_prompt = store.dec(&c.system_prompt)?;
    }
    Ok(rows)
}

#[tauri::command]
fn add_conversation(state: State<AppState>, title: String, system_prompt: String, kind: String) -> Result<i64, String> {
    let store = state.lock().unwrap();
    let enc_val = store.enc(&system_prompt)?;
    store.db.add_conversation(&title, &enc_val, &kind)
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
    let store = state.lock().unwrap();
    let enc_val = store.enc(&system_prompt)?;
    store.db.update_conversation(id, &title, &enc_val, provider_id, model.as_deref(), temperature)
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
    persona: Option<String>,
) -> Result<(), String> {
    let store = state.lock().unwrap();
    let sp_enc = system_prompt.as_deref().map(|s| store.enc(s)).transpose()?;
    store.db.patch_conversation(
        id,
        title.as_deref(),
        sp_enc.as_deref(),
        provider_id,
        model.as_deref(),
        temperature,
        persona.as_deref(),
    )
}

#[tauri::command]
fn delete_conversation(state: State<AppState>, runs: State<Runs>, id: i64) -> Result<(), String> {
    runs.stop(id);
    state.lock().unwrap().db.delete_conversation(id)
}

// Assistants and agents

#[tauri::command]
fn list_personas(state: State<AppState>) -> Result<Vec<db::PersonaRow>, String> {
    let store = state.lock().unwrap();
    let mut rows = store.db.list_personas()?;
    for p in &mut rows {
        p.system_prompt = store.dec(&p.system_prompt)?;
    }
    Ok(rows)
}

/// Without an id this adds a new one. Returns the id.
#[tauri::command]
fn save_persona(
    state: State<AppState>,
    id: Option<i64>,
    kind: String,
    name: String,
    system_prompt: String,
    tools: Vec<String>,
) -> Result<i64, String> {
    let store = state.lock().unwrap();
    store.db.save_persona(id, &kind, &name, &store.enc(&system_prompt)?, &tools)
}

#[tauri::command]
fn delete_persona(state: State<AppState>, id: i64) -> Result<(), String> {
    state.lock().unwrap().db.delete_persona(id)
}

#[derive(serde::Serialize)]
struct ToolInfo {
    name: &'static str,
    label: &'static str,
    needs_folder: bool,
}

#[tauri::command]
fn list_tools() -> Vec<ToolInfo> {
    agent::all_tools().map(|t| ToolInfo { name: t.name, label: t.label, needs_folder: agent::needs_folder(t.name) }).collect()
}

/// Save an image from a message to the Pictures folder. Returns the path.
#[tauri::command]
fn save_image(app: tauri::AppHandle, data_url: String) -> Result<String, String> {
    let dir = app.path().picture_dir().map_err(|e| e.to_string())?.join("LM Chat");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("image-{}.png", db::now_ms()));
    std::fs::write(&path, images::bytes(&data_url)?).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

/// Open a folder for an agent to work in.
fn open_folder(app: &tauri::AppHandle, path: &str) -> Result<Folder, String> {
    // Windows itself, installed programs, and our own data, which includes the API keys.
    let mut private: Vec<PathBuf> =
        ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
    private.push(app.path().app_data_dir().map_err(|e| e.to_string())?);
    private.push(app.path().app_local_data_dir().map_err(|e| e.to_string())?);
    Folder::open(path, &private)
}

/// Let the user pick the folder an agent may work in. None if they cancel.
#[tauri::command]
async fn choose_folder(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    id: i64,
) -> Result<Option<String>, String> {
    let picker = rfd::AsyncFileDialog::new().set_parent(&window).set_title("Choose the folder this agent may work in");
    let Some(picked) = picker.pick_folder().await else { return Ok(None) };
    let folder = open_folder(&app, &picked.path().to_string_lossy())?.shown();
    state.lock().unwrap().db.set_folder(id, &folder)?;
    Ok(Some(folder))
}

// Messages

#[derive(serde::Serialize)]
struct PlainMessage {
    id: i64,
    conversation_id: i64,
    role: String,
    content: String,
    created_at: i64,
    tokens: Option<i64>,
    tokens_per_sec: Option<f64>,
}

#[tauri::command]
fn list_messages(state: State<AppState>, conversation_id: i64) -> Result<Vec<PlainMessage>, String> {
    let store = state.lock().unwrap();
    let rows = store.db.list_messages(conversation_id)?;
    Ok(rows
        .into_iter()
        .map(|r| PlainMessage {
            id: r.id,
            conversation_id: r.conversation_id,
            role: r.role,
            content: store.dec(&r.content_enc).unwrap_or_else(|_| "[This message could not be decrypted]".into()),
            created_at: r.created_at,
            tokens: r.tokens,
            tokens_per_sec: r.tokens_per_sec,
        })
        .collect())
}

#[tauri::command]
fn add_message(state: State<AppState>, conversation_id: i64, role: String, content: String) -> Result<i64, String> {
    let store = state.lock().unwrap();
    let enc_val = store.enc(&content)?;
    store.db.add_message(conversation_id, &role, &enc_val)
}

// Settings

#[tauri::command]
fn get_setting(state: State<AppState>, key: String) -> Result<Option<String>, String> {
    state.lock().unwrap().db.get_setting(&key)
}

#[tauri::command]
fn set_setting(state: State<AppState>, key: String, value: String) -> Result<(), String> {
    state.lock().unwrap().db.set_setting(&key, &value)
}

// Vault

#[tauri::command]
fn vault_status(state: State<AppState>) -> vault::VaultStatus {
    state.lock().unwrap().status()
}

#[tauri::command]
fn vault_setup(state: State<AppState>, passphrase: String) -> Result<(), String> {
    state.lock().unwrap().setup(&passphrase)
}

/// Returns a notice to show the user, if there is one.
#[tauri::command]
fn vault_unlock(state: State<AppState>, passphrase: String) -> Result<Option<String>, String> {
    state.lock().unwrap().unlock(&passphrase)
}

#[tauri::command]
fn vault_change(state: State<AppState>, old_passphrase: String, new_passphrase: String) -> Result<(), String> {
    state.lock().unwrap().change(&old_passphrase, &new_passphrase)
}

#[tauri::command]
fn vault_disable(state: State<AppState>, passphrase: String) -> Result<(), String> {
    state.lock().unwrap().disable(&passphrase)
}

/// Tauri only converts top-level argument names from camelCase, so nested
/// structs have to opt in themselves.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChatRequest {
    provider_id: i64,
    model: String,
    conversation_id: i64,
    system_prompt: String,
    temperature: f64,
    /// [role, content] pairs, oldest first, already trimmed by the frontend.
    /// The last entry is the new user message.
    messages: Vec<(String, String)>,
    /// False if the model is known not to support images.
    see_images: bool,
    /// Agents only: names of the tools it may use.
    #[serde(default)]
    tools: Vec<String>,
    /// Size of the model's context window in tokens; 0 if unknown.
    #[serde(default)]
    context_size: usize,
}

impl ChatRequest {
    /// The new user message. Anything else in last place is rejected, so an
    /// older message is never stored as if the user had just sent it.
    fn user_message(&self) -> Result<&str, String> {
        match self.messages.last() {
            Some((role, content)) if role == "user" && !content.is_empty() => Ok(content),
            _ => Err("no user message to send".into()),
        }
    }
}

/// Providers to try, in order: the selected one, then (only when fallback is
/// on) the others in the saved order. Providers missing from the saved order go
/// last. Empty when the selected provider doesn't exist.
fn provider_chain(
    providers: Vec<db::ProviderRow>,
    selected: i64,
    fallback_order: Option<&str>,
) -> Vec<db::ProviderRow> {
    let (mut chain, mut others): (Vec<_>, Vec<_>) = providers.into_iter().partition(|p| p.id == selected);
    if chain.is_empty() {
        return chain;
    }
    if let Some(order) = fallback_order {
        let ids: Vec<i64> = order.split(',').filter_map(|s| s.trim().parse().ok()).collect();
        others.sort_by_key(|p| ids.iter().position(|id| *id == p.id).unwrap_or(usize::MAX));
        chain.extend(others);
    }
    chain
}

/// `provider_chain` with the saved settings, and each provider's API key.
fn providers_to_try(state: &AppState, selected: i64) -> Result<Vec<(db::ProviderRow, Result<String, String>)>, String> {
    let store = state.lock().unwrap();
    let db = &store.db;
    // Fallback sends the text to other servers, so it is opt-in.
    let fallback_order = if db.get_setting("fallback_enabled")?.as_deref() == Some("1") {
        Some(db.get_setting("fallback_order")?.unwrap_or_default())
    } else {
        None
    };
    let chain: Vec<_> = provider_chain(db.list_providers()?, selected, fallback_order.as_deref())
        .into_iter()
        .map(|p| {
            let api_key = store.dec(&p.api_key_enc);
            (p, api_key)
        })
        .collect();
    if chain.is_empty() { Err("provider not found".into()) } else { Ok(chain) }
}

/// Stands in for the rest of a reply that the user stopped.
const STOPPED: &str = "Stopped.";

#[tauri::command]
async fn chat_send(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    runs: State<'_, Runs>,
    req: ChatRequest,
) -> Result<(), String> {
    let user_message = req.user_message()?;
    let conv_id = req.conversation_id;

    let chain = providers_to_try(&state, req.provider_id)?;
    let (_running, stopper) = runs.begin(conv_id)?;
    {
        let store = state.lock().unwrap();
        store.db.add_message(conv_id, "user", &store.enc(user_message)?)?;
    }

    let mut text = String::new();
    let stats = match Abortable::new(try_providers(&app, &req, chain, &mut text), stopper).await {
        Ok(result) => result?,
        Err(_) => {
            text = format!("{}\n\n{STOPPED}", text.trim_end()).trim_start().to_string();
            providers::ReplyStats::default()
        }
    };

    let store = state.lock().unwrap();
    store.db.add_reply(conv_id, &store.enc(&text)?, stats.tokens, stats.tokens_per_sec)
}

/// Send the conversation to the first provider that works. The reply goes into `text`.
async fn try_providers(
    app: &tauri::AppHandle,
    req: &ChatRequest,
    chain: Vec<(db::ProviderRow, Result<String, String>)>,
    text: &mut String,
) -> Result<providers::ReplyStats, String> {
    let conv_id = req.conversation_id;
    let mut msgs = Vec::new();
    if !req.system_prompt.is_empty() {
        msgs.push(serde_json::json!({ "role": "system", "content": req.system_prompt }));
    }
    msgs.extend(req.messages.iter().map(|(role, content)| images::api_message(role, content, req.see_images)));

    let mut failures: Vec<(String, String)> = Vec::new(); // (provider name, error)
    for (p, api_key) in chain {
        let api_key = match api_key {
            Ok(key) => key,
            Err(e) => {
                failures.push((p.name, format!("could not read the saved API key: {e}")));
                continue;
            }
        };

        if let Some((from, error)) = failures.last() {
            // Check for the model before any chat content is sent.
            let offers_model = providers::fetch_models(&p.base_url, &api_key)
                .await
                .is_ok_and(|models| models.iter().any(|m| m.id == req.model));
            if !offers_model {
                continue;
            }
            let _ = app.emit("chat-fallback", serde_json::json!({
                "conversation_id": conv_id,
                "from": from,
                "error": error,
            }));
        }

        text.clear();
        let mut thinking = false;
        let mut on_event = |event: providers::ChatEvent| match event {
            providers::ChatEvent::Text(delta) => {
                text.push_str(&delta);
                let _ = app.emit("chat-chunk", serde_json::json!({ "conversation_id": conv_id, "delta": delta }));
            }
            providers::ChatEvent::Thinking if !thinking => {
                thinking = true;
                let _ = app.emit("chat-thinking", serde_json::json!({ "conversation_id": conv_id }));
            }
            providers::ChatEvent::Thinking => {}
        };
        let result =
            providers::chat_stream(&p.base_url, &api_key, &req.model, &msgs, req.temperature, None, &mut on_event).await;
        match result {
            Ok(done) => return Ok(done.stats),
            Err(e) => failures.push((p.name, e)),
        }
    }
    // Nothing worked. Report why the provider the user picked failed.
    Err(failures.swap_remove(0).1)
}

/// Like `chat_send`, but the model can use tools. Never falls back to another
/// provider, because the task may include private images and files.
#[tauri::command]
async fn agent_send(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    runs: State<'_, Runs>,
    req: ChatRequest,
) -> Result<(), String> {
    let user_message = req.user_message()?;
    let conv_id = req.conversation_id;
    let (_running, stopper) = runs.begin(conv_id)?;
    let (provider, api_key, image, folder) = {
        let store = state.lock().unwrap();
        let provider =
            store.db.list_providers()?.into_iter().find(|p| p.id == req.provider_id).ok_or("provider not found")?;
        let api_key = store.dec(&provider.api_key_enc)?;
        // Work on the newest image: attached now, or the latest one in the conversation.
        let newest = |content: &str| images::split(content).1.last().map(|url| url.to_string());
        let mut image = newest(user_message);
        if image.is_none() {
            image = store
                .db
                .list_messages(conv_id)?
                .iter()
                .rev()
                .find_map(|m| newest(&store.dec(&m.content_enc).ok()?));
        }
        let folder = store.db.list_conversations()?.into_iter().find(|c| c.id == conv_id).and_then(|c| c.folder);
        let folder = folder
            .filter(|_| req.tools.iter().any(|t| agent::needs_folder(t)))
            .map(|path| open_folder(&app, &path))
            .transpose()?;
        store.db.add_message(conv_id, "user", &store.enc(user_message)?)?;
        (provider, api_key, image, folder)
    };

    let mut thinking = false;
    let mut on_event = |event: agent::AgentEvent| {
        let (name, detail) = match event {
            agent::AgentEvent::Thinking if thinking => return,
            agent::AgentEvent::Thinking => {
                thinking = true;
                ("chat-thinking", serde_json::json!({ "conversation_id": conv_id }))
            }
            agent::AgentEvent::Text(delta) => {
                thinking = false;
                ("chat-chunk", serde_json::json!({ "conversation_id": conv_id, "delta": delta }))
            }
            agent::AgentEvent::Doing(label) => ("agent-doing", serde_json::json!({ "conversation_id": conv_id, "label": label })),
            agent::AgentEvent::Step(label) => {
                thinking = false;
                ("agent-step", serde_json::json!({ "conversation_id": conv_id, "label": label }))
            }
        };
        let _ = app.emit(name, detail);
    };
    let ask = |question: Approval| -> BoxFuture<'static, Answer> {
        let (id, answer) = runs.ask(conv_id);
        let _ = app.emit("agent-approval", serde_json::json!({ "conversation_id": conv_id, "id": id, "question": question }));
        Box::pin(async move { answer.await.unwrap_or(Answer::No) })
    };
    let task = agent::Task {
        base_url: &provider.base_url,
        api_key: &api_key,
        model: &req.model,
        system_prompt: &req.system_prompt,
        temperature: req.temperature,
        messages: &req.messages,
        tools: &req.tools,
        see_images: req.see_images,
        image,
        folder,
        context_size: req.context_size,
    };
    let mut progress = agent::Progress::default();
    let note = match Abortable::new(agent::run(task, &mut progress, &ask, &mut on_event), stopper).await {
        Ok(result) => result?,
        Err(_) => Some(STOPPED.into()),
    };
    let reply = progress.reply(note)?;

    let store = state.lock().unwrap();
    store.db.add_reply(conv_id, &store.enc(&reply)?, progress.stats.tokens, progress.stats.tokens_per_sec)
}

/// Stop the reply being written in a conversation. What is there already is kept.
#[tauri::command]
fn stop_reply(runs: State<Runs>, conversation_id: i64) {
    runs.stop(conversation_id);
}

/// Stop everything, for when the window was reloaded and lost track of it.
#[tauri::command]
fn stop_all_replies(runs: State<Runs>) {
    runs.stop_all();
}

#[tauri::command]
fn answer_approval(runs: State<Runs>, conversation_id: i64, id: u64, answer: String) -> Result<(), String> {
    let answer = match answer.as_str() {
        "once" => Answer::Once,
        "all" => Answer::AllChanges,
        _ => Answer::No,
    };
    runs.answer(conversation_id, id, answer)
}

// Translation

/// Stands in for a conversation id in events and when stopping. Real ids start at 1.
const TRANSLATION: i64 = 0;

#[derive(serde::Deserialize)]
struct TranslateRequest {
    #[serde(rename = "providerId")]
    provider_id: i64,
    model: String,
    prompt: String,
    /// Empty means the model has to detect it.
    from: String,
    to: String,
    text: String,
}

#[derive(serde::Serialize)]
struct Translated {
    text: String,
    tokens_per_sec: Option<f64>,
    /// The new history entry. None if the user stopped it.
    saved: Option<db::TranslationRow>,
}

fn translation_prompt(prompt: &str, from: &str, to: &str) -> String {
    let languages = match from {
        "" => format!("Detect the language of the text and translate it to {to}."),
        _ => format!("Translate from {from} to {to}."),
    };
    format!("{}\n\n{languages}", prompt.trim()).trim_start().to_string()
}

/// Some models write their reasoning into the reply before the actual text.
fn without_thinking(text: &str) -> &str {
    match text.trim_start().strip_prefix("<think>") {
        Some(rest) => rest.split_once("</think>").map_or("", |(_, reply)| reply).trim(),
        None => text.trim(),
    }
}

/// Translate a text and add it to the history. Progress is reported as for `chat_send`.
#[tauri::command]
async fn translate(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    runs: State<'_, Runs>,
    req: TranslateRequest,
) -> Result<Translated, String> {
    let chain = providers_to_try(&state, req.provider_id)?;
    let (_running, stopper) = runs.begin(TRANSLATION)?;
    let chat = ChatRequest {
        provider_id: req.provider_id,
        model: req.model,
        conversation_id: TRANSLATION,
        system_prompt: translation_prompt(&req.prompt, &req.from, &req.to),
        temperature: 0.3,
        messages: vec![("user".into(), req.text.clone())],
        see_images: false,
        tools: Vec::new(),
        context_size: 0,
    };
    let mut text = String::new();
    let result = Abortable::new(try_providers(&app, &chat, chain, &mut text), stopper).await;
    let text = without_thinking(&text).to_string();
    let Ok(stats) = result else { return Ok(Translated { text, tokens_per_sec: None, saved: None }) };
    let stats = stats?;
    if text.is_empty() {
        return Err("The model did not return a translation.".into());
    }

    let store = state.lock().unwrap();
    let (id, created_at) = store.db.add_translation(&req.from, &req.to, &store.enc(&req.text)?, &store.enc(&text)?)?;
    let saved = db::TranslationRow {
        id,
        source_lang: req.from,
        target_lang: req.to,
        source: req.text,
        result: text.clone(),
        created_at,
    };
    Ok(Translated { text, tokens_per_sec: stats.tokens_per_sec, saved: Some(saved) })
}

#[tauri::command]
fn list_translations(state: State<AppState>) -> Result<Vec<db::TranslationRow>, String> {
    let store = state.lock().unwrap();
    let mut rows = store.db.list_translations()?;
    for t in &mut rows {
        for text in [&mut t.source, &mut t.result] {
            *text = store.dec(text).unwrap_or_else(|_| "[This text could not be decrypted]".into());
        }
    }
    Ok(rows)
}

/// None deletes the whole history.
#[tauri::command]
fn delete_translation(state: State<AppState>, id: Option<i64>) -> Result<(), String> {
    state.lock().unwrap().db.delete_translation(id)
}

/// The user's own translator prompt is stored like an assistant of its own kind,
/// so it is encrypted along with the others.
const TRANSLATOR_KIND: &str = "translate";

fn saved_translator(store: &vault::Store) -> Result<Option<db::PersonaRow>, String> {
    Ok(store.db.list_personas()?.into_iter().find(|p| p.kind == TRANSLATOR_KIND))
}

/// None if the built-in prompt is used.
#[tauri::command]
fn translator_prompt(state: State<AppState>) -> Result<Option<String>, String> {
    let store = state.lock().unwrap();
    saved_translator(&store)?.map(|p| store.dec(&p.system_prompt)).transpose()
}

/// None goes back to the built-in prompt.
#[tauri::command]
fn set_translator_prompt(state: State<AppState>, prompt: Option<String>) -> Result<(), String> {
    let store = state.lock().unwrap();
    let id = saved_translator(&store)?.map(|p| p.id);
    match (prompt, id) {
        (Some(prompt), _) => store.db.save_persona(id, TRANSLATOR_KIND, "Translator", &store.enc(&prompt)?, &[]).map(drop),
        (None, Some(id)) => store.db.delete_persona(id),
        (None, None) => Ok(()),
    }
}

// Context size

#[tauri::command]
fn detect_context_size(model: String, provider_metadata: Option<usize>) -> usize {
    context::detect_context_size(&model, provider_metadata)
}

/// Manual per-model context-window override. `tokens == 0` clears the override
/// so automatic detection applies again. Stored in settings as
/// `ctx_override:<model id>`.
#[tauri::command]
fn set_context_override(state: State<'_, AppState>, model: String, tokens: usize) -> Result<(), String> {
    let store = state.lock().unwrap();
    let db = &store.db;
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

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let app_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&app_dir).map_err(|e| e.to_string())?;

            let db_path = app_dir.join("lmchat.db");
            let database = db::Db::open(&db_path)?;

            app.manage(Mutex::new(vault::Store::new(database)?));
            app.manage(Runs::default());

            if let Some(window) = app.get_webview_window("main") {
                recovery::watch(&window)?;
            }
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
            agent_send,
            stop_reply,
            stop_all_replies,
            answer_approval,
            choose_folder,
            translate,
            list_translations,
            delete_translation,
            translator_prompt,
            set_translator_prompt,
            list_tools,
            list_personas,
            save_persona,
            delete_persona,
            save_image,
            detect_context_size,
            set_context_override,
            trim_messages,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(id: i64) -> db::ProviderRow {
        db::ProviderRow {
            id,
            name: format!("p{id}"),
            base_url: String::new(),
            api_key_enc: String::new(),
            kind: String::new(),
        }
    }

    fn chain_ids(selected: i64, order: Option<&str>) -> Vec<i64> {
        let providers = (1..=4).map(provider).collect();
        provider_chain(providers, selected, order).iter().map(|p| p.id).collect()
    }

    /// Same shape as `ChatRequestPayload` in src/lib/api.ts.
    fn request(messages: serde_json::Value) -> ChatRequest {
        serde_json::from_value(serde_json::json!({
            "providerId": 1,
            "model": "m",
            "conversationId": 2,
            "systemPrompt": "",
            "temperature": 0.7,
            "messages": messages,
            "seeImages": true,
        }))
        .expect("frontend payload should deserialize")
    }

    #[test]
    fn translation_text() {
        assert_eq!(translation_prompt(" You translate. ", "", "English"), "You translate.\n\nDetect the language of the text and translate it to English.");
        assert_eq!(translation_prompt("", "Spanish", "German"), "Translate from Spanish to German.");
        assert_eq!(without_thinking("\n<think>\nhmm</think>\n\nHello\n"), "Hello");
        assert_eq!(without_thinking("<think>unfinished"), "");
        assert_eq!(without_thinking(" a <think> b "), "a <think> b");
    }

    #[test]
    fn chat_request_takes_new_message_from_last_entry() {
        let req = request(serde_json::json!([["user", "a"], ["assistant", "b"], ["user", "c"]]));
        assert_eq!((req.provider_id, req.conversation_id), (1, 2));
        assert_eq!(req.user_message(), Ok("c"));
    }

    #[test]
    fn chat_request_rejects_missing_user_message() {
        assert!(request(serde_json::json!([])).user_message().is_err());
        assert!(request(serde_json::json!([["user", "a"], ["assistant", "b"]])).user_message().is_err());
    }

    #[test]
    fn only_selected_provider_without_fallback() {
        assert_eq!(chain_ids(2, None), [2]);
    }

    #[test]
    fn fallback_follows_saved_order() {
        // 9 was deleted; 3 was added after the order was saved.
        assert_eq!(chain_ids(2, Some("4,9,2,1")), [2, 4, 1, 3]);
        assert_eq!(chain_ids(2, Some("")), [2, 1, 3, 4]);
    }

    #[test]
    fn unknown_provider_gives_empty_chain() {
        assert!(chain_ids(7, Some("1,2")).is_empty());
    }
}
