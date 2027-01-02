mod agent;
mod agent_tools;
mod backup;
mod cherry;
mod context;
mod crypto;
mod db;
mod exchange;
mod folder_tools;
mod images;
mod inspect;
mod keychain;
mod links;
mod prices;
mod providers;
mod recovery;
mod repeats;
mod responses;
mod runs;
mod sealed;
mod servers;
mod spelling;
mod sync;
mod terminal;
#[cfg(windows)]
mod title_bar;
#[cfg(windows)]
mod tray;
mod vault;

use folder_tools::{Answer, Approval, Folder};
use futures_util::future::{Abortable, BoxFuture};
use prices::{Price, PriceList};
use runs::Runs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{Emitter, Manager, State};
use zeroize::Zeroizing;

type AppState = Mutex<vault::Store>;

// Providers

/// What the window gets to know about a provider. The API key is not part of it.
#[derive(serde::Serialize)]
struct ProviderInfo {
    id: i64,
    name: String,
    base_url: String,
    kind: String,
    /// See `Store::key_protection`.
    key: &'static str,
    /// Others could read along on the way to this server.
    exposed: bool,
}

#[tauri::command]
fn list_providers(state: State<AppState>) -> Result<Vec<ProviderInfo>, String> {
    let store = state.lock().unwrap();
    let info = |p: db::ProviderRow| ProviderInfo {
        key: store.key_protection(&p.api_key_enc),
        exposed: providers::is_exposed(&p.base_url),
        id: p.id,
        name: p.name,
        base_url: p.base_url,
        kind: p.kind,
    };
    Ok(store.db.list_providers()?.into_iter().map(info).collect())
}

#[tauri::command]
fn is_exposed(base_url: String) -> bool {
    providers::is_exposed(&base_url)
}

/// On Linux the system may ask the user to unlock the keyring. Call this before locking the
/// store to work with API keys, or everything else has to wait for the answer as well.
async fn open_keyring(needed: bool) {
    if needed {
        let _ = tauri::async_runtime::spawn_blocking(keychain::open).await;
    }
}

/// For reading saved API keys.
async fn open_keyring_to_read(state: &AppState) -> Result<(), String> {
    let needed = state.lock().unwrap().reads_keyring()?;
    open_keyring(needed).await;
    Ok(())
}

/// For saving an API key. With a passphrase the keyring is not used.
async fn open_keyring_to_save(state: &AppState, api_key: &str) {
    let needed = !api_key.is_empty() && !state.lock().unwrap().status().enabled;
    open_keyring(needed).await;
}

#[tauri::command]
async fn add_provider(
    state: State<'_, AppState>,
    name: String,
    base_url: String,
    api_key: String,
    kind: String,
) -> Result<i64, String> {
    open_keyring_to_save(&state, &api_key).await;
    let store = state.lock().unwrap();
    let enc_val = store.enc_key(&api_key)?;
    store.db.add_provider(&name, &base_url, &enc_val, &kind)
}

#[tauri::command]
async fn update_provider(
    state: State<'_, AppState>,
    id: i64,
    name: String,
    base_url: String,
    api_key: String,
    kind: String,
) -> Result<(), String> {
    open_keyring_to_save(&state, &api_key).await;
    let store = state.lock().unwrap();
    let enc_val = store.enc_key(&api_key)?;
    // The form doesn't show the saved key. Left blank, it stays as it is.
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

/// The API key of a provider, to test it and list its models. Empty if there is none.
#[tauri::command]
async fn provider_api_key(state: State<'_, AppState>, id: i64) -> Result<String, String> {
    open_keyring_to_read(&state).await?;
    let store = state.lock().unwrap();
    let providers = store.db.list_providers()?;
    let p = providers
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "provider not found".to_string())?;
    store.dec_key(&p.api_key_enc)
}

#[tauri::command]
async fn test_connection(base_url: String, api_key: String) -> Result<usize, String> {
    providers::test_connection(&base_url, &api_key).await
}

#[tauri::command]
async fn fetch_models(state: State<'_, AppState>, base_url: String, api_key: String) -> Result<Vec<providers::ModelInfo>, String> {
    let models = providers::fetch_models(&base_url, &api_key).await;
    let list = PriceList::load(&state.lock().unwrap().db);
    Ok(add_listed(models?, &list, &base_url))
}

