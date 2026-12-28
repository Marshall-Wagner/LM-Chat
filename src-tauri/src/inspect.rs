// Looks at a PowerShell command before it runs. Finds mistakes that would keep it from
// working, things the user should know about, and whether it is safe to run without
// asking. Only commands that are known to just look count as safe.

use crate::folder_tools::{first_line, Folder};
use crate::spelling::{closest, did_you_mean};
use crate::terminal::{self, Shell};
use serde::Deserialize;
use std::path::Path;
use std::time::Duration;

/// Has PowerShell itself take the command apart, without running it.
const SCRIPT: &str = include_str!("inspect.ps1");

#[derive(Default, Deserialize)]
#[serde(default)]
struct Report {
    /// It is not a valid command.
    error: Option<String>,
    /// Made up of nothing but commands with plain arguments.
    simple: bool,
    commands: Vec<Command>,
    /// Variables that are used but never set.
    unset: Vec<String>,
    variables: Vec<String>,
    texts: Vec<String>,
    /// Every command there is, if one was not found.
    known: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Command {
    name: String,
    /// Cmdlet, Function, Application, ExternalScript, own, missing or unknown
    kind: String,
    /// What an alias stands for
    target: String,
    /// Module of a cmdlet, path of a program
    source: String,
    /// Commands with the same number are connected by |
    pipeline: i64,
    args: Vec<Arg>,
}

#[derive(Deserialize)]
struct Arg {
    /// name (of a parameter), text, more (of a list) or other (only known when it runs)
    kind: String,
    value: String,
}

#[derive(Debug, PartialEq)]
pub struct Check {
    /// Why the user has to be asked. None if the command only looks at things in the folder.
    pub reason: Option<String>,
    /// What the user should know before allowing it.
    pub warnings: Vec<String>,
    /// Safe, but it creates a folder.
    pub creates: bool,
    /// Files it names that don't exist. That is normal if it creates them, but if it
    /// fails they may be misspelled.
    pub not_found: Vec<String>,
}

/// Err describes a mistake in the command, for the model to correct.
pub async fn check(command: &str, folder: &Folder) -> Result<Check, String> {
    check_for(terminal::shell().await, command, folder).await
}

async fn check_for(shell: &Shell, command: &str, folder: &Folder) -> Result<Check, String> {
    let output = terminal::run_in(shell, SCRIPT, folder.shown().as_ref(), Duration::from_secs(20), &[("LM_CHAT_COMMAND", command)]).await;
    let Some(report) = output.ok().and_then(|o| serde_json::from_str::<Report>(&o.text).ok()) else {
        return Ok(Check { reason: Some("LM Chat could not check it.".into()), warnings: Vec::new(), creates: false, not_found: Vec::new() });
    };
    let folder = folder.clone();
    tauri::async_runtime::spawn_blocking(move || judge(&report, &folder)).await.map_err(|e| e.to_string())?
}

fn judge(report: &Report, folder: &Folder) -> Result<Check, String> {
    if let Some(error) = &report.error {
        return Err(format!("PowerShell can't read this command: {error}"));
    }
    let mistakes: Vec<String> = variable_mistakes(report).into_iter().chain(missing_commands(report, folder)).collect();
    if !mistakes.is_empty() {
        return Err(mistakes.join("\n"));
    }
    let warnings = warnings(report, folder);
    let reason = report
        .commands
        .iter()
        .find_map(|c| not_safe(c, report, folder))
        .or_else(|| (!report.simple || report.commands.is_empty()).then(|| "LM Chat can't tell in advance everything it does.".into()))
        .or_else(|| (!warnings.is_empty()).then(|| "It needs a closer look.".into()));
    let texts = report.commands.iter().flat_map(|c| &c.args).filter(|a| a.kind == "text" || a.kind == "more").map(|a| &a.value);
    let not_found = texts
        .filter(|t| t.contains('.') && !t.contains(char::is_whitespace) && folder.find(t).is_ok_and(|path| !path.exists()))
        .cloned()
        .collect();
    let creates = report.commands.iter().any(|c| ["mkdir", "new-item"].contains(&c.target.to_lowercase().as_str()));
    Ok(Check { reason, warnings, creates, not_found })
}

// Mistakes

/// Commands that can set variables in ways that are not visible beforehand.
const SETS_VARIABLES: [&str; 4] = ["set-variable", "new-variable", "invoke-expression", "import-module"];

fn variable_mistakes(report: &Report) -> Vec<String> {
    let mut found = Vec::new();
    let is = |c: &Command, names: &[&str]| names.contains(&c.target.to_lowercase().trim_end_matches(".exe"));
    let hidden = report.commands.iter().any(|c| {
        is(c, &SETS_VARIABLES)
            || ["ExternalScript", "unknown", "own"].contains(&c.kind.as_str())
            || c.args.iter().any(|a| a.kind == "name" && ["ov", "outvariable", "ev", "errorvariable", "pv", "pipelinevariable"].contains(&a.value.to_lowercase().as_str()))
    });
    let set = report.variables.iter().filter(|v| !report.unset.contains(v) && !v.contains(':'));
    for name in &report.unset {
        if let Some(name) = name.strip_prefix("env:") {
            let all: Vec<String> = std::env::vars_os().filter_map(|(k, _)| k.into_string().ok()).collect();
            // Asking for one that is not set is normal, a misspelled one is not.
            if let [first, ..] = closest(name, all.iter().map(String::as_str))[..] {
                found.push(format!("The environment variable {name} is not set. Did you mean $env:{first}?"));
            }
        } else if std::env::var_os(name).is_some() {
            found.push(format!("${name} is empty in PowerShell. Environment variables are written like this: $env:{name}"));
        } else if !hidden {
            let similar: Vec<String> = closest(name, set.clone().map(String::as_str)).iter().map(|v| format!("${v}")).collect();
            found.push(format!(
                "${name} is never set, so it would be empty. Every command starts fresh, without the variables of earlier ones.{}",
                did_you_mean(&similar)
            ));
        }
    }
    // The way cmd writes variables.
    if !report.commands.iter().any(|c| is(c, &["cmd", "setx", "reg", "schtasks", "powershell", "pwsh"])) {
        for text in report.commands.iter().flat_map(|c| &c.args).filter(|a| a.kind != "name").map(|a| &a.value) {
            for name in text.split('%').skip(1).step_by(2) {
                if text.contains(&format!("%{name}%")) && !name.is_empty() && !name.contains(['=', ' ']) && std::env::var_os(name).is_some() {
                    found.push(format!("%{name}% does not work in PowerShell. Use $env:{name}"));
                }
            }
        }
    }
    found.dedup();
    found
}

/// PowerShell's word for common Unix commands, and for some that only Windows PowerShell has.
const TRANSLATED: [(&str, &str); 11] = [
    ("grep", "Select-String"),
    ("head", "Get-Content -TotalCount 10"),
    ("tail", "Get-Content -Tail 10"),
    ("touch", "New-Item"),
    ("which", "Get-Command"),
    ("wc", "Measure-Object"),
    ("export", "$env:NAME = 'value'"),
    ("sudo", "the command without sudo"),
    ("open", "Invoke-Item"),
    ("wget", "Invoke-WebRequest"),
    ("gwmi", "Get-CimInstance"),
];

fn missing_commands(report: &Report, folder: &Folder) -> Vec<String> {
    let mut found = Vec::new();
    // Something before it may create the program, or change to the folder it is in.
    let (mut may_create, mut moved) = (false, false);
    for c in &report.commands {
        let path = c.name.contains(['\\', '/']);
        if c.kind == "missing" && !may_create && !(path && moved) {
            let hint = match TRANSLATED.iter().find(|(name, _)| c.name.eq_ignore_ascii_case(name)) {
                Some((_, instead)) => format!(" In PowerShell, use {instead}."),
                None if path => did_you_mean(&folder.similar(&c.name)),
                None => did_you_mean(&closest(&c.name, report.known.iter().map(|name| name.trim_end_matches(".exe")))),
            };
            let where_ = if path { "" } else { " on this computer or in its PATH" };
            found.push(format!("There is no program or command called {}{where_}.{hint}", c.name));
        }
        let target = c.target.to_lowercase();
        let moves = ["set-location", "push-location"].contains(&target.as_str());
        moved |= moves;
        may_create |= !moves && !LOOKS.contains(&target.as_str()) && !READS.iter().any(|(name, ..)| *name == target) && c.kind != "missing";
    }
    found.dedup();
    found
}

// Warnings

fn warnings(report: &Report, folder: &Folder) -> Vec<String> {
    let mut found: Vec<String> = outside(report, folder).iter().take(5).map(|p| format!("Uses {p}, which is outside the folder.")).collect();
    let texts: Vec<String> = report.texts.iter().map(|t| t.to_lowercase()).collect();
    let has = |wanted: &[&str]| texts.iter().any(|t| wanted.contains(&t.as_str()));
    let mut warn = |applies: bool, text: &str| {
        if applies && !found.iter().any(|f| f == text) {
            found.push(text.into());
        }
    };
    for c in &report.commands {
        let target = c.target.to_lowercase();
        let target = target.trim_end_matches(".exe");
        let args: Vec<String> = c.args.iter().map(|a| a.value.to_lowercase()).collect();
        let arg = |wanted: &[&str]| args.iter().any(|a| wanted.contains(&a.trim_start_matches('-')));
        let words = |wanted: &[&str]| args.iter().any(|a| a.split(|c: char| !c.is_alphanumeric()).any(|w| wanted.contains(&w)));
        let subcommand = args.iter().find(|a| !a.starts_with('-')).map_or("", String::as_str);
        warn(
            ["remove-item", "clear-content", "clear-item", "format-volume", "clear-disk"].contains(&target)
                || (target == "cmd" && words(&["del", "erase", "rd", "rmdir", "format"]))
                || (target == "robocopy" && arg(&["/mir", "/purge", "/move"])),
            "Deletes something. It will not be in the Recycle Bin.",
        );
        if target == "git" {
            warn(
                subcommand == "clean" || (subcommand == "reset" && arg(&["hard"])) || ["checkout", "restore", "stash"].contains(&subcommand),
                "Can throw away changes that are not committed yet.",
            );
            warn(subcommand == "push", "Sends commits to another computer.");
        }
        warn(
            ["invoke-webrequest", "invoke-restmethod", "start-bitstransfer", "curl", "wget", "ssh", "scp", "ftp"].contains(&target),
            "Connects to the internet.",
        );
        warn(
            target == "invoke-expression" || (["powershell", "pwsh"].contains(&target) && arg(&["enc", "encodedcommand", "e", "ec"])),
            "Runs something that is not visible here.",
        );
        warn(["stop-process", "taskkill", "stop-computer", "restart-computer", "shutdown", "stop-service"].contains(&target), "Can close programs or turn off the computer.");
        warn(target == "runas" || arg(&["runas"]), "Asks for administrator rights.");
        warn(["set-executionpolicy", "set-mppreference", "add-mppreference", "reg", "regedit", "sc", "bcdedit", "netsh"].contains(&target), "Changes how Windows works.");
        warn(target == "setx", PATH_FOR_GOOD);
    }
    warn(has(&["setenvironmentvariable"]) || texts.iter().any(|t| t.starts_with("hk") && t.ends_with("\\environment")), PATH_FOR_GOOD);
    warn(has(&["delete"]), "Deletes something. It will not be in the Recycle Bin.");
    // Those that are certainly empty were refused already.
    for name in report.unset.iter().filter(|n| !n.starts_with("env:")) {
        found.push(format!("${name} is probably never set. It would be empty."));
    }
    found
}

const PATH_FOR_GOOD: &str =
    "Changes environment variables such as PATH for good. A mistake there can keep other programs from working.";

/// Places outside the folder that a command mentions.
fn outside(report: &Report, folder: &Folder) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for text in &report.texts {
        // The whole text is a path, or there are some in it.
        let whole = is_absolute(text) || text.starts_with('~') || text.replace('/', "\\").split('\\').any(|part| part == "..");
        let paths = if whole { vec![text.trim()] } else { absolute_paths(text) };
        found.extend(paths.into_iter().filter(|p| !stays_inside(p, folder)).map(|p| first_line(p, 80)));
    }
    for name in &report.variables {
        let value = match name.strip_prefix("env:") {
            Some(name) => std::env::var(name).unwrap_or_default(),
            None if name.eq_ignore_ascii_case("home") => "~".into(),
            None => continue,
        };
        if (is_absolute(&value) || value == "~") && !value.contains(';') && !stays_inside(&value, folder) {
            found.push(format!("${name}"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    found.retain(|p| seen.insert(p.to_lowercase()));
    found
}

/// `C:\x`, `\\server\x`, or another drive such as `HKLM:\x`.
fn is_absolute(text: &str) -> bool {
    let text = text.trim().replace('/', "\\");
    let drive = text.split_once(':').is_some_and(|(drive, rest)| {
        !drive.is_empty() && drive.chars().all(char::is_alphanumeric) && !rest.starts_with("\\\\") && (rest.starts_with('\\') || rest.is_empty())
    });
    drive || text.starts_with("\\\\")
}

/// Paths like `C:\x` somewhere in a text, up to the next space or quote.
fn absolute_paths(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    (1..bytes.len().saturating_sub(1))
        .filter(|&i| bytes[i] == b':' && matches!(bytes[i + 1], b'\\' | b'/') && bytes[i - 1].is_ascii_alphabetic())
        .filter(|&i| i == 1 || !bytes[i - 2].is_ascii_alphanumeric())
        .map(|i| {
            let rest = &text[i - 1..];
            &rest[..rest.find(|c: char| c.is_whitespace() || "\"'<>|;,)".contains(c)).unwrap_or(rest.len())]
        })
        .collect()
}

/// Whether a path argument can only lead to places in the folder. * is allowed at the end.
fn stays_inside(path: &str, folder: &Folder) -> bool {
    let path = path.trim().replace('/', "\\");
    if path.starts_with('~') || path.contains('`') {
        return false;
    }
    let (parent, last) = path.rsplit_once('\\').unwrap_or(("", &path));
    let path = if last.contains(['*', '?', '[']) { parent } else { &path };
    folder.find(path).is_ok()
}

// What is safe

/// Commands that only show or rearrange what they are given.
const LOOKS: [&str; 16] = [
    "get-location", "get-date", "get-command", "select-object", "sort-object", "measure-object", "group-object", "where-object",
    "format-table", "format-list", "format-wide", "out-string", "out-null", "compare-object", "write-output", "write-host",
];

/// Commands that read files, with their switches, parameters with a value, and
/// parameters with a path. Any other parameter is not considered safe.
type Reader = (&'static str, &'static [&'static str], &'static [&'static str], &'static [&'static str]);
const READS: [Reader; 7] = [
    ("get-childitem", &["recurse", "force", "file", "directory", "name", "hidden"], &["depth"], &["path", "literalpath", "filter", "include", "exclude"]),
    ("get-content", &["raw"], &["totalcount", "head", "first", "tail", "last", "encoding"], &["path", "literalpath"]),
    ("get-item", &["force"], &[], &["path", "literalpath"]),
    ("get-filehash", &[], &["algorithm"], &["path", "literalpath"]),
    ("select-string", &["casesensitive", "simplematch", "list", "quiet", "notmatch", "allmatches"], &["pattern", "context", "encoding"], &["path", "literalpath", "include", "exclude"]),
    ("test-path", &[], &["pathtype"], &["path", "literalpath"]),
    ("resolve-path", &["relative"], &[], &["path", "literalpath"]),
];

/// These don't change what comes out of Get-ChildItem.
const KEEPS_FILES: [&str; 4] = ["get-childitem", "get-item", "where-object", "sort-object"];

/// Why a command can't run without asking. None if it is safe.
fn not_safe(c: &Command, report: &Report, folder: &Folder) -> Option<String> {
    let target = c.target.to_lowercase();
    let built_in = c.kind == "Cmdlet" && ["Core", "Management", "Utility"].iter().any(|m| c.source == format!("Microsoft.PowerShell.{m}"));
    let vague = || Some(format!("It uses {}, and LM Chat can't tell in advance what that will do.", first_line(&c.name, 40)));
    if c.args.iter().any(|a| a.kind == "other") {
        return vague();
    }
    if built_in && LOOKS.contains(&target.as_str()) {
        let looks_up = target == "get-command" && c.args.iter().any(|a| a.value.contains(['\\', '/', ':']));
        return if looks_up { vague() } else { None };
    }
    if let Some(reader) = READS.iter().find(|(name, ..)| built_in && *name == target) {
        let paths = match reader_paths(c, reader) {
            Some(paths) => paths,
            None => return vague(),
        };
        let wild = |p: &str| p.contains(['*', '?', '[']);
        if let Some(path) = paths.iter().find(|p| p.rsplit_once(['\\', '/']).is_some_and(|(parent, _)| wild(parent))) {
            return Some(format!("LM Chat can't tell in advance which folders {} stands for.", first_line(path, 80)));
        }
        if let Some(path) = paths.iter().find(|p| !stays_inside(p, folder)) {
            return Some(format!("It reads {}, which is outside the folder.", first_line(path, 80)));
        }
        let others: Vec<&Command> = report.commands.iter().filter(|o| o.pipeline == c.pipeline).collect();
        let place = others.iter().position(|o| std::ptr::eq(*o, c)).unwrap_or(0);
        // -Name gives only names, which are then looked for in another folder.
        let only_names = |o: &Command| o.args.iter().any(|a| a.kind == "name" && a.value.eq_ignore_ascii_case("name"));
        if target != "select-string" && others[..place].iter().any(|o| only_names(o) || !KEEPS_FILES.contains(&o.target.to_lowercase().as_str())) {
            return Some("It reads files, and LM Chat can't tell in advance which ones.".into());
        }
        // PowerShell follows links, which can lead out of the folder.
        // Get-ChildItem | Get-ChildItem goes one folder deeper each time.
        let deeper = others.iter().filter(|o| o.target.eq_ignore_ascii_case("get-childitem")).count() > 1;
        let recurse = deeper || c.args.iter().any(|a| a.kind == "name" && ["recurse", "depth"].contains(&a.value.to_lowercase().as_str()));
        let several = recurse || others.len() > 1 || paths.iter().any(|p| wild(p));
        let start = |p: &str| if wild(p) { p.rsplit_once(['\\', '/']).map_or("", |(parent, _)| parent).to_string() } else { p.to_string() };
        let starts = if paths.is_empty() { vec![String::new()] } else { paths.iter().map(|p| start(p)).collect() };
        if several && starts.iter().any(|s| folder.find(s).map_or(true, |dir| has_links(&dir, recurse))) {
            return Some("There are links in this folder, which can lead to other places.".into());
        }
        return None;
    }
    if makes_folder(c, &target, built_in, folder) {
        return None;
    }
    if c.kind == "Application" && !is_in(&c.source, folder) {
        let program = target.trim_end_matches(".exe").trim_end_matches(".cmd");
        if program == "git" && harmless_git(&c.args) && plain_repository(folder) {
            return None;
        }
        let version = matches!(&c.args[..], [a] if a.value == "--version");
        if version && ["git", "node", "npm", "python", "py", "java", "pip"].contains(&program) {
            return None;
        }
    }
    match c.kind.as_str() {
        "Application" => Some(format!("It runs the program {}, and LM Chat can't tell what that will do.", first_line(&c.name, 40))),
        "Cmdlet" | "Function" => Some(format!("{} is not on the list of commands that only look.", c.target)),
        _ => vague(),
    }
}

/// The path arguments of a command that reads files. None if it has parameters that are
/// not known to be safe.
fn reader_paths<'a>(c: &'a Command, (name, switches, values, paths): &Reader) -> Option<Vec<&'a str>> {
    let mut found = Vec::new();
    // Whether the next text, and the rest of a list, is a path.
    let (mut next, mut list) = (None, false);
    let mut pattern_given = *name != "select-string" || c.args.iter().any(|a| a.kind == "name" && a.value.eq_ignore_ascii_case("pattern"));
    for arg in &c.args {
        let value = arg.value.to_lowercase();
        match arg.kind.as_str() {
            "name" if next.is_some() => return None, // the one before has no value
            "name" if switches.contains(&value.as_str()) => {}
            "name" if values.contains(&value.as_str()) => next = Some(false),
            "name" if paths.contains(&value.as_str()) => next = Some(true),
            "name" => return None,
            "text" => {
                list = next.take().unwrap_or_else(|| std::mem::replace(&mut pattern_given, true));
                if list {
                    found.push(arg.value.as_str());
                }
            }
            "more" if list => found.push(arg.value.as_str()),
            "more" => {}
            _ => return None,
        }
    }
    next.is_none().then_some(found)
}

/// `mkdir docs`, or the same with New-Item.
fn makes_folder(c: &Command, target: &str, built_in: bool, folder: &Folder) -> bool {
    let (mut paths, mut kind, mut name) = (Vec::new(), String::new(), String::new());
    for arg in &c.args {
        match arg.kind.as_str() {
            "name" => name = arg.value.to_lowercase(),
            _ if name == "itemtype" => kind = std::mem::take(&mut name) + &arg.value.to_lowercase(),
            _ if ["", "path"].contains(&name.as_str()) => paths.push(arg.value.as_str()),
            _ => return false,
        }
        if !["", "itemtype", "path"].contains(&name.as_str()) {
            return false;
        }
    }
    let command = (target == "mkdir" && c.kind == "Function" && c.source.is_empty() && kind.is_empty())
        || (target == "new-item" && built_in && kind == "itemtypedirectory");
    let ordinary = |p: &&str| !p.contains(['*', '?', '[']) && !p.split(['\\', '/']).any(|part| part.starts_with('.')) && stays_inside(p, folder);
    command && !paths.is_empty() && paths.iter().all(ordinary)
}

/// Git commands that only show something.
fn harmless_git(args: &[Arg]) -> bool {
    // PowerShell reads `-s` as the name of a parameter.
    let args: Vec<String> = args.iter().map(|a| if a.kind == "name" { format!("-{}", a.value) } else { a.value.clone() }).collect();
    let Some((command, rest)) = args.split_first() else { return false };
    let flags: &[&str] = match command.as_str() {
        "status" => &["-s", "--short", "-b", "--branch", "--porcelain"],
        "branch" => &["-a", "-r", "-v", "-vv", "--all", "--list", "--show-current"],
        "log" | "diff" | "show" => {
            &["--oneline", "--stat", "--shortstat", "--name-only", "--name-status", "--graph", "--all", "--cached", "--staged", "--decorate", "-p", "--patch", "--"]
        }
        _ => return false,
    };
    rest.iter().all(|arg| {
        let number = arg.strip_prefix('-').is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        // Commits and paths. With a path elsewhere, git diff compares any two files.
        let name = command != "branch"
            && !arg.starts_with(['-', '/', '~'])
            && arg.chars().all(|c| c.is_alphanumeric() || "_./~^@{}-".contains(c))
            && !arg.split('/').any(|part| part == "..");
        flags.contains(&arg.as_str()) || number || name
    })
}

/// Settings and hooks of a repository can make git start other programs. Only an ordinary
/// repository is fine, and git must not be able to mistake another folder for one.
fn plain_repository(folder: &Folder) -> bool {
    let root = folder.find("").unwrap_or_default();
    root.ancestors().all(|dir| {
        let git = dir.join(".git");
        // Without .git, a folder with a file called HEAD can be a repository itself.
        !dir.join("HEAD").exists() && (!git.exists() || (plain_settings(&git) && !dir.join(".gitmodules").exists()))
    })
}

fn plain_settings(git: &Path) -> bool {
    // Settings that are kept elsewhere, and hooks that run even if git only shows something.
    if ["commondir", "hooks/post-index-change", "hooks/post-index-change.exe"].iter().any(|name| git.join(name).exists()) {
        return false;
    }
    // Repositories inside this one have settings of their own. The first is the mark of
    // one in the list of files, the second means that the list goes on in another file.
    let index = std::fs::read(git.join("index")).unwrap_or_default();
    if index.windows(6).any(|part| part.starts_with(&[0, 0, 0xe0, 0]) || part == b"link\0\0") {
        return false;
    }
    let Ok(config) = std::fs::read_to_string(git.join("config")) else { return false };
    let mut known: &[&str] = &[];
    config.lines().map(|line| line.trim().to_lowercase()).filter(|line| !line.is_empty() && !line.starts_with(['#', ';'])).all(|line| {
        if let Some(name) = line.strip_prefix('[') {
            known = match name.split([' ', ']', '.']).next().unwrap_or_default() {
                "core" => &["repositoryformatversion", "filemode", "bare", "logallrefupdates", "symlinks", "ignorecase", "autocrlf", "eol", "safecrlf", "longpaths"],
                "remote" => &["url", "fetch", "pushurl"],
                "branch" => &["remote", "merge", "rebase", "vscode-merge-base"],
                "user" => &["name", "email"],
                _ => return false,
            };
            return line.find(']') == Some(line.len() - 1);
        }
        known.contains(&line.split(['=', ' ']).next().unwrap_or_default())
    })
}

fn is_in(program: &str, folder: &Folder) -> bool {
    std::fs::canonicalize(program).map_or(true, |path| folder.find("").is_ok_and(|root| path.starts_with(root)))
}

/// Whether there are links in a folder, or too many files to be sure.
fn has_links(start: &Path, recurse: bool) -> bool {
    let (mut folders, mut checked) = (vec![start.to_path_buf()], 0);
    while let Some(dir) = folders.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            checked += 1;
            let Ok(kind) = entry.file_type() else { return true };
            if kind.is_symlink() || checked > 100_000 {
                return true;
            }
            if recurse && kind.is_dir() {
                folders.push(entry.path());
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A folder with some files, inside another one that must stay out of reach.
    struct Temp(PathBuf, Folder);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("lm-chat-inspect-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("my project/src")).unwrap();
            for file in ["secret.txt", "my project/a.txt", "my project/screenshot.ps1", "my project/src/b.py"] {
                std::fs::write(dir.join(file), "text").unwrap();
            }
            let folder = Folder::open(dir.join("my project").to_str().unwrap(), &[]).unwrap();
            Self(dir, folder)
        }

        fn check_for(&self, shell: &Shell, commands: &[&str]) -> Vec<Result<Check, String>> {
            tauri::async_runtime::block_on(futures_util::future::join_all(commands.iter().map(|c| check_for(shell, c, &self.1))))
        }

        /// Checks several commands at once. Every version has to come to the same answer.
        fn check(&self, commands: &[&str]) -> Vec<Result<Check, String>> {
            let newest = self.check_for(newest(), commands);
            let safe = |result: &Result<Check, String>| result.as_ref().map(|check| check.reason.is_none()).ok();
            for ((command, new), old) in commands.iter().zip(&newest).zip(self.check_for(&Shell::windows(), commands)) {
                assert_eq!(safe(new), safe(&old), "{command}: {new:?} but {old:?}");
            }
            newest
        }
    }

    fn newest() -> &'static Shell {
        tauri::async_runtime::block_on(terminal::shell())
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir(self.0.join("my project/src/link"));
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn looking_around_is_safe() {
        let t = Temp::new("safe");
        let inside = format!("Get-Content '{}\\a.txt'", t.1.shown());
        let commands = [
            "ls", "dir src", "Get-ChildItem -Recurse *.py | sort Length -Descending | select -First 5 Name, Length",
            "cat a.txt", "Get-Content -Path a.txt, src/b.py -TotalCount 5", "gci -File | Select-String -Pattern text", "Select-String text *.txt",
            &inside, "Get-ChildItem -Recurse -File | Get-Content", "Test-Path .\\src; echo done", "gci | where Length -gt 10 | measure",
            "mkdir docs\\new", "New-Item -ItemType Directory -Path docs", "git --version", "git status -s", "git log --oneline -5 main..dev", "pwd",
        ];
        for (command, result) in commands.iter().zip(t.check(&commands)) {
            let check = result.unwrap_or_else(|e| panic!("{command}: {e}"));
            assert_eq!((check.reason, check.warnings), (None, vec![]), "{command}");
        }
    }

    #[test]
    fn everything_else_asks() {
        let t = Temp::new("asks");
        let commands = [
            // changes something
            "Set-Content a.txt x", "echo x > a.txt", "ls | Out-File list.txt", "New-Item b.txt", "New-Item -ItemType Junction -Path j -Target ..", "Copy-Item a.txt b.txt",
            "mkdir .git\\hooks", "mkdir ..\\x", "git commit -m x", "git branch new", "git diff --output=x", "git log --exec-path=.", "Rename-Item a.txt b.txt",
            // runs a program or script
            "node -e 1", ".\\screenshot.ps1", ". .\\screenshot.ps1", "git -c core.pager=calc log", "cmd /c dir", "node --version --eval 1",
            // reads something outside
            "cat ..\\secret.txt", "Get-Content src\\..\\..\\secret.txt", "ls C:\\", "ls ~", "ls /", "cat \\\\server\\x", "Get-ChildItem Env:", "Get-ChildItem HKCU:\\", "ls ..\\*",
            "Select-String text ..\\secret.txt", "Select-String -Pattern a, b ..\\secret.txt", "Get-Content -Path a.txt, ..\\secret.txt", "git diff a.txt ../secret.txt",
            "Get-Content a.txt | Get-Content", "echo ..\\secret.txt | cat", "gci | select -ExpandProperty Parent | gci", "cd ..; ls", "cat a.txt:stream", "ls s*\\..\\..",
            // can't be known in advance
            "ls $PWD", "ls (Get-Location)", "ls | % { rm $_ }", "ls | where { rm $_ }", "Get-Content a.txt -Wait", "ls \"$(rm a.txt)\"", "ls -Path", "",
            "cat Temp:\\x", "ls -FollowSymlink", "cat a.txt -AsByteStream", // only in PowerShell 7
            "Get-ChildItem | Format-Table @{ e = { rm a.txt } }", "cat s*\\b.py", "cat [s]rc\\b.py", "ls src -Name | cat", "using module .\\screenshot.ps1; ls",
        ];
        for (command, result) in commands.iter().zip(t.check(&commands)) {
            let check = result.unwrap_or_else(|e| panic!("{command}: {e}"));
            assert!(check.reason.is_some(), "{command}");
        }
        assert_eq!(std::fs::read_dir(t.1.find("").unwrap()).unwrap().count(), 3, "nothing may run while checking");
    }

    #[test]
    fn links_and_repository_settings_ask() {
        let t = Temp::new("links");
        let root = t.0.join("my project");
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/config"), "[core]\n\tbare = false\n[remote \"origin\"]\n\turl = x\n").unwrap();
        let commands = ["ls", "ls -Recurse", "ls src", "ls src\\*", "ls src | cat", "cat src\\link\\secret.txt", "git status", "ls | ls | cat"];
        let safe = |t: &Temp| -> Vec<bool> { t.check(&commands).into_iter().map(|c| c.unwrap().reason.is_none()).collect() };
        assert_eq!(safe(&t), [true; 8]);

        let made = std::process::Command::new("cmd").arg("/c").arg("mklink").arg("/J").arg(root.join("src").join("link")).arg(&t.0).output().unwrap();
        assert!(made.status.success());
        std::fs::write(root.join(".git/config"), "[core]\n\tfsmonitor = calc.exe\n").unwrap();
        assert_eq!(safe(&t), [true, false, true, false, false, false, false, false]);
    }

    #[test]
    fn only_ordinary_repositories_are_plain() {
        let t = Temp::new("repository");
        let root = t.0.join("my project");
        let write = |name: &str, content: &[u8]| {
            std::fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
            std::fs::write(root.join(name), content).unwrap();
        };
        let good: &[u8] = b"[core]\n\tbare = false\n[remote \"origin\"]\n\turl = x\n[branch \"main\"]\n\tremote = origin\n";
        write(".git/config", good);
        write(".git/index", b"DIRC\0\0\x81\xa4");
        assert!(plain_repository(&t.1));
        for (name, content) in [
            ("HEAD", &b"ref: refs/heads/main"[..]),
            (".gitmodules", b""),
            (".git/commondir", b"../other"),
            (".git/hooks/post-index-change", b"#!/bin/sh"),
        ] {
            write(name, content);
            assert!(!plain_repository(&t.1), "{name}");
            std::fs::remove_file(root.join(name)).unwrap();
            assert!(plain_repository(&t.1), "{name}");
        }
        for index in [&b"DIRC\0\0\xe0\0\0\0"[..], b"DIRC link\0\0\0\x14"] {
            write(".git/index", index);
            assert!(!plain_repository(&t.1));
        }
        write(".git/index", b"");
        for bad in ["\u{feff}[core]\nfsmonitor = x", "fsmonitor = x", "[core] fsmonitor = x", "[core]\nfsmonitor\t= x", "[remote \"a\"]\npromisor = true", "[include]\npath = x"] {
            write(".git/config", bad.as_bytes());
            assert!(!plain_repository(&t.1), "{bad}");
        }
        // The folder can also be somewhere in a repository.
        std::fs::remove_dir_all(root.join(".git")).unwrap();
        assert!(plain_repository(&t.1));
        std::fs::write(t.0.join("HEAD"), "").unwrap();
        assert!(!plain_repository(&t.1));
    }

    #[test]
    fn mistakes_are_explained() {
        let t = Temp::new("mistakes");
        let cases = [
            ("echo $PATH", "$env:PATH"),
            ("echo %PATH%", "$env:PATH"),
            ("echo $env:PAHT", "Did you mean $env:P"),
            ("Remove-Item -Recurse \"$DIR\\x\"", "$DIR is never set"),
            ("$folder = 'src'; ls $fodler", "Did you mean $folder?"),
            ("gti status", "Did you mean git"),
            ("Get-ChildItme", "Did you mean Get-ChildItem"),
            (".\\sshot.ps1", "Did you mean screenshot.ps1?"),
            ("ls; grep x a.txt", "called grep"),
            ("echo 'unfinished", "can't read this command"),
        ];
        // Git for Windows can bring grep along.
        let results = t.check(&cases.map(|(command, _)| command));
        for ((command, expected), result) in cases.iter().zip(results) {
            match result {
                Err(e) => assert!(e.contains(expected), "{command}: {e}"),
                Ok(check) => assert!(command.contains("grep") && check.reason.is_some(), "{command}: {check:?}"),
            }
        }
        // These are fine.
        let fine = [
            "echo $env:PATH $HOME $PWD $null", "$x = 1; echo $x", "foreach ($f in ls) { $f.Name }", "if ($env:LM_CHAT_NOT_SET) { ls }", "function Foo($a) { $a }; Foo 1",
            "cd src; .\\not-here.ps1", "npm install -g sshot; sshot", "ls | % { $_.Name }", "echo 100%", "ls -ov files; $files.Count",
        ];
        for (command, result) in fine.iter().zip(t.check(&fine)) {
            assert!(result.is_ok(), "{command}: {result:?}");
        }
    }

    #[test]
    fn versions_differ_in_what_they_can_read() {
        let t = Temp::new("versions");
        let new_words = ["ls && cat a.txt", "ls src || ls", "Test-Path src && Test-Path a.txt && ls | sort Name"];
        let not_safe = [
            "ls &", "ls | cat &", "ls && ls &", "ls && rm a.txt", "ls || rm a.txt", "cat ..\\secret.txt && ls", "ls && cat ..\\secret.txt", "cd .. && ls",
            "$true ? (ls) : (rm a.txt)", "$x = $null; $x ??= rm a.txt", "(ls)?.Delete()", "ls && ./screenshot.ps1", "ls clean{ rm a.txt }",
        ];
        for result in t.check_for(&Shell::windows(), &new_words) {
            assert!(result.as_ref().is_err_and(|e| e.contains("can't read this command")), "{result:?}");
        }
        if newest().description().starts_with("Windows") {
            return; // there is no other version on this computer
        }
        for (command, result) in new_words.iter().zip(t.check_for(newest(), &new_words)) {
            assert_eq!(result, Ok(Check { reason: None, warnings: vec![], creates: false, not_found: vec![] }), "{command}");
        }
        for (command, result) in not_safe.iter().zip(t.check_for(newest(), &not_safe)) {
            assert!(result.as_ref().map_or(true, |check| check.reason.is_some()), "{command}: {result:?}");
        }
        for (command, instead) in [("wget https://example.com", "Invoke-WebRequest"), ("gwmi Win32_BIOS", "Get-CimInstance")] {
            // Other programs can bring wget along.
            let result = t.check_for(newest(), &[command]).remove(0);
            assert!(result.as_ref().map_or_else(|e| e.contains(instead), |check| check.reason.is_some()), "{command}: {result:?}");
        }
        assert_eq!(std::fs::read_dir(t.1.find("").unwrap()).unwrap().count(), 3, "nothing may run while checking");
    }

    #[test]
    fn missing_files_are_noticed() {
        let t = Temp::new("missing");
        let checks = t.check(&["cat a.txt, sshot.ps1, src/b.py", "echo 'one. two' *.txt ../x.txt"]);
        let missing: Vec<_> = checks.into_iter().map(|c| c.unwrap().not_found).collect();
        assert_eq!(missing, [vec!["sshot.ps1".to_string()], vec![]]);
        assert_eq!(t.1.similar("sshot.ps1"), ["screenshot.ps1"]);
    }

    #[test]
    fn warnings_name_the_risk() {
        let t = Temp::new("warnings");
        let cases = [
            ("rm a.txt", "Deletes"),
            ("cmd /c \"del /q C:\\x\\y.txt\"", "Uses C:\\x\\y.txt, which is outside"),
            ("cmd /c \"rd /s /q src\"", "Deletes"),
            ("[IO.File]::Delete('a.txt')", "Deletes"),
            ("Copy-Item a.txt C:\\Windows", "Uses C:\\Windows, which is outside"),
            ("Copy-Item a.txt \"$env:TEMP\\x\"", "Uses $env:TEMP, which is outside"),
            ("Copy-Item a.txt ..\\x", "Uses ..\\x, which is outside"),
            ("setx PATH \"$env:PATH;C:\\tools\"", "Changes environment variables such as PATH for good"),
            ("[Environment]::SetEnvironmentVariable('Path', 'x', 'User')", "Changes environment variables such as PATH for good"),
            ("Start-Process notepad -Verb RunAs", "administrator"),
            ("git reset --hard", "not committed"),
            ("git push", "another computer"),
            ("iwr https://example.com -OutFile x", "internet"),
            ("iex 'ls'", "not visible"),
            ("Set-ItemProperty HKCU:\\Software\\x a 1", "Uses HKCU:\\Software\\x"),
        ];
        for ((command, expected), result) in cases.iter().zip(t.check(&cases.map(|(command, _)| command))) {
            let check = result.unwrap_or_else(|e| panic!("{command}: {e}"));
            assert!(check.reason.is_some() && check.warnings.iter().any(|w| w.contains(expected)), "{command}: {check:?}");
        }
        let calm = ["npm test", "python src/b.py https://example.com/a", "git commit -m 'a/b: c'", "Set-Content a.txt x"];
        for (command, result) in calm.iter().zip(t.check(&calm)) {
            // npm or python may not be installed.
            assert!(result.as_ref().map_or(true, |c| c.warnings.is_empty()), "{command}: {result:?}");
        }
    }

    #[test]
    fn paths_in_longer_texts() {
        assert_eq!(absolute_paths("del C:\\a\\b.txt & x \"D:/c d\" https://e.com file:///F:/g"), ["C:\\a\\b.txt", "D:/c", "F:/g"]);
        assert!(is_absolute("C:\\x") && is_absolute("\\\\s\\x") && is_absolute("HKLM:\\x") && is_absolute("Env:"));
        assert!(!is_absolute("https://x") && !is_absolute("a/b") && !is_absolute("note: text") && !is_absolute("/c"));
    }
}
