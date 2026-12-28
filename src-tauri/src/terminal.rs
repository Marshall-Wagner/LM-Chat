// Runs one PowerShell command. The caller has already made sure that it is allowed.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::OnceCell;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

const MAX_OUTPUT: usize = 1 << 20;

pub struct Output {
    pub text: String,
    /// None if it ran out of time.
    pub code: Option<i32>,
}

/// A PowerShell to run commands with.
#[derive(Debug)]
pub struct Shell {
    program: PathBuf,
    /// Such as 7.6.1
    version: String,
}

impl Shell {
    /// Part of Windows, so it is always there.
    pub fn windows() -> Self {
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        Self { program: Path::new(&windows).join("System32\\WindowsPowerShell\\v1.0\\powershell.exe"), version: "5.1".into() }
    }

    /// Its name, and what a model has to know to write commands for it.
    pub fn description(&self) -> String {
        match self.order() {
            Some(_) => format!("PowerShell {}", self.version),
            None => "Windows PowerShell 5.1 (use ; instead of &&)".into(),
        }
    }

    /// The highest is the best one: finished versions before previews, then by number. None
    /// if it is older than 7.
    fn order(&self) -> Option<(bool, Vec<u32>)> {
        let (number, preview) = self.version.split_once('-').map_or((self.version.as_str(), false), |(number, _)| (number, true));
        let number: Vec<u32> = number.split('.').map(str::parse).collect::<Result<_, _>>().ok()?;
        (number.first()? >= &7).then_some((!preview, number))
    }
}

/// The newest PowerShell on this computer. Commands have to be checked and run with the
/// same one, because versions understand some commands differently.
pub async fn shell() -> &'static Shell {
    static SHELL: OnceCell<Shell> = OnceCell::const_new();
    SHELL.get_or_init(|| async { newest(installed()).await.unwrap_or_else(Shell::windows) }).await
}

/// Where PowerShell 7 and later are installed. Not looked up in PATH, where any program
/// could go by that name.
fn installed() -> Vec<PathBuf> {
    let folder = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let versions = folder("ProgramFiles").and_then(|dir| std::fs::read_dir(dir.join("PowerShell")).ok());
    let mut found: Vec<PathBuf> = versions.into_iter().flatten().flatten().map(|version| version.path().join("pwsh.exe")).collect();
    // From the Microsoft Store
    found.extend(folder("LOCALAPPDATA").map(|dir| dir.join("Microsoft\\WindowsApps\\pwsh.exe")));
    // That one is a kind of link that `exists` can't follow.
    found.retain(|program| program.symlink_metadata().is_ok());
    found
}

/// The newest of these that really works, tried out in the same way as commands are run.
async fn newest(programs: Vec<PathBuf>) -> Option<Shell> {
    let tried = programs.into_iter().map(|program| async {
        let mut shell = Shell { program, version: String::new() };
        let output = run_in(&shell, "\"$($PSVersionTable.PSVersion)\"", &std::env::temp_dir(), Duration::from_secs(20), &[]).await.ok()?;
        shell.version = output.text;
        shell.order().map(|order| (order, shell))
    });
    let working = futures_util::future::join_all(tried).await.into_iter().flatten();
    working.max_by(|(a, _), (b, _)| a.cmp(b)).map(|(_, shell)| shell)
}

/// Run a command in `dir`. It gets no input. Everything it started is closed when
/// it ends, runs out of time, or this future is dropped.
pub async fn run(command: &str, dir: &Path, limit: Duration) -> Result<Output, String> {
    run_in(shell().await, command, dir, limit, &[]).await
}

