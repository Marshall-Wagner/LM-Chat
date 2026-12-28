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
    /// Files it names that don't exist. That is normal if it creates them, but if it
    /// fails they may be misspelled.
    pub not_found: Vec<String>,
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
