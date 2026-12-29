// Looks at a command before it runs. Finds mistakes that would keep it from working, things
// the user should know about, and whether it is safe to run without asking. Only commands
// that are known to just look count as safe.

use crate::folder_tools::Folder;
use std::path::Path;

#[cfg(not(windows))]
#[path = "inspect/bash.rs"]
mod system;
#[cfg(windows)]
#[path = "inspect/powershell.rs"]
mod system;
// Most of its tests don't need Linux.
#[cfg(all(windows, test))]
#[allow(dead_code)]
mod bash;

pub use system::check;

#[derive(Debug, PartialEq)]
pub struct Check {
    /// Why the user has to be asked. None if the command only looks at things in the folder.
    pub reason: Option<String>,
    /// What the user should know before allowing it.
    pub warnings: Vec<String>,
    /// Safe, but it creates a folder.
    pub creates: bool,
    /// It uses git. That has a setting of its own, also if it only looks.
    pub git: bool,
    /// Files it names that don't exist. That is normal if it creates them, but if it
    /// fails they may be misspelled.
    pub not_found: Vec<String>,
}

/// Programs and commands that run what they are given as text.
const RUNS_CODE: [&str; 31] = [
    "cmd", "powershell", "pwsh", "wsl", "invoke-expression", "invoke-command", "start-process", "start-job", "bash", "sh", "dash", "zsh", "eval", "trap",
    "xargs", "parallel", "watch", "flock", "su", "ssh", "python", "python3", "py", "node", "deno", "bun", "perl", "ruby", "php", "awk", "gawk",
];

// PATH and other environment variables

const PATH_FOR_GOOD: &str =
    "Can change environment variables such as PATH for good. A mistake there can keep other programs from working.";
const CHANGES_PATH: &str = "Changes PATH while it runs, so other programs than usual could be started.";
const USES_PATH: &str = "Uses PATH, the list of folders where this computer looks for programs.";
const USES_VARIABLES: &str = "Can read environment variables. PATH is one of them, and some can hold passwords.";

