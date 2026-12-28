// Runs one command of an agent, with PowerShell on Windows and with Bash on Linux. The
// caller has already made sure that it is allowed.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};

#[cfg(not(windows))]
#[path = "terminal/bash.rs"]
mod system;
#[cfg(windows)]
#[path = "terminal/powershell.rs"]
mod system;

#[cfg(not(windows))]
pub use system::program;
pub use system::{shell, Shell};

pub const SYSTEM: &str = if cfg!(windows) { "Windows" } else { "Linux" };
pub const SHELL: &str = if cfg!(windows) { "PowerShell" } else { "Bash" };

const MAX_OUTPUT: usize = 1 << 20;

pub struct Output {
    pub text: String,
    /// None if it ran out of time.
    pub code: Option<i32>,
}

/// Run a command in `dir`. It gets no input. Everything it started is closed when
/// it ends, runs out of time, or this future is dropped.
pub async fn run(command: &str, dir: &Path, limit: Duration) -> Result<Output, String> {
    run_in(shell().await, command, dir, limit, &[]).await
}

/// `run` with a certain shell and additional environment variables.
pub async fn run_in(shell: &Shell, command: &str, dir: &Path, limit: Duration, variables: &[(&str, &str)]) -> Result<Output, String> {
    let mut group = system::Group::new()?;
    let mut child = shell
        .start(command, &group)
        .current_dir(dir)
        .envs(variables.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("could not start {SHELL}: {e}"))?;
    group.add(&child)?;

    let stdout = tokio::spawn(collect(child.stdout.take()));
    let stderr = tokio::spawn(collect(child.stderr.take()));
    let ended = tokio::time::timeout(limit, child.wait()).await;
    drop(group); // also closes the pipes, so the readers below finish

    let mut text = stdout.await.map_err(|e| e.to_string())?;
    let errors = stderr.await.map_err(|e| e.to_string())?;
    if !text.is_empty() && !errors.is_empty() {
        text.push('\n');
    }
    text.push_str(&errors);
    let code = match ended {
        Ok(status) => Some(system::exit_code(status.map_err(|e| e.to_string())?)),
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
