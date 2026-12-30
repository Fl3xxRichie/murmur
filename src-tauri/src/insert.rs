use arboard::Clipboard;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_CONTROL, VK_RETURN, VK_SHIFT, VK_TAB, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, FindWindowW, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
    SetForegroundWindow, ShowWindow, SW_HIDE, SW_SHOWNOACTIVATE,
};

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

fn send_ctrl_v() -> u32 {
    let inputs = [key(VK_CONTROL, false), key(VK_V, false), key(VK_V, true), key(VK_CONTROL, true)];
    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) }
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
    let fg = foreground_info();
    crate::log_line(&format!("insert: paste text_len={} prev={} fg={:?}", text.len(), prev.is_some(), fg));
    set_clipboard(text)?;
    sleep(Duration::from_millis(30));
    let sent = send_ctrl_v();
    crate::log_line(&format!("insert: sendinput returned {sent}"));
    if let Some(prev) = prev {
        // Restore the old clipboard text after the target app has read ours (off the hot path).
        std::thread::spawn(move || {
            sleep(Duration::from_millis(450));
            let _ = set_clipboard(&prev);
        });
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
                // Shift+Enter: inserts a newline in editors and chat boxes without submitting
                // (a bare Enter would send the message in any send-on-Enter composer).
                buf.push(key(VK_SHIFT, false));
                buf.push(key(VK_RETURN, false));
                buf.push(key(VK_RETURN, true));
                buf.push(key(VK_SHIFT, true));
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

/// HWND of the current foreground window as an isize (0 if none).
pub fn foreground_hwnd() -> isize {
    unsafe {
        let h = GetForegroundWindow();
        if h.0.is_null() { 0 } else { h.0 as isize }
    }
}

/// Give focus back to a window we saved earlier (the overlay must never hold the foreground).
pub fn restore_foreground(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let target = HWND(hwnd as *mut std::ffi::c_void);
        let fg = GetForegroundWindow();
        if fg == target {
            return;
        }
        let fg_tid = GetWindowThreadProcessId(fg, None);
        let cur_tid = GetCurrentThreadId();
        let attached = AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        let _ = SetForegroundWindow(target);
        let _ = BringWindowToTop(target);
        if attached {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
    }
}

/// Show the overlay window without activating it (ShowWindow(SW_SHOWNOACTIVATE) on the Win32 level,
/// because Tauri's show() activates even with WS_EX_NOACTIVATE set).
pub fn show_window_no_activate(title: &str) -> bool {
    let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if let Ok(h) = FindWindowW(PCWSTR::null(), PCWSTR(wide.as_ptr())) {
            if !h.0.is_null() {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                return true;
            }
        }
    }
    false
}

/// Hide a window by title with the raw Win32 call (tao's cached visibility can skip the hide after
/// a raw ShowWindow(SW_SHOWNOACTIVATE) show).
pub fn hide_window(title: &str) {
    let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if let Ok(h) = FindWindowW(PCWSTR::null(), PCWSTR(wide.as_ptr())) {
            if !h.0.is_null() {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }
}
