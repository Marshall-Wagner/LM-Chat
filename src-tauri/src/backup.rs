// Backup files: those the user saves, and one a day on its own in a folder of their choice.
// They are encrypted with a code of 30 digits, which the user writes down.

use crate::db::now_ms;
use crate::exchange::{self, Counts, From, Record};
use crate::sealed::{self, Sealer, Unsealer};
use crate::vault::Store;
use crate::{crypto, in_background, open_keyring_to_read, open_keyring_to_save, AppState};
use serde::Serialize;
use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{Emitter, Manager, State};

/// The secret with the code
const CODE: &str = "backup_code";

// Settings
const AUTO: &str = "backup_auto";
const FOLDER: &str = "backup_folder";
/// When the last automatic one was made, and what the database looked like then
const LAST: &str = "backup_last";
const SEEN: &str = "backup_seen";
/// Why the last automatic one failed, or nothing
const PROBLEM: &str = "backup_problem";
/// Tells the files of this computer from those of others in the same folder
const DEVICE: &str = "backup_device";

const END: &str = ".lmchat";
const KEEP: usize = 5;
const DAY: i64 = 24 * 60 * 60 * 1000;

/// Only one file is written or read at a time.
static WORKING: Mutex<()> = Mutex::new(());

/// The name of this computer
pub fn device_name() -> String {
    let name = if cfg!(windows) { std::env::var("COMPUTERNAME").ok() } else { std::fs::read_to_string("/proc/sys/kernel/hostname").ok() };
    name.map(|n| n.trim().chars().take(60).collect::<String>()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Computer".into())
}

/// The digits of a code. None if it can't be one.
fn digits(code: &str) -> Option<String> {
    let digits: String = code.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    (digits.len() == crypto::CODE_LEN && digits.bytes().all(|b| b.is_ascii_digit())).then_some(digits)
}

fn write_file(state: &Mutex<Store>, code: &str, path: &Path) -> Result<Counts, String> {
    let failed = |e: std::io::Error| format!("The backup could not be written: {e}");
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let work = || {
        let file = BufWriter::new(File::create(&part).map_err(failed)?);
        let mut out = Sealer::new(file, code).map_err(failed)?;
        let app = if cfg!(windows) { "Windows" } else { "Linux" };
        let head = Record::Head { version: exchange::VERSION, app: app.into(), device: device_name(), created_at: now_ms() };
        let counts = exchange::export(state, head, &mut |record| {
            exchange::write_record(&mut out, record).map_err(|e| format!("The backup could not be written: {e}"))
        })?;
        let mut file = out.finish().map_err(failed)?;
        file.flush().map_err(failed)?;
        file.get_ref().sync_all().map_err(failed)?;
        drop(file);
        // A backup that can't be read is worse than none.
        let found = read_through(&part, code)?.counts;
        if (found.chats, found.messages, found.translations) != (counts.chats, counts.messages, counts.translations) {
            return Err("The backup could not be read again after it was written.".into());
        }
        std::fs::rename(&part, path).map_err(failed)?;
        Ok(counts)
    };
    work().inspect_err(|_| drop(std::fs::remove_file(&part)))
}

#[derive(Debug, Serialize)]
pub struct Summary {
    created_at: i64,
    device: String,
    counts: Counts,
}

fn open_file(path: &Path, code: &str) -> Result<Unsealer<BufReader<File>>, String> {
    let file = File::open(path).map_err(|e| format!("The file could not be opened: {e}"))?;
    Unsealer::new(BufReader::new(file), code).map_err(|e| e.to_string())
}

/// Checks the whole file, before anything of it is used.
fn read_through(path: &Path, code: &str) -> Result<Summary, String> {
    let mut input = open_file(path, code)?;
    let Some(Record::Head { version, device, created_at, .. }) = exchange::read_record(&mut input)? else {
        return Err(sealed::NOT_A_BACKUP.into());
    };
    if version > exchange::VERSION {
        return Err("This backup comes from a newer version of LM Chat. Update the app first.".into());
    }
    let mut counts = Counts::default();
    while let Some(record) = exchange::read_record(&mut input)? {
        match record {
            Record::Chat(_) => counts.chats += 1,
            Record::Message(_) => counts.messages += 1,
            Record::Translation(_) => counts.translations += 1,
            Record::Persona(_) => counts.personas += 1,
            Record::Server { .. } => counts.servers += 1,
            _ => {}
        }
    }
    Ok(Summary { created_at, device, counts })
}

fn import_file(state: &Mutex<Store>, path: &Path, code: &str) -> Result<Counts, String> {
    read_through(path, code)?;
    let mut input = open_file(path, code)?;
    exchange::merge(state, From::Backup, &mut || exchange::read_record(&mut input))
}

/// Something that is different after every change worth a backup.
fn looks(store: &Store) -> Result<String, String> {
    let parts = [
        "SELECT COUNT(*) || ' ' || COALESCE(MAX(id), 0) FROM messages",
        "SELECT COUNT(*) || ' ' || COALESCE(SUM(edited_at), 0) FROM conversations",
        "SELECT COUNT(*) || ' ' || COALESCE(SUM(edited_at), 0) FROM personas",
        "SELECT COUNT(*) || ' ' || COALESCE(MAX(id), 0) FROM translations",
        "SELECT COUNT(*) || ' ' || COALESCE(MAX(id), 0) FROM providers",
    ];
    let get = |query: &str| store.db.conn.query_row(query, [], |r| r.get::<_, String>(0)).map_err(|e| e.to_string());
    Ok(parts.into_iter().map(get).collect::<Result<Vec<_>, _>>()?.join(", "))
}

struct Plan {
    code: String,
    folder: PathBuf,
    device: String,
    looks: String,
    time: String,
}

/// What an automatic backup needs. None if none is due, unless the user asks for one.
fn plan(store: &Store, asked: bool) -> Result<Option<Plan>, String> {
    let setting = |name| Ok::<_, String>(store.db.get_setting(name)?.unwrap_or_default());
    let on = setting(AUTO)? == "1" && !setting(FOLDER)?.is_empty();
    if !on || !store.status().unlocked {
        return Ok(None);
    }
    let looks = looks(store)?;
    let waited = now_ms() - setting(LAST)?.parse().unwrap_or(0);
    // A clock that was wrong once must not stop backups for years.
    if !asked && ((0..DAY).contains(&waited) || looks == setting(SEEN)?) {
        return Ok(None);
    }
    let Some(code) = store.secret(CODE)? else { return Ok(None) };
    let mut device = setting(DEVICE)?;
    if device.is_empty() {
        device = crypto::hex(&crypto::new_salt()[..3]);
        store.db.set_setting(DEVICE, &device)?;
    }
    let folder = setting(FOLDER)?.into();
    Ok(Some(Plan { code, folder, device, looks, time: store.db.local_time("%Y-%m-%d-%H%M%S")? }))
}

/// Returns whether one was made.
fn run(state: &Mutex<Store>, asked: bool) -> Result<bool, String> {
    let _working = WORKING.lock().unwrap_or_else(|e| e.into_inner());
    let Some(plan) = plan(&state.lock().unwrap(), asked)? else { return Ok(false) };
    let prefix = format!("lm-chat-auto-{}-", plan.device);
    let result = if plan.folder.is_dir() {
        write_file(state, &plan.code, &plan.folder.join(format!("{prefix}{}{END}", plan.time)))
    } else {
        Err(format!("The folder {} can't be found.", plan.folder.display()))
    };
    let store = state.lock().unwrap();
    store.db.set_setting(PROBLEM, result.as_ref().err().map_or("", String::as_str))?;
    result?;
    store.db.set_setting(LAST, &now_ms().to_string())?;
    store.db.set_setting(SEEN, &plan.looks)?;
    drop(store);
    clean_up(&plan.folder, &prefix);
    Ok(true)
}

/// Delete all but the newest automatic backups of this computer.
fn clean_up(folder: &Path, prefix: &str) {
    let names = std::fs::read_dir(folder).into_iter().flatten().filter_map(|f| f.ok()?.file_name().into_string().ok());
    let (mut backups, parts): (Vec<_>, Vec<_>) = names.filter(|n| n.starts_with(prefix)).partition(|n| n.ends_with(END));
    backups.sort_unstable_by(|a, b| b.cmp(a)); // the date is in the name
    let cut_off = parts.iter().filter(|n| n.ends_with(".lmchat.part"));
    for name in backups.iter().skip(KEEP).chain(cut_off) {
        if let Err(e) = std::fs::remove_file(folder.join(name)) {
            eprintln!("an old backup could not be deleted: {e}");
        }
    }
}

/// Makes automatic backups as long as the app runs.
pub async fn watch(app: tauri::AppHandle) {
    let mut failed = false;
    tokio::time::sleep(Duration::from_secs(60)).await;
    loop {
        let handle = app.clone();
        match in_background(move || run(&handle.state::<AppState>(), false)).await {
            Ok(true) => {
                failed = false;
                let _ = app.emit("backup", serde_json::json!({}));
            }
            Ok(false) => {}
            Err(e) => {
                // It is tried again and again, but the user only needs to hear of it once.
                if !failed {
                    let _ = app.emit("backup", serde_json::json!({ "problem": e }));
                }
                failed = true;
            }
        }
        tokio::time::sleep(Duration::from_secs(10 * 60)).await;
    }
}

// For the window

#[derive(Serialize)]
pub struct BackupStatus {
    /// Whether there is a code
    ready: bool,
    auto: bool,
    folder: Option<String>,
    last: Option<i64>,
    problem: Option<String>,
}

#[tauri::command]
pub fn backup_status(state: State<AppState>) -> Result<BackupStatus, String> {
    let store = state.lock().unwrap();
    let setting = |name| store.db.get_setting(name).map(|v| v.filter(|v| !v.is_empty()));
    Ok(BackupStatus {
        ready: store.db.list_secrets()?.iter().any(|(name, _)| name == CODE),
        auto: setting(AUTO)?.as_deref() == Some("1"),
        folder: setting(FOLDER)?,
        last: setting(LAST)?.and_then(|v| v.parse().ok()),
        problem: setting(PROBLEM)?,
    })
}

/// A new code, which only counts once the user has written it down and it is saved.
#[tauri::command]
pub fn backup_new_code() -> String {
    crypto::new_code()
}

#[tauri::command]
pub async fn backup_save_code(state: State<'_, AppState>, code: String) -> Result<(), String> {
    let code = digits(&code).ok_or("This is not a code for backups.")?;
    open_keyring_to_save(&state, &code).await;
    state.lock().unwrap().save_secret(CODE, &code)
}

/// The saved code, for the user to look at.
#[tauri::command]
pub async fn backup_code(state: State<'_, AppState>) -> Result<Option<String>, String> {
    open_keyring_to_read(&state).await?;
    state.lock().unwrap().secret(CODE)
}

/// The folder for automatic backups. Returns false if the user cancels.
#[tauri::command]
pub async fn backup_choose_folder(window: tauri::WebviewWindow, state: State<'_, AppState>) -> Result<bool, String> {
    let picker = rfd::AsyncFileDialog::new().set_parent(&window).set_title("Choose a folder for backups");
    let Some(folder) = picker.pick_folder().await else { return Ok(false) };
    let store = state.lock().unwrap();
    store.db.set_setting(FOLDER, &folder.path().to_string_lossy())?;
    store.db.set_setting(SEEN, "")?; // the new folder has none yet
    store.db.set_setting(LAST, "")?;
    store.db.set_setting(PROBLEM, "")?;
    Ok(true)
}

/// With `on`, this also makes the first one. Returns whether it did.
#[tauri::command]
pub async fn backup_set_auto(app: tauri::AppHandle, state: State<'_, AppState>, on: bool) -> Result<bool, String> {
    state.lock().unwrap().db.set_setting(AUTO, if on { "1" } else { "0" })?;
    if on { backup_now(app, state).await } else { Ok(false) }
}

/// Make an automatic backup right away. Returns false if they are off.
#[tauri::command]
pub async fn backup_now(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<bool, String> {
    open_keyring_to_read(&state).await?;
    in_background(move || run(&app.state::<AppState>(), true)).await
}

#[derive(Serialize)]
pub struct Exported {
    path: String,
    counts: Counts,
}

/// Save a backup where the user wants it. None if they cancel.
#[tauri::command]
pub async fn backup_export(app: tauri::AppHandle, window: tauri::WebviewWindow, state: State<'_, AppState>) -> Result<Option<Exported>, String> {
    open_keyring_to_read(&state).await?;
    let (code, date) = {
        let store = state.lock().unwrap();
        (store.secret(CODE)?.ok_or("There is no code for backups yet.")?, store.db.local_time("%Y-%m-%d")?)
    };
    let picker = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("Save a backup")
        .add_filter("LM Chat backup", &["lmchat"])
        .set_file_name(format!("lm-chat-{date}{END}"));
    let Some(file) = picker.save_file().await else { return Ok(None) };
    let mut path = file.path().to_path_buf();
    if path.extension().is_none() {
        path.set_extension("lmchat");
    }
    in_background(move || {
        let _working = WORKING.lock().unwrap_or_else(|e| e.into_inner());
        let counts = write_file(&app.state::<AppState>(), &code, &path)?;
        Ok(Some(Exported { path: path.display().to_string(), counts }))
    })
    .await
}

/// None if the user cancels.
#[tauri::command]
pub async fn backup_choose_file(window: tauri::WebviewWindow) -> Option<String> {
    let picker = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("Choose a backup of LM Chat")
        .add_filter("LM Chat backup", &["lmchat"])
        .add_filter("All files", &["*"]);
    Some(picker.pick_file().await?.path().display().to_string())
}

/// Without a code from the user, the saved one is tried. None if that is not the right one.
async fn code_for(state: &State<'_, AppState>, path: &str, typed: Option<String>) -> Result<Option<String>, String> {
    if let Some(typed) = typed {
        return digits(&typed).map(Some).ok_or_else(|| format!("The code has {} digits.", crypto::CODE_LEN));
    }
    open_keyring_to_read(state).await?;
    let Some(code) = state.lock().unwrap().secret(CODE)? else {
        let file = File::open(path).map_err(|e| format!("The file could not be opened: {e}"))?;
        // Don't ask the user for the code of a file that is no backup.
        return if sealed::is_backup(file) { Ok(None) } else { Err(sealed::NOT_A_BACKUP.into()) };
    };
    Ok(Some(code))
}

/// See what is in a backup. None if its code is needed.
#[tauri::command]
pub async fn backup_look(state: State<'_, AppState>, path: String, code: Option<String>) -> Result<Option<Summary>, String> {
    let typed = code.is_some();
    let Some(code) = code_for(&state, &path, code).await? else { return Ok(None) };
    in_background(move || match read_through(Path::new(&path), &code) {
        Err(e) if e == sealed::WRONG_CODE && !typed => Ok(None),
        other => other.map(Some),
    })
    .await
}

#[tauri::command]
pub async fn backup_import(app: tauri::AppHandle, state: State<'_, AppState>, path: String, code: Option<String>) -> Result<Counts, String> {
    let code = code_for(&state, &path, code).await?.ok_or(sealed::WRONG_CODE)?;
    in_background(move || {
        let _working = WORKING.lock().unwrap_or_else(|e| e.into_inner());
        import_file(&app.state::<AppState>(), Path::new(&path), &code)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::TempDb;

    /// A folder for tests, removed on drop
    struct TempFolder(PathBuf);

    impl TempFolder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("lmchat-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = std::fs::read_dir(&self.0).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }

    impl Drop for TempFolder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn filled(tmp: &TempDb) -> Mutex<Store> {
        let store = Store::new(tmp.open()).unwrap();
        let id = store.db.add_conversation("Secret plans", "", "chat").unwrap();
        store.db.add_message(id, "user", "What about the treasure?").unwrap();
        store.db.add_reply(id, "It is under the old oak.", None, None, None, None).unwrap();
        Mutex::new(store)
    }

    #[test]
    fn a_file_can_be_written_checked_and_imported() {
        let (a, b, folder) = (TempDb::new("file-a"), TempDb::new("file-b"), TempFolder::new("file"));
        let from = filled(&a);
        let code = crypto::new_code();
        let path = folder.0.join("my.lmchat");
        let counts = write_file(&from, &code, &path).unwrap();
        assert_eq!((counts.chats, counts.messages), (1, 2));
        assert_eq!(folder.names(), ["my.lmchat"]);
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.windows(8).any(|w| w == b"treasure" || w == b"Secret p"));

        let summary = read_through(&path, &code).unwrap();
        assert_eq!((summary.counts.chats, summary.device), (1, device_name()));
        assert_eq!(read_through(&path, &crypto::new_code()).unwrap_err(), sealed::WRONG_CODE);

        let to = Mutex::new(Store::new(b.open()).unwrap());
        // A file that ends too early is not used at all.
        let cut = folder.0.join("cut.lmchat");
        std::fs::write(&cut, &bytes[..bytes.len() - 20]).unwrap();
        assert!(import_file(&to, &cut, &code).is_err());
        assert!(to.lock().unwrap().db.list_conversations().unwrap().is_empty());
        assert_eq!(import_file(&to, &path, &code).unwrap().messages, 2);
        assert_eq!(to.lock().unwrap().db.list_messages(1).unwrap()[1].content_enc, "It is under the old oak.");
    }

    #[test]
    fn the_old_file_stays_if_a_new_one_fails() {
        let (tmp, folder) = (TempDb::new("fail"), TempFolder::new("fail"));
        let state = filled(&tmp);
        let path = folder.0.join("my.lmchat");
        std::fs::write(&path, "the one from before").unwrap();
        state.lock().unwrap().setup("maple canyon orbit").unwrap();
        state.lock().unwrap().lock();
        assert!(write_file(&state, &crypto::new_code(), &path).unwrap_err().contains("locked"));
        assert_eq!((std::fs::read_to_string(&path).unwrap().as_str(), folder.names().len()), ("the one from before", 1));
    }

    #[test]
    fn automatic_backups() {
        let (tmp, folder) = (TempDb::new("auto"), TempFolder::new("auto"));
        let state = filled(&tmp);
        let set = |name: &str, value: &str| state.lock().unwrap().db.set_setting(name, value).unwrap();
        let get = |name: &str| state.lock().unwrap().db.get_setting(name).unwrap().unwrap_or_default();
        assert_eq!(run(&state, true), Ok(false), "they are off");
        set(AUTO, "1");
        set(FOLDER, &folder.0.to_string_lossy());
        assert_eq!(run(&state, true), Ok(false), "there is no code yet");
        state.lock().unwrap().save_secret(CODE, &crypto::new_code()).unwrap();

        assert_eq!(run(&state, false), Ok(true));
        assert_eq!(folder.names().len(), 1);
        assert_eq!(run(&state, false), Ok(false), "one a day is enough");
        let yesterday = (now_ms() - DAY - 1).to_string();
        set(LAST, &yesterday);
        assert_eq!(run(&state, false), Ok(false), "nothing has changed");
        state.lock().unwrap().db.add_message(1, "user", "Which oak?").unwrap();
        state.lock().unwrap().setup("maple canyon orbit").unwrap();
        state.lock().unwrap().lock();
        assert_eq!(run(&state, false), Ok(false), "nothing can be read while it is locked");
        state.lock().unwrap().unlock("maple canyon orbit").unwrap();

        // Only its own old files are deleted.
        let device = get(DEVICE);
        for name in [
            format!("lm-chat-auto-{device}-2020-01-01-000000.lmchat"),
            format!("lm-chat-auto-{device}-2020-01-02-000000.lmchat"),
            format!("lm-chat-auto-{device}-2020-01-03-000000.lmchat"),
            format!("lm-chat-auto-{device}-2020-01-04-000000.lmchat"),
            format!("lm-chat-auto-{device}-2020-01-05-000000.lmchat.part"),
            "lm-chat-auto-ffffff0-2019-01-01-000000.lmchat".into(),
            "lm-chat-2019-01-01.lmchat".into(),
            "photo.jpg".into(),
        ] {
            std::fs::write(folder.0.join(name), "x").unwrap();
        }
        // Two files can't have the same name, and that has the time in seconds.
        std::thread::sleep(Duration::from_millis(1100));
        assert_eq!(run(&state, false), Ok(true));
        let names = folder.names();
        assert_eq!(names.len(), 5 + 3, "{names:?}");
        assert!(!names.iter().any(|n| n.contains("2020-01-01") || n.ends_with(".part")));
        assert!(names.contains(&"photo.jpg".to_string()) && names.contains(&"lm-chat-2019-01-01.lmchat".to_string()));

        set(FOLDER, &folder.0.join("unplugged").to_string_lossy());
        assert!(run(&state, true).unwrap_err().contains("can't be found"));
        assert!(get(PROBLEM).contains("can't be found"));
        set(FOLDER, &folder.0.to_string_lossy());
        set(LAST, &(now_ms() + 40 * DAY).to_string());
        set(SEEN, "");
        assert_eq!(run(&state, false), Ok(true), "the clock was wrong for a while");
        assert_eq!(get(PROBLEM), "");
    }

    #[test]
    fn codes_can_be_typed_with_spaces() {
        let code = crypto::new_code();
        assert_eq!(digits(&code).as_ref(), Some(&code));
        let spaced: Vec<&str> = (0..6).map(|i| &code[i * 5..i * 5 + 5]).collect();
        assert_eq!(digits(&format!(" {} ", spaced.join(" "))).as_ref(), Some(&code));
        assert_eq!(digits(&spaced.join("-")).as_ref(), Some(&code));
        for wrong in ["", "123", &code[1..], &format!("{code}1"), &code.replace(|_| true, "x")] {
            assert_eq!(digits(wrong), None, "{wrong}");
        }
        assert_ne!(crypto::new_code(), code);
    }
}
