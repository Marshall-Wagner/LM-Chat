// File and terminal tools an agent can use in the folder the user chose. The file
// tools can't leave that folder. The caller asks the user before anything is done.

use crate::agent_tools::{num, Param, Tool};
use crate::spelling::{closest, did_you_mean};
use crate::terminal::SYSTEM;
use serde_json::Value;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf, MAIN_SEPARATOR};
use std::time::Duration;

const PATH: Param = ("path", "string", "Path inside the folder, for example src/main.py", true);

pub const TOOLS: [Tool; 6] = [
    Tool { name: "list_files", label: "List files", description: "List what is in the folder or in one of its subfolders.",
        params: &[("path", "string", "Subfolder. Leave out for the folder itself", false)] },
    Tool { name: "read_file", label: "Read files", description: "Read a text file.",
        params: &[PATH, ("first_line", "integer", "Line to start from, for long files", false)] },
    Tool { name: "search_files", label: "Search files", description: "Find lines that contain a text, in all text files.",
        params: &[("text", "string", "Text to look for. Case is ignored", true), ("path", "string", "Subfolder to search", false)] },
    Tool { name: "write_file", label: "Create and replace files", description: "Create a text file, or replace all of an existing one. Use edit_file for small changes.",
        params: &[PATH, ("content", "string", "The complete new content", true)] },
    Tool { name: "edit_file", label: "Edit files", description: "Replace one passage in a text file.",
        params: &[PATH, ("old_text", "string", "The exact text to replace. It must occur only once, so include enough of it", true),
            ("new_text", "string", "The text to put in its place", true)] },
    Tool { name: "run_command", label: "Run commands", description: if cfg!(windows) { "Run a PowerShell command and get its output." } else { "Run a Bash command and get its output." },
        params: &[("command", "string", "The command", true), ("seconds", "integer", "Time limit, 120 if left out, at most 600", false)] },
];

const MAX_FILE: u64 = 10 << 20;
/// Kinds of files that the system or its shell can start directly.
const STARTED_DIRECTLY: &[&str] = if cfg!(windows) {
    &["exe", "dll", "com", "scr", "msi", "bat", "cmd", "ps1", "psm1", "psd1", "ps1xml", "vbs", "wsf", "hta", "lnk", "url", "reg"]
} else {
    &["appimage", "bash", "desktop", "run", "service", "sh", "so", "timer"]
};
/// Folders that searching skips.
const SKIP: [&str; 6] = [".git", "node_modules", "target", "dist", ".venv", "__pycache__"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Answer {
    Once,
    /// Also allow the other steps of this kind in this reply.
    All,
    No,
}

/// What the user is asked to approve.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Approval {
    pub kind: &'static str, // command | change | read | switch (to another model)
    pub title: String,
    pub removed: String,
    /// The command, or the new lines.
    pub added: String,
    /// What the user should know before deciding.
    pub notes: Vec<String>,
}

/// The folder the user chose, with links resolved.
#[derive(Clone)]
pub struct Folder(PathBuf);

impl Folder {
    /// `private` lists folders that must not be reachable, such as the one with the app's own data.
    pub fn open(path: &str, private: &[PathBuf]) -> Result<Self, String> {
        let root = fs::canonicalize(path).map_err(|e| format!("Could not open the folder {path}: {e}"))?;
        if !root.is_dir() {
            return Err(format!("{path} is not a folder."));
        }
        let private: Vec<PathBuf> = private.iter().filter_map(|p| fs::canonicalize(p).ok()).collect();
        if root.parent().is_none() || private.iter().any(|p| p.starts_with(&root) || root.starts_with(p)) {
            return Err("Choose a smaller folder, such as one project. This one holds system files or the app's own data.".into());
        }
        Ok(Self(root))
    }