/// Most services don't say what their models can do. The price list does.
fn add_listed(mut models: Vec<providers::ModelInfo>, list: &PriceList, base_url: &str) -> Vec<providers::ModelInfo> {
    for m in &mut models {
        if let Some(listed) = list.find(base_url, &m.id) {
            m.context_length = m.context_length.or(listed.context);
            m.vision = m.vision.or(Some(listed.vision));
        }
    }
    models
}

// Prices

fn find_provider(store: &vault::Store, id: i64) -> Result<db::ProviderRow, String> {
    store.db.list_providers()?.into_iter().find(|p| p.id == id).ok_or_else(|| "provider not found".into())
}

#[derive(serde::Serialize)]
struct PriceListInfo {
    /// 0 if it was never downloaded.
    fetched_at: i64,
    models: usize,
}

#[tauri::command]
fn price_list_info(state: State<AppState>) -> PriceListInfo {
    let list = PriceList::load(&state.lock().unwrap().db);
    PriceListInfo { fetched_at: list.fetched_at, models: list.models() }
}

#[tauri::command]
async fn refresh_price_list(state: State<'_, AppState>) -> Result<PriceListInfo, String> {
    let list = PriceList::download().await?;
    list.save(&state.lock().unwrap().db)?;
    Ok(PriceListInfo { fetched_at: list.fetched_at, models: list.models() })
}

#[derive(serde::Serialize)]
struct ModelPrice {
    #[serde(flatten)]
    price: Price,
    source: &'static str, // own | local | list
}

/// None if the price is not known.
#[tauri::command]
fn model_price(state: State<AppState>, provider_id: i64, model: String) -> Result<Option<ModelPrice>, String> {
    let store = state.lock().unwrap();
    let provider = find_provider(&store, provider_id)?;
    Ok(prices::price_of(&store.db, &provider, &model).map(|(price, source)| ModelPrice { price, source }))
}

/// None goes back to the price from the list.
#[tauri::command]
fn set_model_price(state: State<AppState>, provider_id: i64, model: String, price: Option<Price>) -> Result<(), String> {
    prices::set_own(&state.lock().unwrap().db, provider_id, &model, price)
}

/// Estimated spending in US dollars this month, and in total.
#[tauri::command]
fn spending(state: State<AppState>) -> Result<(f64, f64), String> {
    state.lock().unwrap().db.spending()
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

/// Changes only the fields that are given.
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
    // The window sends all settings of a chat at once. Encrypted again, the same text looks changed.
    let before = store.db.list_conversations()?.into_iter().find(|c| c.id == id).map(|c| store.dec(&c.system_prompt)).transpose()?;
    let sp_enc = system_prompt.filter(|s| before.as_ref() != Some(s)).map(|s| store.enc(&s)).transpose()?;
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

/// Open a link from a reply in the user's browser.
#[tauri::command]
async fn open_link(address: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || links::open(&address)).await.map_err(|e| e.to_string())?
}

/// Open a folder for an agent to work in.
fn open_folder(app: &tauri::AppHandle, path: &str) -> Result<Folder, String> {
    // The system itself, installed programs, and our own data, which includes the API keys.
    let mut private: Vec<PathBuf> = if cfg!(windows) {
        ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect()
    } else {
        ["/bin", "/boot", "/dev", "/etc", "/lib", "/opt", "/proc", "/root", "/sbin", "/snap", "/sys", "/usr", "/var/lib", "/var/log"].map(PathBuf::from).into()
    };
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

/// Which steps an agent has to ask about: `ask` (all of them), `auto` (not the safe ones, but
/// every git command) or `auto_git` (not the git commands that only look either).
#[tauri::command]
fn set_approval(state: State<AppState>, id: i64, approval: String) -> Result<(), String> {
    if !["ask", "auto", "auto_git"].contains(&approval.as_str()) {
        return Err("unknown setting".into());
    }
    state.lock().unwrap().db.set_approval(id, &approval)
}

/// Whether an agent plans or acts on the next message.
#[tauri::command]
fn set_stage(state: State<AppState>, id: i64, stage: String) -> Result<(), String> {
    if !["act", "plan"].contains(&stage.as_str()) {
        return Err("unknown setting".into());
    }
    state.lock().unwrap().db.set_stage(id, &stage)
}

/// The model an agent plans with. It acts with the conversation's usual one.
#[tauri::command]
fn set_plan_model(state: State<AppState>, id: i64, provider_id: i64, model: String) -> Result<(), String> {
    state.lock().unwrap().db.set_plan_model(id, provider_id, &model)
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
    cost: Option<f64>,
    stage: Option<String>,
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
            cost: r.cost,
            stage: r.stage,
        })
        .collect())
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

