use crate::engine::{send_cmd, EngineCmd};
use parking_lot::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, SetWindowsHookExW, TranslateMessage, KBDLLHOOKSTRUCT, MSG,
    WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

const LCTRL: u32 = 1 << 0;
const RCTRL: u32 = 1 << 1;
const LWIN: u32 = 1 << 2;
const RWIN: u32 = 1 << 3;
const LSHIFT: u32 = 1 << 4;
const RSHIFT: u32 = 1 << 5;
const LALT: u32 = 1 << 6;
const RALT: u32 = 1 << 7;

static MODS: AtomicU32 = AtomicU32::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mod {
    Ctrl,
    Win,
    Shift,
    Alt,
}

fn combo_cell() -> &'static RwLock<Vec<Mod>> {
    static C: OnceLock<RwLock<Vec<Mod>>> = OnceLock::new();
    C.get_or_init(|| RwLock::new(vec![Mod::Ctrl, Mod::Win]))
}

pub fn set_combo(hotkey: &str) {
    let mut v = Vec::new();
    for tok in hotkey.split('+') {
        match tok.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => v.push(Mod::Ctrl),
            "win" | "super" | "meta" => v.push(Mod::Win),
            "shift" => v.push(Mod::Shift),
            "alt" => v.push(Mod::Alt),
            _ => {}
        }
    }
    if v.is_empty() {
        v = vec![Mod::Ctrl, Mod::Win];
    }
    *combo_cell().write() = v;
}

pub fn set_paused(p: bool) {
    PAUSED.store(p, Ordering::SeqCst);
    if p && ACTIVE.swap(false, Ordering::SeqCst) {
        send_cmd(EngineCmd::Cancel);
    }
}

fn mod_bit(vk: u32) -> Option<u32> {
    Some(match vk {
        0xA2 | 0x11 => LCTRL,
        0xA3 => RCTRL,
        0x5B => LWIN,
        0x5C => RWIN,
        0xA0 | 0x10 => LSHIFT,
        0xA1 => RSHIFT,
        0xA4 | 0x12 => LALT,
        0xA5 => RALT,
        _ => return None,
    })
}

fn combo_down() -> bool {
    let m = MODS.load(Ordering::SeqCst);
    let combo = combo_cell().read();
    combo.iter().all(|k| match k {
        Mod::Ctrl => m & (LCTRL | RCTRL) != 0,
        Mod::Win => m & (LWIN | RWIN) != 0,
        Mod::Shift => m & (LSHIFT | RSHIFT) != 0,
        Mod::Alt => m & (LALT | RALT) != 0,
    })
}

/// returns true when the key event should be swallowed
fn handle(vk: u32, down: bool) -> bool {
    if let Some(bit) = mod_bit(vk) {
        if down {
            MODS.fetch_or(bit, Ordering::SeqCst);
        } else {
            MODS.fetch_and(!bit, Ordering::SeqCst);
        }
    }

    // Esc cancels an in-flight dictation.
    if vk == 0x1B && down && ACTIVE.load(Ordering::SeqCst) {
        ACTIVE.store(false, Ordering::SeqCst);
        send_cmd(EngineCmd::Cancel);
        return true;
    }

    let now = combo_down();
    let was = ACTIVE.load(Ordering::SeqCst);
    if !was && now && !PAUSED.load(Ordering::SeqCst) {
        // only start on a modifier going down (ignore unrelated keys pressed while the chord is held)
        if mod_bit(vk).is_some() {
            ACTIVE.store(true, Ordering::SeqCst);
            send_cmd(EngineCmd::PttDown);
        }
    } else if was && !now {
        ACTIVE.store(false, Ordering::SeqCst);
        send_cmd(EngineCmd::PttUp);
    }
    false
}

unsafe extern "system" fn ll_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let msg = wparam.0 as u32;
        if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN || msg == WM_KEYUP || msg == WM_SYSKEYUP {
            let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            if handle(kb.vkCode, down) {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// Install the global low-level keyboard hook on its own message-pump thread.
pub fn install() {
    std::thread::Builder::new()
        .name("murmur-hotkey".into())
        .spawn(|| unsafe {
            let hmod = GetModuleHandleW(None).unwrap_or_default();
            let hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_proc), HINSTANCE(hmod.0), 0) {
                Ok(h) => {
                    crate::log_line("hotkey hook installed");
                    h
                }
                Err(e) => {
                    crate::log_line(&format!("hotkey hook FAILED: {e}"));
                    return;
                }
            };
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = hook;
        })
        .ok();
}
