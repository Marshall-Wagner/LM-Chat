// Runs one PowerShell command. The caller has already made sure that it is allowed.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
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

/// Run a command in `dir`. It gets no input. Everything it started is closed when
/// it ends, runs out of time, or this future is dropped.
pub async fn run(command: &str, dir: &Path, limit: Duration) -> Result<Output, String> {
    run_with(command, dir, limit, &[]).await
}

/// `run` with additional environment variables.
pub async fn run_with(command: &str, dir: &Path, limit: Duration, variables: &[(&str, &str)]) -> Result<Output, String> {
    let script = format!(
        "$ProgressPreference = 'SilentlyContinue'\n\
         [Console]::OutputEncoding = $OutputEncoding = New-Object Text.UTF8Encoding $false\n\
         {command}\n\
         $ok = $?; if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; if (-not $ok) {{ exit 1 }}"
    );
    // Prefer PowerShell 7 (pwsh) when it is installed; it is faster and
    // understands modern syntax. Fall back to the built-in Windows PowerShell.
    let shell = std::env::var("ProgramFiles")
        .ok()
        .map(|pf| std::path::Path::new(&pf).join("PowerShell").join("pwsh.exe"))
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
            format!("{windows}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe")
        });
    let mut child = tokio::process::Command::new(&shell)
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "RemoteSigned", "-Command", &script])
        .current_dir(dir)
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

    fn sh(command: &str) -> Output {
        block(run(command, &std::env::temp_dir(), Duration::from_secs(30))).unwrap()
    }

    #[test]
    fn output_and_exit_codes() {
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
    fn second_process_survives(name: &str, wait: &str, stop: impl FnOnce(String)) -> bool {
        let file = std::env::temp_dir().join(format!("lm-chat-{name}-{}", std::process::id()));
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
        assert!(second_process_survives("control", "Start-Sleep 6", |command| {
            block(run(&command, &std::env::temp_dir(), Duration::from_secs(30))).unwrap();
        }));
    }

    #[test]
    fn time_limit_ends_everything() {
        assert!(!second_process_survives("limit", "Start-Sleep 60", |command| {
            let start = Instant::now();
            let out = block(run(&command, &std::env::temp_dir(), Duration::from_millis(1500))).unwrap();
            assert_eq!(out.code, None);
            assert!(start.elapsed() < Duration::from_secs(10));
        }));
    }

    #[test]
    fn stopping_ends_everything() {
        assert!(!second_process_survives("stop", "Start-Sleep 60", |command| {
            block(async {
                let dir = std::env::temp_dir();
                let work = run(&command, &dir, Duration::from_secs(60));
                assert!(tokio::time::timeout(Duration::from_millis(1500), work).await.is_err());
            });
        }));
    }

    #[test]
    fn finishing_ends_everything() {
        assert!(!second_process_survives("done", "Write-Output ready", |command| {
            let out = block(run(&command, &std::env::temp_dir(), Duration::from_secs(30))).unwrap();
            assert_eq!((out.text.as_str(), out.code), ("ready", Some(0)));
        }));
    }
}