// Import from Cherry Studio

#[derive(serde::Serialize)]
struct CherryFound {
    /// Its database file
    path: String,
    #[serde(flatten)]
    found: cherry::Found,
}

/// See what could be imported, from this file or from where Cherry Studio usually keeps it.
/// None if it is not there.
#[tauri::command]
async fn cherry_look(app: tauri::AppHandle, path: Option<String>) -> Result<Option<CherryFound>, String> {
    in_background(move || {
        let Some(path) = path.map(PathBuf::from).or_else(cherry::find) else { return Ok(None) };
        let before = app.state::<AppState>().lock().unwrap().db.imported()?;
        let found = cherry::Cherry::open(&path)?.look(&before)?;
        Ok(Some(CherryFound { path: path.display().to_string(), found }))
    })
    .await
}

/// Let the user pick Cherry Studio's database. None if they cancel.
#[tauri::command]
async fn cherry_choose(window: tauri::WebviewWindow) -> Option<String> {
    let picker = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("Choose cherrystudio.sqlite, in the Data folder of Cherry Studio")
        .add_filter("Cherry Studio database", &["sqlite"]);
    Some(picker.pick_file().await?.path().display().to_string())
}

#[derive(serde::Serialize)]
struct Imported {
    chats: usize,
    translations: usize,
}

#[tauri::command]
async fn cherry_import(app: tauri::AppHandle, path: String, chats: bool, translations: bool) -> Result<Imported, String> {
    in_background(move || {
        let state = app.state::<AppState>();
        let cherry = cherry::Cherry::open(Path::new(&path))?;
        let before = state.lock().unwrap().db.imported()?;
        let mut done = Imported { chats: 0, translations: 0 };
        if translations {
            done.translations = state.lock().unwrap().import_translations(&cherry.translations()?)?;
        }
        if chats {
            let ids: Vec<String> = cherry.chats()?.into_iter().filter(|id| !before.contains(id)).collect();
            let (mut batch, mut size) = (Vec::new(), 0);
            for (i, id) in ids.iter().enumerate() {
                // `look` told the user about chats that can't be read.
                if let Ok(Some(chat)) = cherry.chat(id, true) {
                    size += chat.messages.iter().map(|m| m.text.len()).sum::<usize>();
                    batch.push((id.clone(), chat));
                }
                // Saving each one on its own would be slow, all at once could need a lot of memory.
                if batch.len() == 50 || size > 32 * 1024 * 1024 || i + 1 == ids.len() {
                    done.chats += state.lock().unwrap().import_chats(&batch)?;
                    (batch, size) = (Vec::new(), 0);
                    let _ = app.emit("import-progress", serde_json::json!({ "done": i + 1, "total": ids.len() }));
                }
            }
        }
        Ok(done)
    })
    .await
}

/// For work that would freeze the window.
async fn in_background<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())?
}

// Vault

#[tauri::command]
fn vault_status(state: State<AppState>) -> vault::VaultStatus {
    state.lock().unwrap().status()
}

#[tauri::command]
fn vault_skip(state: State<AppState>) -> Result<(), String> {
    state.lock().unwrap().asked()
}

#[tauri::command]
async fn vault_setup(state: State<'_, AppState>, passphrase: String) -> Result<(), String> {
    let passphrase = Zeroizing::new(passphrase);
    open_keyring_to_read(&state).await?;
    state.lock().unwrap().setup(&passphrase)
}

/// Returns a notice to show the user, if there is one.
#[tauri::command]
fn vault_unlock(state: State<AppState>, passphrase: String) -> Result<Option<String>, String> {
    state.lock().unwrap().unlock(&Zeroizing::new(passphrase))
}

/// Where unsent text waits, encrypted, while the vault is locked.
const UNSENT: &str = "unsent";