    /// The path without the `\\?\` prefix, which many programs don't understand.
    pub fn shown(&self) -> String {
        let path = self.0.to_string_lossy();
        match path.strip_prefix(r"\\?\UNC\") {
            Some(rest) => format!(r"\\{rest}"),
            None => path.strip_prefix(r"\\?\").unwrap_or(&path).to_string(),
        }
    }

    /// Where a path given by the model leads. Anything outside the folder is an error,
    /// also by way of a link.
    pub fn find(&self, given: &str) -> Result<PathBuf, String> {
        let outside = || format!("{given} is outside the folder.");
        let shown = self.shown();
        let given_path = if cfg!(windows) { given.trim().replace('/', "\\") } else { given.trim().into() };
        let same = |start: &str| start == shown || (cfg!(windows) && start.eq_ignore_ascii_case(&shown));
        let relative = match given_path.get(..shown.len()) {
            Some(start) if same(start) => match &given_path[shown.len()..] {
                "" => "",
                rest => rest.strip_prefix(MAIN_SEPARATOR).ok_or_else(outside)?,
            },
            _ => &given_path,
        };
        let mut parts: Vec<&str> = Vec::new();
        for part in Path::new(relative).components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir => drop(parts.pop().ok_or_else(outside)?),
                Component::Normal(name) => parts.push(name.to_str().filter(|n| ordinary(n)).ok_or("That is not a usable file name.")?),
                Component::Prefix(_) | Component::RootDir => return Err(outside()),
            }
        }
        let full = parts.iter().fold(self.0.clone(), |path, part| path.join(part));
        // Resolve links in the part that exists already.
        let mut existing = full.as_path();
        while fs::symlink_metadata(existing).is_err() {
            existing = existing.parent().ok_or_else(outside)?;
        }
        let resolved = fs::canonicalize(existing).map_err(|_| outside())?;
        if !resolved.starts_with(&self.0) {
            return Err(outside());
        }
        Ok(match full.strip_prefix(existing) {
            Ok(rest) if rest.as_os_str().is_empty() => resolved,
            Ok(rest) => resolved.join(rest),
            Err(_) => return Err(outside()),
        })
    }

    fn name(&self, path: &Path) -> String {
        path.strip_prefix(&self.0).unwrap_or(path).to_string_lossy().replace(MAIN_SEPARATOR, "/")
    }

    /// Files that `given` may be a misspelling of.
    pub fn similar(&self, given: &str) -> Vec<String> {
        let wanted = given.rsplit(['\\', '/']).next().unwrap_or_default();
        let (mut files, mut folders) = (Vec::new(), vec![self.0.clone()]);
        while let Some(dir) = folders.pop().filter(|_| files.len() < 20_000) {
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() && !SKIP.iter().any(|s| entry.file_name().eq_ignore_ascii_case(s)) => folders.push(entry.path()),
                    Ok(kind) if kind.is_file() => files.push((entry.file_name().to_string_lossy().to_string(), self.name(&entry.path()))),
                    _ => {}
                }
            }
        }
        // The right name in the wrong place comes first.
        let mut names = vec![wanted];
        names.extend(closest(wanted, files.iter().map(|(name, _)| name.as_str())));
        let mut found: Vec<String> = Vec::new();
        for name in names {
            found.extend(files.iter().filter(|(file, _)| file.eq_ignore_ascii_case(name)).map(|(_, path)| path.clone()));
        }
        found.truncate(3);
        found
    }

    fn missing(&self, given: &str) -> String {
        format!("There is no file called {given} in the folder.{}", did_you_mean(&self.similar(given)))
    }
}

