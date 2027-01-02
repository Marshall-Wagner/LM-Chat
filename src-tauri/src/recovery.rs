// The screen is drawn by WebView2 on Windows and by WebKitGTK on Linux, which run in processes
// of their own. If one of them crashes the window would stay black, so bring it back. On
// Windows, overlay programs such as RivaTuner Statistics Server are a known cause.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, WebviewWindow};
#[cfg(windows)]
use tauri::WebviewWindowBuilder;
#[cfg(windows)]
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
};
#[cfg(windows)]
use webview2_com::ProcessFailedEventHandler;

/// Give up after this many crashes in a minute.
const MAX_CRASHES: usize = 4;

static CRASHES: Mutex<Vec<Instant>> = Mutex::new(Vec::new());

/// Restore the window whenever its WebView crashes.
#[cfg(not(windows))]
pub fn watch(window: &WebviewWindow) -> tauri::Result<()> {
    use webkit2gtk::WebViewExt;

    let app = window.app_handle().clone();
    window.with_webview(move |webview| {
        webview.inner().connect_web_process_terminated(move |view, _reason| {
            if too_many_crashes() {
                explain(app.clone());
            } else {
                view.reload(); // also starts a new process
            }
        });
    })
}

/// Restore the window whenever its WebView crashes.
#[cfg(windows)]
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
#[cfg(windows)]
fn reopen(broken: WebviewWindow) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let app = broken.app_handle().clone();
        if replace(&app, &broken).is_err() {
            explain(app);
        }
    });
}

#[cfg(windows)]
fn replace(app: &AppHandle, broken: &WebviewWindow) -> tauri::Result<()> {
    let number = broken.label().strip_prefix("main-").and_then(|n| n.parse().ok()).unwrap_or(1) + 1;
    let mut config = app.config().app.windows[0].clone();
    config.label = format!("main-{number}");
    let window = WebviewWindowBuilder::from_config(app, &config)?.visible(broken.is_visible().unwrap_or(true)).build()?;
    if broken.is_maximized().unwrap_or(false) {
        let _ = window.maximize();
    } else if let (Ok(at), Ok(size)) = (broken.outer_position(), broken.inner_size()) {
        let _ = window.set_position(at);
        let _ = window.set_size(size);
    }
    let _ = crate::title_bar::paint(&window);
    watch(&window)?;
    // Last, because the app ends when no window is left.
    broken.destroy()
}

const EXPLANATION: &str = if cfg!(windows) {
    "The part of Windows that draws this window (WebView2) keeps crashing, so LM Chat has to close. \
     Your chats are saved.\n\nIf you use RivaTuner Statistics Server or another overlay, add \
     msedgewebview2.exe to its exclusions."
} else {
    "The part that draws this window (WebKitGTK) keeps crashing, so LM Chat has to close. Your chats \
     are saved.\n\nThe graphics driver can be the reason. Starting LM Chat with \
     WEBKIT_DISABLE_DMABUF_RENDERER=1 may help."
};

fn explain(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        rfd::AsyncMessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("LM Chat")
            .set_description(EXPLANATION)
            .show()
            .await;
        app.exit(1);
    });
}