/// `run` with a certain PowerShell and additional environment variables.
pub async fn run_in(shell: &Shell, command: &str, dir: &Path, limit: Duration, variables: &[(&str, &str)]) -> Result<Output, String> {
    // Without PlainText, PowerShell 7 puts codes for colors into its output.
    let script = format!(
        "$ProgressPreference = 'SilentlyContinue'; if ($PSStyle) {{ $PSStyle.OutputRendering = 'PlainText' }}\n\
         [Console]::OutputEncoding = $OutputEncoding = New-Object Text.UTF8Encoding $false\n\
         {command}\n\
         $ok = $?; if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; if (-not $ok) {{ exit 1 }}"
    );
    let mut child = tokio::process::Command::new(&shell.program)
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "RemoteSigned", "-Command", &script])
        .current_dir(dir)
        .env("POWERSHELL_TELEMETRY_OPTOUT", "1") // or PowerShell 7 reports every start to Microsoft
        .envs(variables.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("could not start PowerShell: {e}"))?;
    let job = Job::new()?;
    job.add(child.raw_handle().ok_or("the command ended too early")?)?;

    let stdout = tokio::spawn(collect(child.stdout.take()));
    let stderr = tokio::spawn(collect(child.stderr.take()));
    let ended = tokio::time::timeout(limit, child.wait()).await;
    drop(job); // also closes the pipes, so the readers below finish

    let mut text = stdout.await.map_err(|e| e.to_string())?;
    let errors = stderr.await.map_err(|e| e.to_string())?;
    if !text.is_empty() && !errors.is_empty() {
        text.push('\n');
    }
    text.push_str(&errors);
    let code = match ended {
        Ok(status) => Some(status.map_err(|e| e.to_string())?.code().unwrap_or(-1)),
        Err(_) => None,
    };
    Ok(Output { text, code })
}

/// Read everything, keeping only the end of very long output.
async fn collect(pipe: Option<impl AsyncRead + Unpin>) -> String {
    let Some(mut pipe) = pipe else { return String::new() };
    let (mut data, mut buf) = (Vec::new(), vec![0; 16 * 1024]);
    while let Ok(n @ 1..) = pipe.read(&mut buf).await {
        data.extend_from_slice(&buf[..n]);
        if data.len() > 2 * MAX_OUTPUT {
            data.drain(..data.len() - MAX_OUTPUT);
        }
    }
    String::from_utf8_lossy(&data).trim_start_matches('\u{feff}').replace("\r\n", "\n").trim_end().to_string()
}

/// A Windows job object: closing it ends every process in it, including the ones
/// the command started itself.
struct Job(OwnedHandle);