/// Lock the vault and keep `unsent`, the text that was typed but not sent. Replies are
/// stopped, except without `force`: then nothing happens while one is being written.
/// Returns whether the vault is locked now.
#[tauri::command]
async fn vault_lock(state: State<'_, AppState>, runs: State<'_, Runs>, unsent: String, force: bool) -> Result<bool, String> {
    let status = state.lock().unwrap().status();
    if !status.enabled {
        return Err("encryption is not enabled".into());
    }
    if !status.unlocked {
        return Ok(true);
    }
    if !force && runs.is_writing() {
        return Ok(false);
    }
    runs.stop_all();
    // Wait until the parts that are there have been saved, which needs the key.
    for _ in 0..100 {
        if runs.is_idle() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let mut store = state.lock().unwrap();
    let kept = store.enc(&unsent).and_then(|value| store.db.set_setting(UNSENT, &value));
    store.lock();
    kept.map(|()| true)
}

/// The unsent text from before the vault was locked, once.
#[tauri::command]
fn take_unsent(state: State<AppState>) -> Result<String, String> {
    let store = state.lock().unwrap();
    let unsent = store.dec(&store.db.get_setting(UNSENT)?.unwrap_or_default())?;
    if !unsent.is_empty() {
        store.db.set_setting(UNSENT, "")?;
    }
    Ok(unsent)
}

#[tauri::command]
fn vault_change(state: State<AppState>, old_passphrase: String, new_passphrase: String) -> Result<(), String> {
    let (old, new) = (Zeroizing::new(old_passphrase), Zeroizing::new(new_passphrase));
    state.lock().unwrap().change(&old, &new)
}

#[tauri::command]
async fn vault_disable(state: State<'_, AppState>, passphrase: String) -> Result<(), String> {
    let passphrase = Zeroizing::new(passphrase);
    // From now on the system protects the API keys.
    open_keyring(true).await;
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
    #[serde(default)]
    stage: agent::Stage,
    /// What the user typed, if that was a command such as /review. The new message has
    /// what the command stands for.
    #[serde(default)]
    typed: Option<String>,
}

impl ChatRequest {
    /// The new user message, as it is stored. Anything else in last place is rejected, so
    /// an older message is never stored as if the user had just sent it.
    fn user_message(&self) -> Result<&str, String> {
        match self.messages.last() {
            Some((role, content)) if role == "user" && !content.is_empty() => Ok(self.typed.as_deref().unwrap_or(content)),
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

/// A provider to send a chat to.
#[derive(Clone)]
struct Candidate {
    row: db::ProviderRow,
    api_key: Result<String, String>,
    /// None if not known.
    price: Option<Price>,
}

/// `provider_chain` with the saved settings, API keys and prices.
fn providers_to_try(state: &AppState, selected: i64, model: &str) -> Result<Vec<Candidate>, String> {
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
        .map(|row| Candidate {
            api_key: store.dec_key(&row.api_key_enc),
            price: prices::price_of(db, &row, model).map(|(price, _)| price),
            row,
        })
        .collect();
    if chain.is_empty() { Err("provider not found".into()) } else { Ok(chain) }
}

/// Stands in for the rest of a reply that the user stopped.
const STOPPED: &str = "Stopped.";

/// A chat reply that is being written. Kept outside of `try_providers`, so nothing is
/// lost if the user stops it.
#[derive(Default)]
struct Draft {
    text: String,
    price: Option<Price>,
    /// An estimate until the reply is complete.
    usage: providers::Usage,
}

impl Draft {
    /// In US dollars. None if the price is not known.
    fn cost(&self) -> Option<f64> {
        self.price.map(|p| p.cost(&self.usage))
    }
}

#[tauri::command]
async fn chat_send(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    runs: State<'_, Runs>,
    req: ChatRequest,
) -> Result<(), String> {
    let user_message = req.user_message()?;
    let conv_id = req.conversation_id;

    open_keyring_to_read(&state).await?;
    let chain = providers_to_try(&state, req.provider_id, &req.model)?;
    let (_running, stopper) = runs.begin(conv_id)?;
    {
        let store = state.lock().unwrap();
        store.db.add_message(conv_id, "user", &store.enc(user_message)?)?;
    }

    let mut draft = Draft::default();
    let stats = match Abortable::new(try_providers(&app, &req, chain, &mut draft), stopper).await {
        Ok(result) => result?,
        Err(_) => {
            draft.text = format!("{}\n\n{STOPPED}", draft.text.trim_end()).trim_start().to_string();
            providers::ReplyStats::default()
        }
    };

    let store = state.lock().unwrap();
    store.db.add_spending(draft.cost().unwrap_or(0.0))?;
    store.db.add_reply(conv_id, &store.enc(&draft.text)?, stats.tokens, stats.tokens_per_sec, draft.cost(), None)
}

/// Send the conversation to the first provider that works. The reply goes into `draft`.
async fn try_providers(
    app: &tauri::AppHandle,
    req: &ChatRequest,
    chain: Vec<Candidate>,
    draft: &mut Draft,
) -> Result<providers::ReplyStats, String> {
    let conv_id = req.conversation_id;
    let mut msgs = Vec::new();
    if !req.system_prompt.is_empty() {
        msgs.push(serde_json::json!({ "role": "system", "content": req.system_prompt }));
    }
    msgs.extend(req.messages.iter().map(|(role, content)| images::api_message(role, content, req.see_images)));

    let mut failures: Vec<(String, String)> = Vec::new(); // (provider name, error)
    for Candidate { row: p, api_key, price } in chain {
        let api_key = match api_key {
            Ok(key) => key,
            Err(e) => {
                failures.push((p.name, e));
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

        let usage = providers::Usage { input: providers::estimate_input(&msgs), ..Default::default() };
        *draft = Draft { text: String::new(), price, usage };
        let mut thinking = false;
        let mut on_event = |event: providers::ChatEvent| {
            draft.usage.output += 1; // about one token at a time
            match event {
                providers::ChatEvent::Text(delta) => {
                    draft.text.push_str(&delta);
                    let _ = app.emit("chat-chunk", serde_json::json!({ "conversation_id": conv_id, "delta": delta }));
                }
                providers::ChatEvent::Thinking if !thinking => {
                    thinking = true;
                    let _ = app.emit("chat-thinking", serde_json::json!({ "conversation_id": conv_id }));
                }
                providers::ChatEvent::Thinking => {}
            }
        };
        let result =
            providers::chat_stream(&p.base_url, &api_key, &req.model, &msgs, req.temperature, None, &mut on_event).await;
        match result {
            Ok(done) => {
                draft.usage = done.usage;
                return Ok(done.stats);
            }
            Err(e) => failures.push((p.name, e)),
        }
    }
    // Nothing worked. Report why the provider the user picked failed.
    Err(failures.swap_remove(0).1)
}

/// The model that takes over from an agent that is stuck, as saved in the settings.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct FallbackModel {
    provider_id: i64,
    model: String,
    /// What the provider said about it when the user picked it.
    context_length: Option<usize>,
    vision: Option<bool>,
}

/// None if the user has not picked one, or the agent uses it already.
fn agent_fallback(store: &vault::Store, req: &ChatRequest) -> Result<Option<agent::Model>, String> {
    let saved = store.db.get_setting("agent_fallback")?.unwrap_or_default();
    let Ok(f) = serde_json::from_str::<FallbackModel>(&saved) else { return Ok(None) };
    if f.model.is_empty() || (f.provider_id, f.model.as_str()) == (req.provider_id, req.model.as_str()) {
        return Ok(None);
    }
    // The provider may have been deleted since.
    let Ok(provider) = find_provider(store, f.provider_id) else { return Ok(None) };
    let list = PriceList::load(&store.db);
    let listed = list.find(&provider.base_url, &f.model);
    let own_context = store.db.get_setting(&format!("ctx_override:{}", f.model))?.and_then(|n| n.parse().ok()).filter(|n| *n > 0);
    let context = own_context.or(f.context_length).or(listed.and_then(|l| l.context));
    Ok(Some(agent::Model {
        api_key: store.dec_key(&provider.api_key_enc)?,
        price: prices::price_of(&store.db, &provider, &f.model).map(|(price, _)| price),
        see_images: f.vision.or(listed.map(|l| l.vision)).unwrap_or(false),
        context_size: context::detect_context_size(&f.model, context),
        provider: provider.name,
        base_url: provider.base_url,
        name: f.model,
    }))
}

/// Like `chat_send`, but the model can use tools. A task may include private images and
/// files, so only the fallback model that the user picked for agents is ever used.
#[tauri::command]
async fn agent_send(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    runs: State<'_, Runs>,
    req: ChatRequest,
) -> Result<(), String> {
    let user_message = req.user_message()?;
    let conv_id = req.conversation_id;
    open_keyring_to_read(&state).await?;
    let (_running, stopper) = runs.begin(conv_id)?;
    let (model, fallback, pictures, folder, auto) = {
        let store = state.lock().unwrap();
        let provider = find_provider(&store, req.provider_id)?;
        let model = agent::Model {
            api_key: store.dec_key(&provider.api_key_enc)?,
            price: prices::price_of(&store.db, &provider, &req.model).map(|(price, _)| price),
            see_images: req.see_images,
            context_size: req.context_size,
            provider: provider.name,
            base_url: provider.base_url,
            name: req.model.clone(),
        };
        let fallback = agent_fallback(&store, &req)?;
        // The newest pictures: attached now, or the latest ones in the conversation.
        let pictures_in = |content: &str| images::split(content).1.iter().map(|url| url.to_string()).collect::<Vec<_>>();
        let mut pictures = pictures_in(user_message);
        if pictures.is_empty() {
            let earlier = store.db.list_messages(conv_id)?;
            pictures = earlier.iter().rev().filter_map(|m| store.dec(&m.content_enc).ok()).map(|text| pictures_in(&text)).find(|p| !p.is_empty()).unwrap_or_default();
        }
        let chat = store.db.list_conversations()?.into_iter().find(|c| c.id == conv_id).ok_or("this task was deleted")?;
        let auto = match chat.approval.as_str() {
            "auto" => agent::Auto::Safe,
            "auto_git" => agent::Auto::SafeAndGit,
            _ => agent::Auto::None,
        };
        let folder = chat
            .folder
            .filter(|_| req.tools.iter().any(|t| agent::needs_folder(t)))
            .map(|path| open_folder(&app, &path))
            .transpose()?;
        store.db.add_message(conv_id, "user", &store.enc(user_message)?)?;
        (model, fallback, pictures, folder, auto)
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
        model,
        fallback,
        system_prompt: &req.system_prompt,
        temperature: req.temperature,
        messages: &req.messages,
        tools: &req.tools,
        pictures,
        folder,
        auto,
        stage: req.stage,
    };
    let mut progress = agent::Progress::default();
    let note = match Abortable::new(agent::run(task, &mut progress, &ask, &mut on_event), stopper).await {
        Ok(result) => result?,
        Err(_) => Some(STOPPED.into()),
    };
    // One that ended early is not a plan to carry out.
    let stage = (req.stage == agent::Stage::Plan && note.is_none()).then_some("plan");
    let reply = progress.reply(note)?;

    let store = state.lock().unwrap();
    store.db.add_spending(progress.cost().unwrap_or(0.0))?;
    store.db.add_reply(conv_id, &store.enc(&reply)?, progress.stats.tokens, progress.stats.tokens_per_sec, progress.cost(), stage)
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
        "all" => Answer::All,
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
    #[serde(rename = "contextSize")]
    context_size: usize,
}

#[derive(serde::Serialize)]
struct Translated {
    text: String,
    tokens_per_sec: Option<f64>,
    cost: Option<f64>,
    /// The new history entry. None if the translation is not complete.
    saved: Option<db::TranslationRow>,
    /// Why only the beginning of a long text is there
    problem: Option<String>,
}

/// Long texts are translated in parts of this many tokens, because a model can only read and
/// write so much at once, and small ones begin to skip sentences long before that.
const TRANSLATION_PART: usize = 2500;

/// What is done of a translation. Kept outside of `translate_parts`, so nothing is lost when the user stops it.
#[derive(Default)]
struct Translating {
    done: String,
    /// The part that is being written
    draft: Draft,
    cost: Option<f64>,
    tokens: i64,
    seconds: f64,
}

impl Translating {
    fn add_cost(&mut self) {
        let cost = std::mem::take(&mut self.draft).cost();
        self.cost = cost.map_or(self.cost, |c| Some(c + self.cost.unwrap_or(0.0)));
    }
}

async fn translate_parts(app: &tauri::AppHandle, mut chat: ChatRequest, chain: Vec<Candidate>, parts: &[&str], so_far: &mut Translating) -> Result<(), String> {
    for (i, part) in parts.iter().enumerate() {
        if parts.len() > 1 {
            let _ = app.emit("translation-part", serde_json::json!({ "part": i + 1, "parts": parts.len(), "done": so_far.done }));
        }
        chat.messages = vec![("user".into(), part.trim().into())];
        let stats = try_providers(app, &chat, chain.clone(), &mut so_far.draft).await?;
        let text = without_thinking(&so_far.draft.text);
        if text.is_empty() {
            return Err("The model did not return a translation.".into());
        }
        so_far.done.push_str(text);
        if i + 1 < parts.len() {
            // The space between the parts, which models leave out
            so_far.done.push_str(&part[part.trim_end().len()..]);
        }
        if let (Some(tokens), Some(speed)) = (stats.tokens, stats.tokens_per_sec.filter(|s| *s > 0.0)) {
            so_far.tokens += tokens;
            so_far.seconds += tokens as f64 / speed;
        }
        so_far.add_cost();
    }
    Ok(())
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
    open_keyring_to_read(&state).await?;
    let chain = providers_to_try(&state, req.provider_id, &req.model)?;
    let (_running, stopper) = runs.begin(TRANSLATION)?;
    // The model has to read a part and write one that can be longer.
    let size = if req.context_size > 0 { TRANSLATION_PART.min((req.context_size / 4).max(200)) } else { TRANSLATION_PART };
    let parts = context::split_text(&req.text, size);
    let chat = ChatRequest {
        provider_id: req.provider_id,
        model: req.model,
        conversation_id: TRANSLATION,
        system_prompt: translation_prompt(&req.prompt, &req.from, &req.to),
        temperature: 0.3,
        messages: Vec::new(),
        see_images: false,
        tools: Vec::new(),
        context_size: 0,
        stage: agent::Stage::Act,
        typed: None,
    };
    let mut so_far = Translating::default();
    let result = Abortable::new(translate_parts(&app, chat, chain, &parts, &mut so_far), stopper).await;
    if result.is_err() {
        // The user stopped it. What was written of the current part is shown as well.
        so_far.done.push_str(without_thinking(&so_far.draft.text));
        so_far.add_cost();
    }
    let Translating { done: text, cost, tokens, seconds, .. } = so_far;
    let store = state.lock().unwrap();
    store.db.add_spending(cost.unwrap_or(0.0))?;
    let tokens_per_sec = (seconds > 0.0).then(|| tokens as f64 / seconds);
    match result {
        Ok(Ok(())) => {}
        Ok(Err(e)) if text.is_empty() => return Err(e),
        other => return Ok(Translated { text, tokens_per_sec: None, cost, saved: None, problem: other.ok().and_then(Result::err) }),
    }
    let (id, created_at) = store.db.add_translation(&req.from, &req.to, &store.enc(&req.text)?, &store.enc(&text)?)?;
    let saved = db::TranslationRow {
        id,
        source_lang: req.from,
        target_lang: req.to,
        source: req.text,
        result: text.clone(),
        created_at,
    };
    Ok(Translated { text, tokens_per_sec, cost, saved: Some(saved), problem: None })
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

/// The context size the user typed in for a model. 0 goes back to detecting it.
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

/// Earlier versions saved API keys as plain text while encryption was off.
async fn protect_saved_keys(app: tauri::AppHandle) {
    let work = async {
        let needed = app.state::<AppState>().lock().unwrap().has_plain_keys()?;
        open_keyring(needed).await;
        let app = app.clone();
        in_background(move || app.state::<AppState>().lock().unwrap().protect_keys()).await
    };
    if let Err(e) = work.await {
        eprintln!("saved API keys could not be protected: {e}");
    }
}

pub fn run() {
    let builder = tauri::Builder::default();
    // Starting LM Chat again opens the window of the one that is in the system tray.
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| tray::open(app))).on_window_event(|window, event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            tray::on_close(window, api);
        }
    });
    builder
        .setup(|app| {
            let app_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&app_dir).map_err(|e| e.to_string())?;
            // On Linux, other users of the computer could look into new folders.
            #[cfg(unix)]
            std::fs::set_permissions(&app_dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;

            let db_path = app_dir.join("lmchat.db");
            let database = db::Db::open(&db_path)?;

            app.manage(Mutex::new(vault::Store::new(database)?));
            app.manage(Runs::default());
            app.manage(sync::Syncing::default());
            tauri::async_runtime::spawn(protect_saved_keys(app.handle().clone()));
            tauri::async_runtime::spawn(backup::watch(app.handle().clone()));
            tauri::async_runtime::spawn(sync::resume(app.handle().clone()));

            if let Some(window) = app.get_webview_window("main") {
                recovery::watch(&window)?;
                #[cfg(windows)]
                let _ = title_bar::paint(&window);
            }
            #[cfg(windows)]
            if let Err(e) = tray::start(app.handle()) {
                eprintln!("no icon in the system tray: {e}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_providers,
            add_provider,
            update_provider,
            delete_provider,
            provider_api_key,
            is_exposed,
            test_connection,
            fetch_models,
            price_list_info,
            refresh_price_list,
            model_price,
            set_model_price,
            spending,
            list_conversations,
            add_conversation,
            patch_conversation,
            delete_conversation,
            list_messages,
            get_setting,
            set_setting,
            cherry_look,
            cherry_choose,
            cherry_import,
            vault_status,
            vault_skip,
            vault_setup,
            vault_unlock,
            vault_lock,
            take_unsent,
            vault_change,
            vault_disable,
            chat_send,
            agent_send,
            stop_reply,
            stop_all_replies,
            answer_approval,
            choose_folder,
            set_approval,
            set_stage,
            set_plan_model,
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
            open_link,
            detect_context_size,
            set_context_override,
            trim_messages,
            backup::backup_status,
            backup::backup_new_code,
            backup::backup_save_code,
            backup::backup_code,
            backup::backup_choose_folder,
            backup::backup_set_auto,
            backup::backup_now,
            backup::backup_export,
            backup::backup_choose_file,
            backup::backup_look,
            backup::backup_import,
            sync::sync_status,
            sync::sync_set_on,
            sync::sync_set_keys,
            sync::sync_pair,
            sync::sync_stop_pairing,
            sync::sync_forget,
            #[cfg(windows)]
            title_bar::title_bar_set,
            #[cfg(windows)]
            tray::tray_set_on,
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
    fn a_command_is_stored_as_it_was_typed() {
        let mut req = request(serde_json::json!([["user", "Review the changes."]]));
        assert_eq!((req.stage, req.user_message()), (agent::Stage::Act, Ok("Review the changes.")));
        req.typed = Some("/review".into());
        assert_eq!((req.user_message(), req.messages[0].1.as_str()), (Ok("/review"), "Review the changes."));
        let stages = serde_json::json!(["act", "plan", "look"]);
        assert_eq!(serde_json::from_value::<Vec<agent::Stage>>(stages).unwrap(), [agent::Stage::Act, agent::Stage::Plan, agent::Stage::Look]);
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
    fn the_fallback_model_for_agents() {
        let tmp = db::TempDb::new("fallback");
        let store = vault::Store::new(tmp.open()).unwrap();
        let id = store.db.add_provider("Cloud", "https://ai.example/v1", "sk-key", "openai").unwrap();
        let req = request(serde_json::json!([["user", "a"]]));
        assert_eq!((req.provider_id, id), (1, 1));
        let pick = |setting: &str| {
            store.db.set_setting("agent_fallback", setting).unwrap();
            agent_fallback(&store, &req).unwrap()
        };
        let model = pick(r#"{"providerId":1,"model":"big","contextLength":50000,"vision":null}"#).unwrap();
        assert_eq!((model.name.as_str(), model.provider.as_str(), model.api_key.as_str()), ("big", "Cloud", "sk-key"));
        assert_eq!((model.context_size, model.see_images, model.price), (50_000, false, None));
        store.db.set_setting("ctx_override:big", "9000").unwrap();
        assert_eq!(pick(r#"{"providerId":1,"model":"big","contextLength":50000,"vision":true}"#).unwrap().context_size, 9000);
        for none in ["", r#"{"providerId":1,"model":""}"#, r#"{"providerId":1,"model":"m"}"#, r#"{"providerId":7,"model":"big"}"#] {
            assert!(pick(none).is_none(), "{none}");
        }
    }

    #[test]
    fn unknown_provider_gives_empty_chain() {
        assert!(chain_ids(7, Some("1,2")).is_empty());
    }
}
