use arboard::Clipboard;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_CONTROL, VK_RETURN, VK_TAB, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId};

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn uni(code: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: code,
                dwFlags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Block until the user has let go of Ctrl/Shift/Alt/Win (so our synthetic Ctrl+V is not
/// interpreted as a Win+Ctrl chord), or the timeout expires.
pub fn wait_modifiers_up(timeout_ms: u64) {
    let keys: [i32; 11] = [0x10, 0x11, 0x12, 0x5B, 0x5C, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5];
    let t0 = Instant::now();
    loop {
        let any = keys.iter().any(|k| unsafe { GetAsyncKeyState(*k) < 0 });
        if !any || t0.elapsed() > Duration::from_millis(timeout_ms) {
            break;
        }
        sleep(Duration::from_millis(8));
    }
}

fn send_ctrl_v() {
    let inputs = [key(VK_CONTROL, false), key(VK_V, false), key(VK_V, true), key(VK_CONTROL, true)];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn set_clipboard(text: &str) -> Result<(), String> {
    for attempt in 0..4 {
        match Clipboard::new().and_then(|mut cb| cb.set_text(text.to_string())) {
            Ok(()) => return Ok(()),
            Err(e) => {
                if attempt == 3 {
                    return Err(format!("clipboard: {e}"));
                }
                sleep(Duration::from_millis(60));
            }
        }
    }
    Ok(())
}

/// Paste `text` into the focused window through the clipboard (Ctrl+V), restoring the previous
/// clipboard text afterwards when possible.
pub fn paste_text(text: &str, restore_clipboard: bool) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }
    wait_modifiers_up(800);
    let prev: Option<String> = if restore_clipboard {
        Clipboard::new().ok().and_then(|mut cb| cb.get_text().ok())
    } else {
        None
    };
    set_clipboard(text)?;
    sleep(Duration::from_millis(30));
    send_ctrl_v();
    if let Some(prev) = prev {
        sleep(Duration::from_millis(400));
        let _ = set_clipboard(&prev);
    }
    Ok(())
}

/// Type `text` directly with unicode SendInput events (no clipboard).
pub fn type_text(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }
    wait_modifiers_up(800);
    let mut buf: Vec<INPUT> = Vec::with_capacity(256);
    let flush = |buf: &mut Vec<INPUT>| {
        if !buf.is_empty() {
            unsafe {
                SendInput(buf, std::mem::size_of::<INPUT>() as i32);
            }
            buf.clear();
        }
    };
    for ch in text.chars() {
        match ch {
            '\r' => continue,
            '\n' => {
                buf.push(key(VK_RETURN, false));
                buf.push(key(VK_RETURN, true));
            }
            '\t' => {
                buf.push(key(VK_TAB, false));
                buf.push(key(VK_TAB, true));
            }
            c => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units).iter() {
                    buf.push(uni(*u, false));
                    buf.push(uni(*u, true));
                }
            }
        }
        if buf.len() >= 240 {
            flush(&mut buf);
            sleep(Duration::from_millis(2));
        }
    }
    flush(&mut buf);
    Ok(())
}

/// (process name without .exe, window title) of the foreground window.
pub fn foreground_info() -> (String, String) {
    unsafe {
        let hwnd: HWND = GetForegroundWindow();
        if hwnd.0.is_null() {
            return (String::new(), String::new());
        }
        let mut title_buf = [0u16; 512];
        let n = GetWindowTextW(hwnd, &mut title_buf);
        let title = String::from_utf16_lossy(&title_buf[..(n.max(0) as usize).min(512)]);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut app = String::new();
        if pid != 0 {
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let mut name = [0u16; 1024];
                let mut len = name.len() as u32;
                let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(name.as_mut_ptr()), &mut len).is_ok();
                let _ = CloseHandle(h);
                if ok {
                    let p = String::from_utf16_lossy(&name[..len as usize]);
                    app = p.rsplit('\\').next().unwrap_or("").trim_end_matches(".exe").to_string();
                }
            }
        }
        (app, title)
    }
}