/// The most important of these notes. The others would only repeat it.
fn about_path(found: &[&'static str]) -> Option<&'static str> {
    [PATH_FOR_GOOD, CHANGES_PATH, USES_PATH, USES_VARIABLES].into_iter().find(|note| found.contains(note))
}

/// Whether a name is in a text, and not only the start of a longer name.
fn has_name(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| !text[at + name.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_'))
}

/// What a text for one of `RUNS_CODE` does with them, such as `bash -c 'echo $PATH'`.
fn variables_in(code: &str) -> Option<&'static str> {
    let lower = code.to_lowercase();
    let mut parts = code.split(|c: char| c.is_whitespace() || "\"'`;&|(".contains(c));
    if parts.any(|part| part.starts_with("PATH=") || part.starts_with("PATH+=")) {
        return Some(CHANGES_PATH);
    }
    let path = ["$PATH", "${PATH"].iter().any(|name| has_name(code, name))
        || ["env:path", "env:\\path", "env:/path", "env.path", "%path"].iter().any(|name| has_name(&lower, name));
    let any = ["os.environ", "environ[", "process.env", "getenv", "environmentvariable"].iter().any(|name| lower.contains(name));
    if path { Some(USES_PATH) } else { any.then_some(USES_VARIABLES) }
}

// Git

/// Whether a text for one of `RUNS_CODE` starts git.
fn starts_git(code: &str) -> bool {
    code.split(|c: char| c.is_whitespace() || "\"'`;&|(){}[],".contains(c))
        .filter_map(|part| part.rsplit(['/', '\\']).next())
        .any(|name| name.eq_ignore_ascii_case("git") || name.eq_ignore_ascii_case("git.exe"))
}

const HIDDEN_GIT: &str = "Runs git through another program.";

/// What the user should know about a git command.
fn git_warnings(args: &[String]) -> Vec<&'static str> {
    // Options before the command that have a value.
    const WITH_VALUE: [&str; 7] = ["-c", "-C", "--git-dir", "--work-tree", "--namespace", "--config-env", "--super-prefix"];
    let mut rest = args.iter().map(String::as_str);
    let mut settings = false;
    let command = loop {
        match rest.next() {
            Some(option) if option.starts_with('-') => {
                settings |= option == "-c" || option.starts_with("--config-env") || option.starts_with("--exec-path=");
                if WITH_VALUE.contains(&option) {
                    rest.next();
                }
            }
            other => break other.unwrap_or_default().to_lowercase(),
        }
    };
    let rest: Vec<&str> = rest.collect();
    let has = |wanted: &[&str]| rest.iter().any(|a| wanted.iter().any(|w| a == w || a.strip_prefix(w).is_some_and(|value| value.starts_with('='))));
    let is = |wanted: &[&str]| wanted.contains(&command.as_str());
    settings |= is(&["config"]) && !has(&["--get", "--get-all", "--list", "-l", "get", "list"]) && rest.iter().filter(|a| !a.starts_with('-')).count() != 1;
    let removes = has(&["-f", "--force", "--force-with-lease", "-d", "--delete", "--mirror", "--prune"]) || rest.iter().any(|a| a.starts_with(['+', ':']));

    let mut found = Vec::new();
    let mut warn = |applies: bool, text| {
        if applies {
            found.push(text);
        }
    };
    warn(
        is(&["clean", "checkout", "restore", "stash"])
            || (is(&["reset"]) && has(&["--hard", "--merge", "--keep"]))
            || (is(&["switch"]) && has(&["-f", "--force", "--discard-changes"])),
        "Can throw away changes that are not committed yet.",
    );
    warn(
        is(&["rebase", "filter-branch", "filter-repo", "update-ref", "reflog", "gc", "prune"])
            || (is(&["commit"]) && has(&["--amend"]))
            || (is(&["branch", "tag"]) && has(&["-d", "-D", "-f", "-M", "--delete", "--force"])),
        "Can change or remove commits that exist already.",
    );
    warn(is(&["push"]), "Sends commits to another computer.");
    warn(is(&["push"]) && removes, "Can remove commits on the other computer.");
    warn(is(&["clone", "fetch", "pull", "ls-remote", "submodule"]), "Connects to the internet.");
    warn(settings, "Changes how git works. Some of its settings start other programs.");
    found
}

/// Git commands that only show something.
fn harmless_git(args: &[String]) -> bool {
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

    #[test]
    fn git_warnings_name_the_risk() {
        for (command, expected) in [
            ("status", vec![]),
            ("add .", vec![]),
            ("commit -m x", vec![]),
            ("config user.name", vec![]),
            ("config --list", vec![]),
            ("branch new", vec![]),
            ("reset a.txt", vec![]),
            ("reset --hard", vec!["not committed"]),
            ("checkout .", vec!["not committed"]),
            ("commit --amend -m x", vec!["exist already"]),
            ("branch -D old", vec!["exist already"]),
            ("rebase main", vec!["exist already"]),
            ("push", vec!["Sends commits"]),
            ("-C src push", vec!["Sends commits"]),
            ("--no-pager push origin main", vec!["Sends commits"]),
            ("push --force", vec!["Sends commits", "Can remove"]),
            ("push --force-with-lease=main", vec!["Sends commits", "Can remove"]),
            ("push origin :main", vec!["Sends commits", "Can remove"]),
            ("pull", vec!["internet"]),
            ("config core.pager x", vec!["how git works"]),
            ("-c core.pager=x log", vec!["how git works"]),
            ("-c core.pager=x push", vec!["Sends commits", "how git works"]),
        ] {
            let args: Vec<String> = command.split(' ').map(String::from).collect();
            let found = git_warnings(&args);
            assert!(found.len() == expected.len() && found.iter().zip(&expected).all(|(f, e)| f.contains(e)), "{command}: {found:?}");
        }
    }

    #[test]
    fn code_for_other_programs_is_read() {
        for (code, expected) in [
            ("echo $PATH", Some(USES_PATH)),
            ("echo ${PATH:-x}", Some(USES_PATH)),
            ("echo %Path%", Some(USES_PATH)),
            ("$env:Path -split ';'", Some(USES_PATH)),
            ("console.log(process.env.PATH)", Some(USES_PATH)),
            ("import os; print(os.environ)", Some(USES_VARIABLES)),
            ("ls; PATH=/x:$PATH ls", Some(CHANGES_PATH)),
            ("echo $PATHS %pathext% $env:PathExt $path", None),
            ("for path in src/path; do ls $path; done --environment x", None),
        ] {
            assert_eq!(variables_in(code), expected, "{code}");
        }
        for (code, expected) in [
            ("git push", true),
            ("ls;git push", true),
            ("& 'C:\\Program Files\\Git\\cmd\\git.exe' push", true),
            ("/usr/bin/git log", true),
            ("run(['git', 'push'])", true),
            ("cat .git/config .gitignore", false),
            ("npm install simple-git", false),
        ] {
            assert_eq!(starts_git(code), expected, "{code}");
        }
    }

    #[test]
    fn only_ordinary_repositories_are_plain() {
        let dir = std::env::temp_dir().join(format!("lm-chat-repository-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("my project");
        std::fs::create_dir_all(&root).unwrap();
        let folder = Folder::open(root.to_str().unwrap(), &[]).unwrap();
        let write = |name: &str, content: &[u8]| {
            std::fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
            std::fs::write(root.join(name), content).unwrap();
        };
        let good: &[u8] = b"[core]\n\tbare = false\n[remote \"origin\"]\n\turl = x\n[branch \"main\"]\n\tremote = origin\n";
        write(".git/config", good);
        write(".git/index", b"DIRC\0\0\x81\xa4");
        assert!(plain_repository(&folder));
        for (name, content) in [
            ("HEAD", &b"ref: refs/heads/main"[..]),
            (".gitmodules", b""),
            (".git/commondir", b"../other"),
            (".git/hooks/post-index-change", b"#!/bin/sh"),
        ] {
            write(name, content);
            assert!(!plain_repository(&folder), "{name}");
            std::fs::remove_file(root.join(name)).unwrap();
            assert!(plain_repository(&folder), "{name}");
        }
        for index in [&b"DIRC\0\0\xe0\0\0\0"[..], b"DIRC link\0\0\0\x14"] {
            write(".git/index", index);
            assert!(!plain_repository(&folder));
        }
        write(".git/index", b"");
        for bad in ["\u{feff}[core]\nfsmonitor = x", "fsmonitor = x", "[core] fsmonitor = x", "[core]\nfsmonitor\t= x", "[remote \"a\"]\npromisor = true", "[include]\npath = x"] {
            write(".git/config", bad.as_bytes());
            assert!(!plain_repository(&folder), "{bad}");
        }
        // The folder can also be somewhere in a repository.
        std::fs::remove_dir_all(root.join(".git")).unwrap();
        assert!(plain_repository(&folder));
        std::fs::write(dir.join("HEAD"), "").unwrap();
        assert!(!plain_repository(&folder));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
