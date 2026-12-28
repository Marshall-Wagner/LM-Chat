// Opens links from replies in the user's browser. Models write these addresses, so only
// ones that lead to a website are accepted. Windows would open programs and files too.

use std::ptr::{null, null_mut};

use reqwest::Url;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn web_address(address: &str) -> Result<Url, String> {
    let url = Url::parse(address).map_err(|_| "This is not a web address.".to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Only web addresses can be opened.".into());
    }
    // https://bank.example@other.example leads to other.example.
    if !url.username().is_empty() || url.password().is_some() {
        return Err("This address hides where it leads, so it was not opened.".into());
    }
    Ok(url)
}

/// Blocks until Windows has passed the address on.
pub fn open(address: &str) -> Result<(), String> {
    // As the parser writes it, which leaves no spaces or quotes.
    let url: Vec<u16> = web_address(address)?.as_str().encode_utf16().chain([0]).collect();
    // SAFETY: both strings end with a zero and outlive the call. COM is only closed if it was opened here.
    let result = unsafe {
        let com = CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        let result = ShellExecuteW(null_mut(), windows_sys::w!("open"), url.as_ptr(), null(), null(), SW_SHOWNORMAL);
        if com >= 0 {
            CoUninitialize();
        }
        result as isize
    };
    // Up to 32 means that it failed.
    if result > 32 { Ok(()) } else { Err(format!("Windows could not open the link (error {result}).")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn websites_are_accepted() {
        for (address, opened) in [
            ("https://example.com", "https://example.com/"),
            ("HTTP://127.0.0.1:1234/a?b=c#d", "http://127.0.0.1:1234/a?b=c#d"),
            ("https://example.com/a \"b\" --c", "https://example.com/a%20%22b%22%20--c"),
            ("https://example.com/a@b", "https://example.com/a@b"),
            ("https:\\\\example.com\\share", "https://example.com/share"),
        ] {
            assert_eq!(web_address(address).unwrap().as_str(), opened);
        }
    }

    #[test]
    fn everything_else_is_refused() {
        for address in [
            "", "https://", "calc.exe", "C:\\Windows\\System32\\calc.exe", "\\\\server\\share\\a.exe", "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)", "data:text/html,x", "ms-settings:", "search-ms:query=x", "mailto:a@example.com", "ftp://example.com",
            "https://bank.example@other.example", "https://a:b@other.example",
        ] {
            assert!(web_address(address).is_err(), "{address}");
            assert!(open(address).is_err(), "{address}");
        }
    }
}