impl Job {
    fn new() -> Result<Self, String> {
        let error = || format!("could not prepare the command: {}", std::io::Error::last_os_error());
        // SAFETY: plain Win32 calls. The handle is checked before it is owned, and
        // `info` is the struct this information class expects.
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return Err(error());
            }
            let job = Self(OwnedHandle::from_raw_handle(handle));
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = std::mem::size_of_val(&info) as u32;
            if SetInformationJobObject(handle, JobObjectExtendedLimitInformation, (&raw const info).cast(), size) == 0 {
                return Err(error());
            }
            Ok(job)
        }
    }

    fn add(&self, process: RawHandle) -> Result<(), String> {
        // SAFETY: both handles are open for the duration of the call.
        match unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), process) } {
            0 => Err(format!("could not prepare the command: {}", std::io::Error::last_os_error())),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn block<T>(work: impl Future<Output = T>) -> T {
        tauri::async_runtime::block_on(work)
    }

    /// The newest PowerShell, and the one that is always there.
    fn both(test: impl Fn(&Shell) + Sync) {
        let (newest, windows) = (block(shell()), Shell::windows());
        std::thread::scope(|threads| {
            threads.spawn(|| test(newest));
            test(&windows);
        });
    }

    fn run_with(shell: &Shell, command: &str, limit: Duration) -> Output {
        block(run_in(shell, command, &std::env::temp_dir(), limit, &[])).unwrap()
    }

    #[test]
    fn output_and_exit_codes() {
        both(|shell| {
            let sh = |command: &str| run_with(shell, command, Duration::from_secs(30));
            check_output(sh);
            // No codes for colors
            let out = sh("Write-Output 'some text' | Select-String text; Get-Item C:\\does-not-exist-123; Write-Warning w; Get-Date").text;
            assert!(out.contains("some text") && out.contains("does-not-exist-123") && !out.contains('\u{1b}'), "{out:?}");
        });
    }

    fn check_output(sh: impl Fn(&str) -> Output) {
        let out = sh("Write-Output \"it's \"\"quoted\"\" 你好\"\nWrite-Output two # comment");
        assert_eq!((out.text.as_str(), out.code), ("it's \"quoted\" 你好\ntwo", Some(0)));
        let out = sh("cmd /c \"echo out& echo err 1>&2& exit 7\"");
        assert_eq!(out.code, Some(7));
        assert!(out.text.contains("out") && out.text.contains("err"), "{}", out.text);
        assert_eq!(sh("Get-Item C:\\does-not-exist-123").code, Some(1));
        assert_eq!(sh("Write-Output 'unfinished").code, Some(1));
        assert_eq!(sh("Read-Host 'name'").code, Some(1)); // must not wait for input
    }

    /// Starts a second process that creates a file three seconds later, and returns
    /// whether it got that far.
    fn second_process_survives(shell: &Shell, name: &str, wait: &str, stop: impl FnOnce(String)) -> bool {
        let file = std::env::temp_dir().join(format!("lm-chat-{name}-{}-{}", shell.version, std::process::id()));
        let _ = std::fs::remove_file(&file);
        stop(format!(
            "Start-Process -WindowStyle Hidden cmd -ArgumentList '/c ping -n 4 127.0.0.1 >nul & echo x > \"{}\"'\n{wait}",
            file.display()
        ));
        std::thread::sleep(Duration::from_secs(4));
        std::fs::remove_file(&file).is_ok()
    }

    #[test]
    fn second_process_works_while_the_command_runs() {
        both(|shell| {
            assert!(second_process_survives(shell, "control", "Start-Sleep 6", |command| {
                run_with(shell, &command, Duration::from_secs(30));
            }));
        });
    }

    #[test]
    fn time_limit_ends_everything() {
        both(|shell| {
            assert!(!second_process_survives(shell, "limit", "Start-Sleep 60", |command| {
                let start = Instant::now();
                assert_eq!(run_with(shell, &command, Duration::from_millis(1500)).code, None);
                assert!(start.elapsed() < Duration::from_secs(10));
            }));
        });
    }

    #[test]
    fn stopping_ends_everything() {
        both(|shell| {
            assert!(!second_process_survives(shell, "stop", "Start-Sleep 60", |command| {
                block(async {
                    let dir = std::env::temp_dir();
                    let work = run_in(shell, &command, &dir, Duration::from_secs(60), &[]);
                    assert!(tokio::time::timeout(Duration::from_millis(1500), work).await.is_err());
                });
            }));
        });
    }

    #[test]
    fn finishing_ends_everything() {
        both(|shell| {
            assert!(!second_process_survives(shell, "done", "Write-Output ready", |command| {
                let out = run_with(shell, &command, Duration::from_secs(30));
                assert_eq!((out.text.as_str(), out.code), ("ready", Some(0)));
            }));
        });
    }

    #[test]
    fn the_newest_version_is_used() {
        let order = |version: &str| Shell { program: PathBuf::new(), version: version.into() }.order();
        let sorted = ["8.0.0-preview.1", "7.0.0", "7.6.9", "7.6.11", "7.10.0", "8.0.0"].map(order);
        assert!(sorted.iter().all(Option::is_some) && sorted.is_sorted(), "{sorted:?}");
        for not_wanted in ["", "5.1.26100.1", "6.2.4", "x", "7.x"] {
            assert_eq!(order(not_wanted), None, "{not_wanted}");
        }

        // One that is missing, one that is something else, and one that is too old
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let useless = vec![system.join("not-here.exe"), system.join("whoami.exe"), Shell::windows().program];
        assert!(block(newest(useless.clone())).is_none());
        let found = installed();
        let shell = block(shell());
        assert_eq!(shell.order().is_some(), !found.is_empty(), "{shell:?}, {found:?}");
        if !found.is_empty() {
            let best = block(newest([useless, found].concat())).unwrap();
            assert_eq!((&best.program, &best.version), (&shell.program, &shell.version));
            assert!(shell.description().starts_with("PowerShell 7") || shell.order() >= order("8.0.0-preview.1"), "{shell:?}");
            assert_eq!(run_with(shell, "\"$($PSVersionTable.PSVersion)\"", Duration::from_secs(30)).text, shell.version);
        }
        assert!(Shell::windows().description().contains("5.1"));
        assert!(run_with(&Shell::windows(), "$PSVersionTable.PSVersion.Major", Duration::from_secs(30)).text == "5");
    }
}
