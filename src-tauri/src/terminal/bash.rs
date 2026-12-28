// Bash, which runs the commands on Linux.

use super::run_in;
use std::ffi::{OsStr, OsString};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::OnceCell;

/// Everything a command starts inherits this variable, which is how it is found again.
const MARK: &str = "LM_CHAT_COMMAND_NUMBER";

#[derive(Debug)]
pub struct Shell {
    program: PathBuf,
    /// Such as 5.2
    version: String,
}

impl Shell {
    /// Its name, and what a model has to know to write commands for it.
    pub fn description(&self) -> String {
        format!("Bash {}", self.version).trim_end().into()
    }

    /// What has to be started to run a command.
    pub fn start(&self, command: &str, group: &Group) -> Command {
        let mut process = Command::from(program(&self.program));
        // -p: functions and start-up files from the environment can't change what a command means.
        process.args(["--noprofile", "--norc", "-p", "-c", command]);
        process.env(MARK, &group.mark);
        // SAFETY: setsid is one of the few functions that are allowed here. It makes the command
        // the leader of a group of its own. Without a terminal, sudo and others can't wait for a
        // password that nobody can type in.
        unsafe {
            process.pre_exec(|| if libc::setsid() == -1 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
        }
        process
    }
}

/// The Bash of this computer. Not looked up in PATH, where any program could go by that name.
pub async fn shell() -> &'static Shell {
    static SHELL: OnceCell<Shell> = OnceCell::const_new();
    SHELL
        .get_or_init(|| async {
            let places = ["/usr/bin/bash", "/bin/bash", "/usr/local/bin/bash", "/run/current-system/sw/bin/bash"];
            let program = places.iter().map(Path::new).find(|p| p.is_file()).unwrap_or(Path::new("/bin/bash")).into();
            let mut shell = Shell { program, version: String::new() };
            let version = "echo \"${BASH_VERSINFO[0]}.${BASH_VERSINFO[1]}\"";
            if let Ok(output) = run_in(&shell, version, Path::new("/"), Duration::from_secs(20), &[]).await {
                shell.version = output.text;
            }
            shell
        })
        .await
}

/// A command and everything it started. All of it is closed when this is dropped.
pub struct Group {
    leader: Option<i32>,
    /// The value of `MARK`
    mark: String,
}

impl Group {
    pub fn new() -> Result<Self, String> {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let mark = format!("{}-{}", std::process::id(), NUMBER.fetch_add(1, Ordering::Relaxed));
        Ok(Self { leader: None, mark })
    }

    pub fn add(&mut self, child: &Child) -> Result<(), String> {
        self.leader = Some(child.id().ok_or("the command ended too early")? as i32);
        Ok(())
    }

    /// Programs that carry its mark.
    fn processes(&self) -> Vec<i32> {
        let mark = format!("{MARK}={}", self.mark);
        let marked = |process: i32| {
            let environment = std::fs::read(format!("/proc/{process}/environ")).unwrap_or_default();
            environment.split(|byte| *byte == 0).any(|entry| entry == mark.as_bytes())
        };
        let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
        all.filter_map(|entry| entry.file_name().to_str()?.parse().ok()).filter(|process| marked(*process)).collect()
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let Some(leader) = self.leader else { return };
        // SAFETY: a plain system call. The number belongs to the group that `start` made.
        unsafe { libc::killpg(leader, libc::SIGKILL) };
        // Programs can leave the group, for example with setsid. Look again until there are none
        // left, as they could be starting others right now.
        for _ in 0..20 {
            let left = self.processes();
            if left.is_empty() {
                break;
            }
            for process in left {
                // SAFETY: a plain system call.
                unsafe { libc::kill(process, libc::SIGKILL) };
            }
        }
    }
}

/// The end of a command that was stopped by a signal has the number Bash would give it.
pub fn exit_code(status: ExitStatus) -> i32 {
    status.code().or_else(|| status.signal().map(|signal| 128 + signal)).unwrap_or(-1)
}

/// To start a program that doesn't belong to LM Chat. An AppImage sets variables so that it
/// finds its own libraries, and other programs must not get those.
pub fn program(name: impl AsRef<OsStr>) -> std::process::Command {
    let mut process = std::process::Command::new(name);
    let place = std::env::var("APPDIR").unwrap_or_default();
    if place.len() > 1 {
        for (name, value) in changes(std::env::vars_os(), &place) {
            match value {
                Some(value) => process.env(name, value),
                None => process.env_remove(name),
            };
        }
    }
    process
}

