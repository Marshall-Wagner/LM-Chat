// The screen is drawn by WebView2, which runs in processes of its own. If one of them
// crashes the window would stay black, so bring it back. Overlay programs such as
// RivaTuner Statistics Server are a known cause.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, WebviewWindow, WebviewWindowBuilder};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
};
use webview2_com::ProcessFailedEventHandler;

/// Give up after this many crashes in a minute.
const MAX_CRASHES: usize = 4;

static CRASHES: Mutex<Vec<Instant>> = Mutex::new(Vec::new());

/// Restore the window whenever its WebView crashes.
pub fn watch(window: &WebviewWindow) -> tauri::Result<()> {
    let broken = window.clone();
    window.with_webview(move |webview| {
        // SAFETY: COM calls on the thread that owns the WebView, which is where tauri runs this.
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else { return };
            let handler = ProcessFailedEventHandler::create(Box::new(move |core, args| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(args) = args {
                    args.ProcessFailedKind(&mut kind)?;
                }
                match kind {
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED if !too_many_crashes() => {
                        core.map_or(Ok(()), |core| core.Reload())?;
                    }
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED if !too_many_crashes() => reopen(broken.clone()),
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                    | COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => explain(broken.app_handle().clone()),
                    _ => {} // WebView2 restarts its other processes itself
                }
                Ok(())
            }));
            let mut token = 0;
            let _ = core.add_ProcessFailed(&handler, &mut token);
        }
    })
}

fn too_many_crashes() -> bool {
    let mut crashes = CRASHES.lock().unwrap();
    crashes.retain(|at| at.elapsed() < Duration::from_secs(60));
    crashes.push(Instant::now());
    crashes.len() > MAX_CRASHES
}

/// Without its browser process a WebView can't be used again, so replace the window.
/// The app keeps running and the vault stays unlocked.
fn reopen(broken: WebviewWindow) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let app = broken.app_handle().clone();
        if replace(&app, &broken).is_err() {
            explain(app);
        }
    });
}

fn replace(app: &AppHandle, broken: &WebviewWindow) -> tauri::Result<()> {
    let number = broken.label().strip_prefix("main-").and_then(|n| n.parse().ok()).unwrap_or(1) + 1;
    let mut config = app.config().app.windows[0].clone();
    config.label = format!("main-{number}");
    let window = WebviewWindowBuilder::from_config(app, &config)?.build()?;
    if broken.is_maximized().unwrap_or(false) {
        let _ = window.maximize();
    } else if let (Ok(at), Ok(size)) = (broken.outer_position(), broken.inner_size()) {
        let _ = window.set_position(at);
        let _ = window.set_size(size);
    }
    watch(&window)?;
    // Last, because the app ends when no window is left.
    broken.destroy()
}

fn explain(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        rfd::AsyncMessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("LM Chat")
            .set_description(
                "The part of Windows that draws this window (WebView2) keeps crashing, so LM Chat has to close. \
                 Your chats are saved.\n\nIf you use RivaTuner Statistics Server or another overlay, add \
                 msedgewebview2.exe to its exclusions.",
            )
            .show()
            .await;
        app.exit(1);
    });
}
