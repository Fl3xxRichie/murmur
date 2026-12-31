use crate::engine::{send_cmd, EngineCmd};
use parking_lot::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HHOOK, KillTimer, SetTimer, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WM_TIMER,
};

const LCTRL: u32 = 1 << 0;
const RCTRL: u32 = 1 << 1;
const LWIN: u32 = 1 << 2;
const RWIN: u32 = 1 << 3;
const LSHIFT: u32 = 1 << 4;
const RSHIFT: u32 = 1 << 5;
const LALT: u32 = 1 << 6;
const RALT: u32 = 1 << 7;

const WATCHDOG_TIMER_ID: usize = 0x4D4D;
const WATCHDOG_MS: u32 = 500;
/// Reinstall the hook every 30 s. Windows silently drops low-level hooks that exceed
/// LowLevelHooksTimeout, and there is no API to ask whether ours is still alive.
const HOOK_REFRESH_TICKS: u32 = 60;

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

fn combo_down_with(m: u32, combo: &[Mod]) -> bool {
    combo.iter().all(|k| match k {
        Mod::Ctrl => m & (LCTRL | RCTRL) != 0,
        Mod::Win => m & (LWIN | RWIN) != 0,
        Mod::Shift => m & (LSHIFT | RSHIFT) != 0,
        Mod::Alt => m & (LALT | RALT) != 0,
    })
}

fn combo_down() -> bool {
    combo_down_with(MODS.load(Ordering::SeqCst), &combo_cell().read())
}

/// Read the physical modifier state from the OS in the same bit layout the hook keeps.
unsafe fn poll_mods() -> u32 {
    let keys: [(i32, u32); 8] = [
        (0xA2, LCTRL),
        (0xA3, RCTRL),
        (0x5B, LWIN),
        (0x5C, RWIN),
        (0xA0, LSHIFT),
        (0xA1, RSHIFT),
        (0xA4, LALT),
        (0xA5, RALT),
    ];
    let mut m = 0u32;
    for (vk, bit) in keys {
        if GetAsyncKeyState(vk) < 0 {
            m |= bit;
        }
    }
    m
}

/// Collapse left/right bits into one flag per modifier, for change detection that
/// does not fire when only the side reported by the hook differs from the poll.
fn mod_groups(m: u32) -> u32 {
    let mut g = 0u32;
    if m & (LCTRL | RCTRL) != 0 {
        g |= 1;
    }
    if m & (LWIN | RWIN) != 0 {
        g |= 2;
    }
    if m & (LSHIFT | RSHIFT) != 0 {
        g |= 4;
    }
    if m & (LALT | RALT) != 0 {
        g |= 8;
    }
    g
}

/// Runs on the hook thread while its message pump is idle. Keeps the hook usable for the
/// whole session: no stuck modifiers after lock screen or UAC, no dictation left recording
/// when a key-up was missed, and a fresh hook when Windows quietly removed the old one.
unsafe fn watchdog_tick(hook: &mut HHOOK, ticks: u32) {
    let real = poll_mods();
    let before = MODS.swap(real, Ordering::SeqCst);
    if mod_groups(before) != mod_groups(real) {
        crate::log_line(&format!("hotkey: modifier state resynced {before:#04X} -> {real:#04X}"));
    }
    if ACTIVE.load(Ordering::SeqCst) && !combo_down() {
        ACTIVE.store(false, Ordering::SeqCst);
        crate::log_line("hotkey: watchdog released a dictation whose chord was already up");
        send_cmd(EngineCmd::PttUp);
    }
    if ticks % HOOK_REFRESH_TICKS == 0 {
        let hmod = GetModuleHandleW(None).unwrap_or_default();
        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_proc), HINSTANCE(hmod.0), 0) {
            Ok(fresh) => {
                let stale = std::mem::replace(hook, fresh);
                let _ = UnhookWindowsHookEx(stale);
            }
            Err(e) => crate::log_line(&format!("hotkey: hook refresh failed: {e}")),
        }
    }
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
            let mut hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_proc), HINSTANCE(hmod.0), 0) {
                Ok(h) => {
                    crate::log_line("hotkey hook installed");
                    h
                }
                Err(e) => {
                    crate::log_line(&format!("hotkey hook FAILED: {e}"));
                    return;
                }
            };
            if SetTimer(None, WATCHDOG_TIMER_ID, WATCHDOG_MS, None) == 0 {
                crate::log_line("hotkey: watchdog timer failed to start");
            }
            let mut msg = MSG::default();
            let mut ticks: u32 = 0;
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == WM_TIMER && msg.wParam.0 == WATCHDOG_TIMER_ID {
                    ticks = ticks.wrapping_add(1);
                    watchdog_tick(&mut hook, ticks);
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = KillTimer(None, WATCHDOG_TIMER_ID);
            let _ = UnhookWindowsHookEx(hook);
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combo_needs_every_modifier() {
        let combo = [Mod::Ctrl, Mod::Shift];
        assert!(combo_down_with(LCTRL | LSHIFT, &combo));
        assert!(combo_down_with(RCTRL | RSHIFT, &combo));
        assert!(!combo_down_with(LCTRL, &combo));
        assert!(!combo_down_with(LSHIFT, &combo));
    }

    #[test]
    fn mod_groups_collapses_left_and_right() {
        assert_eq!(mod_groups(LCTRL), mod_groups(RCTRL));
        assert_ne!(mod_groups(LCTRL), mod_groups(LSHIFT));
        assert_eq!(mod_groups(LCTRL | LSHIFT | LALT), mod_groups(RCTRL | RSHIFT | RALT));
    }

    #[test]
    fn stale_modifier_no_longer_matches() {
        let combo = [Mod::Ctrl, Mod::Win];
        let before = LCTRL | LWIN;
        assert!(combo_down_with(before, &combo));
        let resynced = before & !LWIN; // watchdog mask after a missed Win key-up
        assert!(!combo_down_with(resynced, &combo));
    }
}