/// Variables that lead into the AppImage, with a new value, or None to remove them.
fn changes(variables: impl Iterator<Item = (OsString, OsString)>, place: &str) -> Vec<(OsString, Option<OsString>)> {
    // These only tell programs which image they are in, or how its own window should be drawn.
    const OWN: [&str; 7] = ["APPDIR", "APPIMAGE", "APPIMAGE_ORIGINAL_EXEC", "ARGV0", "OWD", "GDK_BACKEND", "GTK_THEME"];
    let mut changed = Vec::new();
    for (name, value) in variables {
        let Some(text) = value.to_str() else { continue };
        if OWN.iter().any(|own| name == *own) {
            changed.push((name, None));
        } else if text.contains(place) {
            let rest: Vec<&str> = text.split(':').filter(|part| !part.is_empty() && !part.contains(place)).collect();
            changed.push((name, Some(rest.join(":")).filter(|rest| !rest.is_empty()).map(OsString::from)));
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::super::Output;
    use super::*;
    use std::time::Instant;

    fn block<T>(work: impl Future<Output = T>) -> T {
        tauri::async_runtime::block_on(work)
    }

    fn sh(command: &str, limit: Duration) -> Output {
        block(async { run_in(shell().await, command, &std::env::temp_dir(), limit, &[]).await }).unwrap()
    }

    #[test]
    fn output_and_exit_codes() {
        let sh = |command: &str| sh(command, Duration::from_secs(30));
        let out = sh("echo \"it's \\\"quoted\\\" 你好\"\necho two # comment");
        assert_eq!((out.text.as_str(), out.code), ("it's \"quoted\" 你好\ntwo", Some(0)));
        let out = sh("echo out; echo err 1>&2; exit 7");
        assert_eq!((out.text.as_str(), out.code), ("out\nerr", Some(7)));
        assert_eq!(sh("cat /does-not-exist-123").code, Some(1));
        assert_eq!(sh("echo 'unfinished").code, Some(2));
        assert_eq!(sh("kill -9 $$").code, Some(137));
        assert_eq!(sh("read -r name").code, Some(1)); // must not wait for input
        assert_ne!(sh("echo x > /dev/tty").code, Some(0)); // nor for a password
        assert!(block(shell()).description().starts_with("Bash 5"), "{:?}", block(shell()));
    }

    /// Starts a second process that creates a file two seconds later, and returns whether it
    /// got that far.
    fn second_process_survives(name: &str, how: &str, wait: &str, stop: impl FnOnce(String)) -> bool {
        let file = std::env::temp_dir().join(format!("lm-chat-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        stop(format!("{how} sh -c 'sleep 2; echo x > \"{}\"' > /dev/null 2>&1 &\n{wait}", file.display()));
        std::thread::sleep(Duration::from_secs(3));
        std::fs::remove_file(&file).is_ok()
    }

    /// Three ways to start something in the background. The last two leave the group.
    fn all_ways(test: impl Fn(&str, String) + Sync) {
        std::thread::scope(|threads| {
            for (number, how) in ["", "setsid", "nohup setsid -f"].iter().enumerate() {
                let test = &test;
                threads.spawn(move || test(how, number.to_string()));
            }
        });
    }

    #[test]
    fn second_process_works_while_the_command_runs() {
        all_ways(|how, name| {
            assert!(second_process_survives(&format!("control{name}"), how, "sleep 4", |command| {
                sh(&command, Duration::from_secs(30));
            }));
        });
    }

    #[test]
    fn time_limit_ends_everything() {
        all_ways(|how, name| {
            assert!(!second_process_survives(&format!("limit{name}"), how, "sleep 60", |command| {
                let start = Instant::now();
                assert_eq!(sh(&command, Duration::from_millis(700)).code, None);
                assert!(start.elapsed() < Duration::from_secs(10));
            }));
        });
    }

    #[test]
    fn stopping_ends_everything() {
        all_ways(|how, name| {
            assert!(!second_process_survives(&format!("stop{name}"), how, "sleep 60", |command| {
                block(async {
                    let dir = std::env::temp_dir();
                    let work = run_in(shell().await, &command, &dir, Duration::from_secs(60), &[]);
                    assert!(tokio::time::timeout(Duration::from_millis(700), work).await.is_err());
                });
            }));
        });
    }

    #[test]
    fn finishing_ends_everything() {
        all_ways(|how, name| {
            assert!(!second_process_survives(&format!("done{name}"), how, "echo ready", |command| {
                let out = sh(&command, Duration::from_secs(30));
                assert_eq!((out.text.as_str(), out.code), ("ready", Some(0)));
            }));
        });
    }

    #[test]
    fn programs_get_nothing_from_the_appimage() {
        let variables = [
            ("APPDIR", "/tmp/.mount_LM"), ("GDK_BACKEND", "x11"), ("HOME", "/home/a"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_LM/usr/lib:/tmp/.mount_LM/lib"), ("PATH", "/tmp/.mount_LM/usr/bin:/usr/bin::/bin"),
        ];
        let changed = changes(variables.iter().map(|(name, value)| (name.into(), value.into())), "/tmp/.mount_LM");
        let expected = [("APPDIR", None), ("GDK_BACKEND", None), ("LD_LIBRARY_PATH", None), ("PATH", Some("/usr/bin:/bin"))];
        assert_eq!(changed, expected.map(|(name, value)| (name.into(), value.map(OsString::from))));
    }
}