/// Not a device (`NUL`), a hidden stream (`file:stream`) or a name Windows would change. On
/// Linux nearly every name is possible, but these are more likely to be mistakes.
fn ordinary(name: &str) -> bool {
    if cfg!(not(windows)) {
        return name != "~" && !name.contains('\\') && !name.chars().any(char::is_control);
    }
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let numbered = |s: &str| s.len() == 4 && s.is_char_boundary(3) && ["COM", "LPT"].contains(&&s[..3]);
    !(name.contains([':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control)
        || name.ends_with(['.', ' '])
        || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
        || numbered(&stem))
}

pub enum Action {
    List(PathBuf),
    Read(PathBuf, usize),
    Search(PathBuf, String),
    Change { path: PathBuf, before: Option<String>, after: String },
    Run { command: String, limit: Duration },
}

/// Check a tool call and work out what it would do, without doing it.
pub fn prepare(name: &str, args: &Value, folder: &Folder) -> Result<Action, String> {
    let text = |key: &str| args[key].as_str().ok_or_else(|| format!("{key} is missing"));
    let path = || folder.find(text("path")?);
    let subfolder = || folder.find(args["path"].as_str().unwrap_or_default());
    Ok(match name {
        "list_files" => Action::List(subfolder()?),
        "read_file" => {
            let path = path()?;
            if !path.exists() {
                return Err(folder.missing(text("path")?));
            }
            Action::Read(path, num(args, "first_line").unwrap_or(1.0).max(1.0) as usize)
        }
        "search_files" => {
            Action::Search(subfolder()?, Some(text("text")?).filter(|t| !t.trim().is_empty()).ok_or("text is missing")?.into())
        }
        "write_file" => {
            let path = path()?;
            let before = current(&path)?;
            let content = text("content")?;
            let after = match &before {
                Some(old) => {
                    let bom = if old.starts_with('\u{feff}') && !content.starts_with('\u{feff}') { "\u{feff}" } else { "" };
                    format!("{bom}{}", same_line_ends(content, old))
                }
                None => content.to_string(),
            };
            change(folder, path, before, after)?
        }
        "edit_file" => {
            let path = path()?;
            let before = current(&path)?.ok_or_else(|| folder.missing(text("path").unwrap_or_default()))?;
            let (old, new) = (same_line_ends(text("old_text")?, &before), same_line_ends(text("new_text")?, &before));
            let after = match before.matches(old.as_str()).count() {
                _ if old.is_empty() => return Err("old_text is empty".into()),
                0 => return Err("old_text is not in the file. Read the file again and copy it exactly.".into()),
                1 => before.replacen(old.as_str(), &new, 1),
                n => return Err(format!("old_text occurs {n} times. Include more of the lines around it.")),
            };
            change(folder, path, Some(before), after)?
        }
        "run_command" => {
            let command = text("command")?.trim();
            if command.is_empty() {
                return Err("command is missing".into());
            }
            if visible(command) != command {
                return Err("The command contains invisible characters.".into());
            }
            let limit = num(args, "seconds").unwrap_or(120.0).clamp(1.0, 600.0) as u64;
            Action::Run { command: command.replace("\r\n", "\n"), limit: Duration::from_secs(limit) }
        }
        other => return Err(format!("There is no tool called {other}.")),
    })
}

fn change(folder: &Folder, path: PathBuf, before: Option<String>, after: String) -> Result<Action, String> {
    // Git runs programs named in there.
    if folder.name(&path).split('/').any(|part| part.eq_ignore_ascii_case(".git")) {
        return Err("Files in .git can't be changed.".into());
    }
    if before.as_ref() == Some(&after) {
        return Err("That would not change the file.".into());
    }
    Ok(Action::Change { path, before, after })
}

impl Action {
    /// The question to put to the user.
    pub fn question(&self, folder: &Folder) -> Approval {
        let name = |path: &Path| visible(&folder.name(path));
        let place = |path: &Path| Some(name(path)).filter(|n| !n.is_empty()).unwrap_or_else(|| "the folder".into());
        let read = |title: String| Approval { kind: "read", title, ..Approval::default() };
        match self {
            Action::List(path) => read(format!("List the files in {}?", place(path))),
            Action::Read(path, _) => read(format!("Read {}?", name(path))),
            Action::Search(path, wanted) => read(format!("Search the files in {} for \"{}\"?", place(path), visible(&first_line(wanted, 80)))),
            Action::Run { command, .. } => {
                Approval { kind: "command", title: "Run this command?".into(), added: command.clone(), ..Approval::default() }
            }
            Action::Change { path, before, after } => {
                let (title, removed, added) = match before {
                    None => (format!("Create {}?", name(path)), String::new(), after.clone()),
                    Some(before) => {
                        let (line, removed, added) = changed_lines(before, after);
                        let place = if removed.is_empty() && added.is_empty() { "line endings".into() } else { format!("line {line}") };
                        (format!("Change {}, {place}?", name(path)), removed, added)
                    }
                };
                Approval { kind: "change", title, removed: visible(&removed), added: visible(&added), ..Approval::default() }
            }
        }
    }

    /// Why the user has to be asked even if safe steps are approved automatically. None
    /// if this is one. Commands are checked by `inspect::check` instead.
    pub fn not_safe(&self, folder: &Folder) -> Option<String> {
        match self {
            Action::List(_) | Action::Read(..) | Action::Search(..) => None,
            Action::Run { .. } => Some("LM Chat could not check it.".into()),
            Action::Change { before: Some(_), .. } => Some("It changes a file that exists already, and LM Chat can't undo that.".into()),
            Action::Change { path, before: None, .. } => {
                let name = folder.name(path).to_lowercase();
                let hidden = name.split('/').any(|part| part.starts_with('.'));
                let runs = name.rsplit_once('.').is_some_and(|(_, end)| STARTED_DIRECTLY.contains(&end));
                (hidden || runs).then(|| format!("{SYSTEM} or other programs may run or read files like this one on their own."))
            }
        }
    }

    /// Do it. Commands are run by `terminal::run` instead. Returns what was done, in
    /// a few words, and the result for the model, of about `max` characters.
    pub fn perform(self, folder: &Folder, max: usize) -> Result<(String, String), String> {
        match self {
            Action::List(path) => {
                let name = Some(folder.name(&path)).filter(|n| !n.is_empty()).unwrap_or_else(|| "the folder".into());
                Ok((format!("Listed {name}"), list(&path)?))
            }
            Action::Read(path, first) => {
                let text = current(&path)?.ok_or("That file does not exist.")?;
                Ok((format!("Read {}", folder.name(&path)), page(text.trim_start_matches('\u{feff}'), first, max)?))
            }
            Action::Search(path, wanted) => Ok((format!("Searched for \"{}\"", first_line(&wanted, 60)), search(folder, &path, &wanted, max))),
            Action::Change { path, before, after } => {
                let name = folder.name(&path);
                // The user may have taken a while to answer.
                let path = folder.find(&name)?;
                if current(&path)? != before {
                    return Err("The file was changed by something else in the meantime. Read it again.".into());
                }
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                // Renaming a finished copy can't leave half a file behind.
                let tmp = path.with_file_name(format!(
                    "{}.{}-{}.tmp",
                    path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into()),
                    std::process::id(),
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0)
                ));
                // On Linux the copy also needs to stay a program, or stay private.
                let keep_rights = || match fs::metadata(&path) {
                    Ok(info) if cfg!(unix) => fs::set_permissions(&tmp, info.permissions()),
                    _ => Ok(()),
                };
                match fs::write(&tmp, &after).and_then(|_| keep_rights()).and_then(|_| fs::rename(&tmp, &path)) {
                    Ok(()) => {}
                    Err(e) => {
                        let _ = fs::remove_file(&tmp);
                        return Err(format!("Could not save {name}: {e}"));
                    }
                }
                let done = format!("{} {name}", if before.is_some() { "Changed" } else { "Created" });
                Ok((done.clone(), format!("{done}.")))
            }
            Action::Run { .. } => Err("commands are run separately".into()),
        }
    }
}

