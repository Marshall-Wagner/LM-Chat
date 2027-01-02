// The color of the title bar. Windows 11 lets programs choose it, Windows 10 doesn't.

use crate::AppState;
use tauri::{AppHandle, Manager, Theme, WebviewWindow};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_TEXT_COLOR, DwmSetWindowAttribute};

/// Setting: a color such as "#1b2a4e", LIKE_WINDOWS, or empty for the color of LM Chat
const COLOR: &str = "title_bar";
const LIKE_WINDOWS: &str = "windows";
/// The same as --bg in App.css
const LIKE_LM_CHAT: [u8; 3] = [0x0f, 0x11, 0x17];

type Rgb = [u8; 3];

/// Gives a window the color that is set.
pub fn paint(window: &WebviewWindow) -> Result<(), String> {
    let chosen = window.state::<AppState>().lock().unwrap().db.get_setting(COLOR)?.unwrap_or_default();
    let (theme, background, text) = if chosen == LIKE_WINDOWS {
        (None, DWMWA_COLOR_DEFAULT, DWMWA_COLOR_DEFAULT)
    } else {
        let color = parse(&chosen).unwrap_or(LIKE_LM_CHAT);
        let (theme, text) = if is_dark(color) { (Theme::Dark, [0xff; 3]) } else { (Theme::Light, [0; 3]) };
        (Some(theme), for_windows(color), for_windows(text))
    };
    // Also for the buttons in the title bar
    window.set_theme(theme).map_err(|e| e.to_string())?;
    let handle = window.hwnd().map_err(|e| e.to_string())?.0;
    for (what, color) in [(DWMWA_CAPTION_COLOR, background), (DWMWA_TEXT_COLOR, text)] {
        // SAFETY: the window exists, and Windows reads the four bytes of `color` before this returns.
        let result = unsafe { DwmSetWindowAttribute(handle, what as u32, (&raw const color).cast(), size_of_val(&color) as u32) };
        if result < 0 {
            return Err("Only Windows 11 can change the color of the title bar.".into());
        }
    }
    Ok(())
}

#[tauri::command]
pub fn title_bar_set(app: AppHandle, color: String) -> Result<(), String> {
    if !color.is_empty() && color != LIKE_WINDOWS && parse(&color).is_none() {
        return Err(format!("\"{color}\" is not a color"));
    }
    app.state::<AppState>().lock().unwrap().db.set_setting(COLOR, &color)?;
    app.webview_windows().values().try_for_each(paint)
}

fn parse(color: &str) -> Option<Rgb> {
    let digits = color.strip_prefix('#').filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let [_, rgb @ ..] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some(rgb)
}

/// Whether white text is easier to read on it than black text
fn is_dark([r, g, b]: Rgb) -> bool {
    299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b) < 128_000
}

/// Windows wants blue first.
fn for_windows([r, g, b]: Rgb) -> u32 {
    u32::from_be_bytes([0, b, g, r])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_read() {
        assert_eq!(parse("#1b2a4e"), Some([0x1b, 0x2a, 0x4e]));
        assert_eq!(parse("#FFffFF"), Some([0xff; 3]));
        for wrong in ["", "#", "1b2a4e", "#1b2a4", "#1b2a4e0", "#+b2a4e", "#1b2a4g", "red", "windows"] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
        assert_eq!(for_windows([0x1b, 0x2a, 0x4e]), 0x004e2a1b);
    }

    #[test]
    fn the_text_can_be_read() {
        for dark in [LIKE_LM_CHAT, [0x1b, 0x2a, 0x4e], [0, 0, 0], [0, 0, 0xff], [0xc0, 0, 0]] {
            assert!(is_dark(dark), "{dark:?}");
        }
        for light in [[0xff; 3], [0xff, 0xff, 0], [0x9b, 0xc8, 0xff]] {
            assert!(!is_dark(light), "{light:?}");
        }
    }
}