/// The text of a file, or None if there is no such file.
fn current(path: &Path) -> Result<Option<String>, String> {
    let info = match fs::metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        info => info.map_err(|e| e.to_string())?,
    };
    if !info.is_file() {
        return Err("That is a folder.".into());
    }
    if info.len() > MAX_FILE {
        return Err("The file is too large.".into());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).ok().filter(|t| !t.contains('\0')).map(Some).ok_or_else(|| "That is not a UTF-8 text file.".into())
}

/// Models write \n. Keep Windows line ends in files that use them.
fn same_line_ends(text: &str, file: &str) -> String {
    let text = text.replace("\r\n", "\n");
    if file.contains("\r\n") { text.replace('\n', "\r\n") } else { text }
}

/// The first changed line number, and the lines that differ in the old and new text.
fn changed_lines(before: &str, after: &str) -> (usize, String, String) {
    let (a, b): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..], &b[start..]);
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    (start + 1, a[..a.len() - end].join("\n"), b[..b.len() - end].join("\n"))
}

/// Spell out characters that are invisible or change the direction of text, so
/// nothing can hide from the person approving it.
fn visible(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\n' | '\t' => c.to_string(),
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{feff}' | '\u{e0000}'..='\u{e007f}' => format!("<U+{:04X}>", c as u32),
            c if c.is_control() => format!("<U+{:04X}>", c as u32),
            c => c.to_string(),
        })
        .collect()
}

pub fn first_line(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    let short: String = line.chars().take(max).collect();
    if short.len() < text.trim_end().len() { format!("{short}…") } else { short }
}

/// Leave out the middle of a long text.
pub fn clip(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max / 4).collect();
    let tail: String = text.chars().skip(total - (max - max / 4)).collect();
    format!("{head}\n[{} characters left out]\n{tail}", total - max)
}

fn list(path: &Path) -> Result<String, String> {
    const MAX: usize = 200;
    let entries = fs::read_dir(path).map_err(|e| format!("Could not list the folder: {e}"))?;
    let mut names: Vec<(bool, String)> = entries
        .flatten()
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            match entry.metadata() {
                Ok(info) if info.is_file() => (true, format!("{name} ({} bytes)", info.len())),
                Ok(info) if info.is_symlink() => (true, format!("{name} (link)")),
                _ => (false, format!("{name}/")),
            }
        })
        .collect();
    names.sort_by_key(|(file, name)| (*file, name.to_lowercase()));
    let more = names.len().saturating_sub(MAX);
    let mut lines: Vec<String> = names.into_iter().take(MAX).map(|(_, name)| name).collect();
    if more > 0 {
        lines.push(format!("[{more} more]"));
    }
    Ok(if lines.is_empty() { "The folder is empty.".into() } else { lines.join("\n") })
}

/// Whole lines from `first`, up to `max` characters.
fn page(text: &str, first: usize, max: usize) -> Result<String, String> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return Ok("The file is empty.".into());
    }
    if first > lines.len() {
        return Err(format!("The file has only {} lines.", lines.len()));
    }
    let (mut out, mut last) = (String::new(), first - 1);
    for line in &lines[first - 1..] {
        let room = max.saturating_sub(out.chars().count());
        if line.chars().count() > room {
            break;
        }
        out.push_str(line);
        out.push('\n');
        last += 1;
    }
    if first == 1 && last == lines.len() {
        return Ok(out);
    }
    let more = if last < lines.len() { format!(" Continue with first_line {}.", last + 1) } else { String::new() };
    Ok(format!("[Lines {first} to {last} of {}.{more}]\n{out}", lines.len()))
}

fn search(folder: &Folder, start: &Path, wanted: &str, max: usize) -> String {
    let wanted = wanted.to_lowercase();
    let (mut found, mut size, mut checked, mut skipped) = (Vec::new(), 0, 0, 0);
    let mut folders = vec![start.to_path_buf()];
    'folders: while let Some(path) = folders.pop() {
        for entry in fs::read_dir(&path).into_iter().flatten().flatten() {
            // Links count as neither, so they are never followed.
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() && !SKIP.iter().any(|s| entry.file_name().eq_ignore_ascii_case(s)) {
                folders.push(entry.path());
            }
            if !kind.is_file() {
                continue;
            }
            if entry.metadata().is_ok_and(|info| info.len() > MAX_FILE / 10) {
                skipped += 1;
                continue;
            }
            checked += 1;
            let Ok(Some(text)) = current(&entry.path()) else { continue };
            for (i, line) in text.lines().enumerate().filter(|(_, line)| line.to_lowercase().contains(&wanted)) {
                let hit = format!("{}:{}: {}", folder.name(&entry.path()), i + 1, first_line(line.trim(), 200));
                size += hit.len();
                found.push(hit);
                if size > max || checked > 20_000 {
                    found.push("[Stopped here. Search for something more specific.]".into());
                    break 'folders;
                }
            }
        }
    }
    if found.is_empty() {
        found.push("Nothing found.".into());
    }
    if skipped > 0 {
        found.push(format!("[Files over 1 MB were skipped: {skipped}]"));
    }
    found.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A scratch folder with `project` to work in and a file next to it that must stay out of reach.
    struct Temp(PathBuf, Folder);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("lm-chat-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("project/sub")).unwrap();
            fs::write(dir.join("secret.txt"), "secret").unwrap();
            let folder = Folder::open(dir.join("project").to_str().unwrap(), &[]).unwrap();
            Self(dir, folder)
        }

        fn write(&self, name: &str, text: &str) {
            fs::write(self.0.join("project").join(name), text).unwrap();
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.0.join("project").join(name)).unwrap()
        }

        fn prepare(&self, name: &str, args: Value) -> Result<Action, String> {
            prepare(name, &args, &self.1)
        }

        fn run(&self, name: &str, args: Value) -> Result<(String, String), String> {
            self.prepare(name, args)?.perform(&self.1, 2000)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir(self.0.join("project/link")); // the link itself, not what it points to
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn paths_stay_in_the_folder() {
        let t = Temp::new("paths");
        t.write("a.txt", "a");
        let link = t.0.join("project").join("link");
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").arg("/c").arg("mklink").arg("/J").arg(&link).arg(&t.0).output().unwrap().status.success());
        #[cfg(unix)]
        std::os::unix::fs::symlink(&t.0, &link).unwrap();

        let shown = t.1.shown();
        let below = |name: &str| format!("{shown}{MAIN_SEPARATOR}{name}");
        for ok in ["a.txt", "./sub/../a.txt", "new/deep/b.txt", &below("a.txt"), &shown] {
            assert!(t.1.find(ok).is_ok_and(|p| p.starts_with(&t.1.0)), "{ok}");
        }
        let mut bad = vec!["../secret.txt", "sub/../../secret.txt", "..\\secret.txt", "/Windows/win.ini", "/", "link/secret.txt", "link/new.txt", "link", "\\\\server\\share\\x"];
        if cfg!(windows) {
            assert!(t.1.find(&shown.to_uppercase()).is_ok());
            bad.extend(["C:\\Windows\\win.ini", "C:win.ini", "\\\\?\\C:\\Windows\\win.ini", "a.txt:hidden", "NUL", "sub/con.txt", "com1", "a.txt.", "a.txt ./x"]);
        } else {
            assert!(t.1.find("a:b").is_ok());
            bad.extend(["/etc/passwd", "~/x", "sub\\a.txt", "//etc/passwd"]);
        }
        for bad in bad.into_iter().map(String::from).chain([format!("{shown}-other{MAIN_SEPARATOR}x"), below(&format!("..{MAIN_SEPARATOR}secret.txt"))]) {
            assert!(t.1.find(&bad).is_err(), "{bad}");
        }
        for tool in ["read_file", "write_file", "edit_file", "list_files"] {
            let args = json!({ "path": "link/secret.txt", "content": "x", "old_text": "secret", "new_text": "x" });
            assert!(t.run(tool, args).is_err(), "{tool}");
        }
        assert_eq!(t.run("search_files", json!({ "text": "secret" })).unwrap().1, "Nothing found.");
        assert_eq!(fs::read_to_string(t.0.join("secret.txt")).unwrap(), "secret");
    }

    #[test]
    fn some_folders_are_refused() {
        let t = Temp::new("refused");
        let private = [t.0.join("project/sub")];
        for bad in ["project", "project/sub", ".", "secret.txt", "missing"] {
            assert!(Folder::open(t.0.join(bad).to_str().unwrap(), &private).is_err(), "{bad}");
        }
        assert!(Folder::open(if cfg!(windows) { "C:\\" } else { "/" }, &[]).is_err());
        assert!(!t.1.shown().contains('?'));
    }

    #[test]
    fn creating_and_editing() {
        let t = Temp::new("edit");
        let new = t.prepare("write_file", json!({ "path": "docs/new.txt", "content": "one\ntwo" })).unwrap();
        let asked = new.question(&t.1);
        assert_eq!((asked.kind, asked.title.as_str(), asked.added.as_str()), ("change", "Create docs/new.txt?", "one\ntwo"));
        assert!(!t.0.join("project/docs").exists(), "nothing happens before approval");
        assert_eq!(new.perform(&t.1, 100).unwrap().0, "Created docs/new.txt");
        assert_eq!(t.read("docs/new.txt"), "one\ntwo");

        t.write("win.txt", "a\r\nb\r\nc\r\n");
        let edit = t.prepare("edit_file", json!({ "path": "win.txt", "old_text": "b\nc", "new_text": "B\nc" })).unwrap();
        let asked = edit.question(&t.1);
        assert_eq!((asked.title.as_str(), asked.removed.as_str(), asked.added.as_str()), ("Change win.txt, line 2?", "b", "B"));
        edit.perform(&t.1, 100).unwrap();
        assert_eq!(t.read("win.txt"), "a\r\nB\r\nc\r\n");

        let stale = t.prepare("write_file", json!({ "path": "win.txt", "content": "x" })).unwrap();
        t.write("win.txt", "changed by the user");
        assert!(stale.perform(&t.1, 100).unwrap_err().contains("in the meantime"));
        assert_eq!(t.read("win.txt"), "changed by the user");

        // A changed program can still be started, and nobody else may read a private file.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for rights in [0o755, 0o600] {
                t.write("run", "a");
                let file = t.0.join("project/run");
                fs::set_permissions(&file, fs::Permissions::from_mode(rights)).unwrap();
                t.run("write_file", json!({ "path": "run", "content": "b" })).unwrap();
                assert_eq!((t.read("run").as_str(), fs::metadata(&file).unwrap().permissions().mode() & 0o777), ("b", rights));
                fs::remove_file(&file).unwrap();
            }
        }

        t.write("twice.txt", "x x");
        fs::create_dir(t.0.join("project/.git")).unwrap();
        fs::write(t.0.join("project/data.bin"), [0, 159, 146, 150]).unwrap();
        for bad in [
            json!({ "path": "twice.txt", "old_text": "x", "new_text": "y" }),
            json!({ "path": "twice.txt", "old_text": "z", "new_text": "y" }),
            json!({ "path": "twice.txt", "old_text": "", "new_text": "y" }),
            json!({ "path": "missing.txt", "old_text": "x", "new_text": "y" }),
            json!({ "path": "data.bin", "old_text": "x", "new_text": "y" }),
        ] {
            assert!(t.prepare("edit_file", bad).is_err());
        }
        assert!(t.prepare("write_file", json!({ "path": ".GIT/hooks/pre-commit", "content": "x" })).is_err());
        assert!(t.prepare("write_file", json!({ "path": "sub", "content": "x" })).is_err());
    }

    #[test]
    fn reading_listing_searching() {
        let t = Temp::new("read");
        t.write("long.txt", &(1..=500).map(|n| format!("line {n}\n")).collect::<String>());
        let (done, text) = t.run("read_file", json!({ "path": "long.txt" })).unwrap();
        assert_eq!(done, "Read long.txt");
        assert!(text.starts_with("[Lines 1 to ") && text.contains("Continue with first_line") && text.len() < 2200);
        let (_, text) = t.run("read_file", json!({ "path": "long.txt", "first_line": "499" })).unwrap();
        assert_eq!(text, "[Lines 499 to 500 of 500.]\nline 499\nline 500\n");
        assert_eq!(t.run("list_files", json!({})).unwrap().1, "sub/\nlong.txt (4392 bytes)");
        assert_eq!(t.run("search_files", json!({ "text": "LINE 77" })).unwrap().1, "long.txt:77: line 77");
        t.write("screenshot.txt", "x");
        for (given, hint) in [("missing.txt", "in the folder."), ("sshot.txt", "Did you mean screenshot.txt?"), ("sub/long.txt", "Did you mean long.txt?")] {
            let error = t.run("read_file", json!({ "path": given })).unwrap_err();
            assert!(error.starts_with(&format!("There is no file called {given}")) && error.ends_with(hint), "{error}");
        }
    }

    #[test]
    fn only_harmless_steps_are_safe() {
        let t = Temp::new("harmless");
        t.write("old.txt", "x");
        let write = |path: &str| t.prepare("write_file", json!({ "path": path, "content": "y" })).unwrap();
        for safe in ["new.py", "docs/new.md", "Makefile"] {
            assert_eq!(write(safe).not_safe(&t.1), None, "{safe}");
        }
        let started = if cfg!(windows) { ["run.BAT", "tools/x.ps1", "app.lnk"] } else { ["run.SH", "tools/x.service", "app.desktop"] };
        for asks in ["old.txt", ".env", ".vscode/tasks.json"].iter().chain(&started) {
            assert!(write(asks).not_safe(&t.1).is_some(), "{asks}");
        }
        for (tool, title) in [("list_files", "List the files in the folder?"), ("read_file", "Read old.txt?"), ("search_files", "Search the files in the folder for \"a\"?")] {
            let args = if tool == "read_file" { json!({ "path": "old.txt" }) } else { json!({ "text": "a" }) };
            let step = t.prepare(tool, args).unwrap();
            assert_eq!((step.not_safe(&t.1), step.question(&t.1).title.as_str(), step.question(&t.1).kind), (None, title, "read"));
        }
        assert!(t.prepare("run_command", json!({ "command": "ls" })).unwrap().not_safe(&t.1).is_some());
    }

    #[test]
    fn commands_hide_nothing() {
        let t = Temp::new("commands");
        let run = |command: &str| t.prepare("run_command", json!({ "command": command, "seconds": 9999 }));
        let Ok(Action::Run { limit, .. }) = run("npm test") else { panic!() };
        assert_eq!(limit, Duration::from_secs(600));
        assert_eq!(run("dir\ndel x").unwrap().question(&t.1).added, "dir\ndel x");
        for bad in ["", "echo \u{202e}x", "echo \u{200b}", "echo \u{1b}[2J", "echo a\rdel b"] {
            assert!(run(bad).is_err(), "{bad:?}");
        }
        let file = t.prepare("write_file", json!({ "path": "a.js", "content": "a\u{202e}b" })).unwrap();
        assert_eq!(file.question(&t.1).added, "a<U+202E>b");
    }

    #[test]
    fn long_text_is_shortened() {
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("äbcdefghijklmnop", 8), "äb\n[8 characters left out]\nklmnop");
        assert_eq!((first_line("one", 9), first_line("one\ntwo", 9), first_line("abcdef", 3)), ("one".into(), "one…".into(), "abc…".into()));
    }
}
