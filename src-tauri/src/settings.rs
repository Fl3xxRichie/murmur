use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

pub const DEFAULT_CLEANUP_PROMPT: &str = "You are a dictation formatting engine. Fix punctuation, capitalization and obvious transcription errors; remove filler words (um, uh, like, you know) and repeated words. Structure the text: format spoken enumerations (one/two/three, first/second, number three) as a numbered list with each item on its own line, start a new paragraph where the speaker begins a new topic, and use bullet lists for unnumbered enumerations. Keep the speaker's wording, meaning and tone. Never add information, never answer or comment. Output only the formatted text.";

/// One style group: a set of apps sharing a style ("personal", "work", "email", "other").
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct StyleGroup {
    /// "personal" | "work" | "email" | "other"
    pub id: String,
    /// App ids from the catalog ("telegram", "gmail", ...) or custom names/title substrings.
    pub apps: Vec<String>,
    /// "formal" | "casual" | "very_casual"
    pub style: String,
}

impl Default for StyleGroup {
    fn default() -> Self {
        StyleGroup { id: String::new(), apps: Vec::new(), style: "formal".into() }
    }
}

pub fn default_style_groups() -> Vec<StyleGroup> {
    vec![
        StyleGroup { id: "personal".into(), apps: Vec::new(), style: "casual".into() },
        StyleGroup { id: "work".into(), apps: Vec::new(), style: "formal".into() },
        StyleGroup { id: "email".into(), apps: Vec::new(), style: "formal".into() },
        StyleGroup { id: "other".into(), apps: Vec::new(), style: "formal".into() },
    ]
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    /// "ctrl+win" | "ctrl+shift" | "ctrl+alt" | "alt+shift"
    pub hotkey: String,
    /// "small" | "large" overlay pill
    pub overlay_size: String,
    /// "paste" | "type"
    pub insert_method: String,
    /// "auto" | "en" | "ru" | "uk"
    pub language: String,
    /// "formal" | "casual" | "very_casual"
    pub style: String,
    pub context_aware: bool,
    pub restore_clipboard: bool,
    pub sounds: bool,
    pub save_audio: bool,
    pub low_cpu: bool,
    /// Spoken "new line" / "new paragraph" commands (strict: the phrase must be its own sentence).
    pub voice_commands: bool,
    /// Offline, conservative resolution of explicit spoken self-corrections ("No, don't open X. Open Y.").
    pub resolve_corrections: bool,
    pub cleanup_enabled: bool,
    pub cleanup_base_url: String,
    pub cleanup_api_key: String,
    pub cleanup_model: String,
    pub cleanup_prompt: String,
    /// Optional "reasoning_effort" sent to the cleanup endpoint (e.g. "none" for reasoning models on Ollama Cloud).
    pub cleanup_reasoning_effort: String,
    pub autostart: bool,
    /// Learn repeated misheard -> corrected pairs (raw vs cleaned text) into the dictionary.
    pub auto_learn: bool,
    /// Style groups (personal / work / email / other): each holds app ids and its own style.
    pub style_groups: Vec<StyleGroup>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hotkey: "ctrl+shift".into(),
            overlay_size: "small".into(),
            insert_method: "paste".into(),
            language: "auto".into(),
            style: "formal".into(),
            context_aware: true,
            restore_clipboard: true,
            sounds: true,
            save_audio: true,
            low_cpu: false,
            voice_commands: false,
            resolve_corrections: true,
            cleanup_enabled: false,
            cleanup_base_url: "https://api.openai.com/v1".into(),
            cleanup_api_key: String::new(),
            cleanup_model: "gpt-4o-mini".into(),
            cleanup_prompt: DEFAULT_CLEANUP_PROMPT.into(),
            cleanup_reasoning_effort: String::new(),
            autostart: false,
            auto_learn: false,
            style_groups: default_style_groups(),
        }
    }
}

/// Catalog patterns for known apps; unknown/custom ids match literally against program name or title.
fn app_matches(id: &str, app_l: &str, title_l: &str) -> bool {
    // The X desktop app reports its program name as "X", while windows usually carry titles like
    // "Home / X"; its legacy name "Twitter" still appears in some windows.
    if id == "x" {
        return app_l == "x"
            || title_l == "x"
            || title_l.ends_with(" / x")
            || app_l.contains("twitter")
            || title_l.contains("twitter");
    }
    let pats: Option<&[&str]> = match id {
        "whatsapp" => Some(&["whatsapp"]),
        "telegram" => Some(&["telegram"]),
        "discord" => Some(&["discord"]),
        "instagram" => Some(&["instagram"]),
        "messenger" => Some(&["messenger"]),
        "slack" => Some(&["slack"]),
        "teams" => Some(&["teams"]),
        "gmail" => Some(&["gmail"]),
        "outlook" => Some(&["outlook"]),
        "linkedin" => Some(&["linkedin"]),
        "notion" => Some(&["notion"]),
        "chatgpt" => Some(&["chatgpt"]),
        "claude" => Some(&["claude"]),
        "gemini" => Some(&["gemini"]),
        _ => None,
    };
    match pats {
        Some(list) => list.iter().any(|p| app_l.contains(p) || title_l.contains(p)),
        None => app_l.contains(id) || title_l.contains(id),
    }
}

impl Settings {
    pub fn load(path: &std::path::Path) -> Settings {
        let mut settings: Settings = match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
            Err(_) => Settings::default(),
        };
        // Keys protected by save() are stored as "dpapi:<base64>"; a legacy plaintext key has no
        // prefix and stays usable until the next save encrypts it. A key that cannot be decrypted
        // (corrupt data, another Windows user, a different machine) is cleared so the user can
        // re-enter it instead of sending garbage to the cleanup endpoint.
        if let Some(encoded) = settings.cleanup_api_key.strip_prefix(DPAPI_PREFIX) {
            settings.cleanup_api_key = dpapi_unprotect(encoded).unwrap_or_default();
        }
        settings
    }

    pub fn save(&self, path: &std::path::Path) -> Result<(), String> {
        let mut value = serde_json::to_value(self).map_err(|e| e.to_string())?;
        if !self.cleanup_api_key.is_empty() {
            let protected = dpapi_protect(&self.cleanup_api_key)?;
            value["cleanup_api_key"] = serde_json::Value::String(protected);
        }
        let s = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
        std::fs::write(path, s).map_err(|e| e.to_string())
    }

    /// Style for a focused app: the first style group listing a matching app wins; else the global style.
    pub fn style_for(&self, app_name: &str, title: &str) -> String {
        let a = app_name.to_lowercase();
        let t = title.to_lowercase();
        for g in &self.style_groups {
            for id in &g.apps {
                let id = id.trim().to_lowercase();
                if id.is_empty() {
                    continue;
                }
                if app_matches(&id, &a, &t) {
                    let st = g.style.trim();
                    return if matches!(st, "formal" | "casual" | "very_casual") {
                        st.to_string()
                    } else {
                        self.style.clone()
                    };
                }
            }
        }
        self.style.clone()
    }

    /// Human label for the hotkey, e.g. ["Ctrl", "Win"].
    pub fn hotkey_keys(&self) -> Vec<&'static str> {
        match self.hotkey.as_str() {
            "ctrl+shift" => vec!["Ctrl", "Shift"],
            "ctrl+alt" => vec!["Ctrl", "Alt"],
            "alt+shift" => vec!["Alt", "Shift"],
            "ctrl+win" => vec!["Ctrl", "Win"],
            _ => vec!["Ctrl", "Shift"],
        }
    }
}

const DPAPI_PREFIX: &str = "dpapi:";

/// Encrypt `plain` for the current Windows user with DPAPI and return "dpapi:<base64>".
fn dpapi_protect(plain: &str) -> Result<String, String> {
    let bytes = plain.as_bytes();
    let input = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &input,
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|e| format!("Failed to encrypt cleanup API key with Windows DPAPI: {e}"))?;
        if output.pbData.is_null() {
            return Err("Windows DPAPI returned an empty encrypted buffer".into());
        }
        let protected = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(HLOCAL(output.pbData as *mut core::ffi::c_void));
        Ok(format!("{DPAPI_PREFIX}{}", STANDARD.encode(protected)))
    }
}

/// Decrypt the base64 payload of a "dpapi:<base64>" value for the current Windows user.
fn dpapi_unprotect(encoded: &str) -> Result<String, String> {
    let data = STANDARD
        .decode(encoded)
        .map_err(|e| format!("Invalid base64 in protected cleanup API key: {e}"))?;
    if data.is_empty() {
        return Err("Protected cleanup API key is empty".into());
    }
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output)
            .map_err(|e| format!("Failed to decrypt cleanup API key with Windows DPAPI: {e}"))?;
        if output.pbData.is_null() {
            return Err("Windows DPAPI returned an empty decrypted buffer".into());
        }
        let decrypted = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let plain = std::str::from_utf8(decrypted)
            .map(str::to_owned)
            .map_err(|e| format!("Decrypted cleanup API key is not valid UTF-8: {e}"));
        let _ = LocalFree(HLOCAL(output.pbData as *mut core::ffi::c_void));
        plain
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    /// Unique file under the OS temp dir, removed on drop (including on assertion failure).
    struct TempSettingsFile(PathBuf);

    impl TempSettingsFile {
        fn new(label: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let mut path = std::env::temp_dir();
            path.push(format!(
                "murmur-settings-test-{label}-{}-{nanos}-{}.json",
                std::process::id(),
                TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            TempSettingsFile(path)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempSettingsFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn default_settings_leave_auto_learn_off_and_key_empty() {
        let s = Settings::default();
        assert!(!s.auto_learn, "auto_learn must default to false for new installs");
        assert!(s.cleanup_api_key.is_empty());
    }

    #[test]
    fn app_matches_x_app_and_window_titles() {
        // App name is literally "X".
        assert!(app_matches("x", "x", ""));
        assert!(app_matches("x", "x", "home / x"));
        // Titles shown by the X desktop app.
        assert!(app_matches("x", "chrome", "home / x"));
        assert!(app_matches("x", "chrome", "notifications / x"));
        assert!(app_matches("x", "chrome", "x"));
        // Legacy twitter naming in either the program name or the title.
        assert!(app_matches("x", "twitter", ""));
        assert!(app_matches("x", "chrome", "twitter home"));
        // The X rules must not match arbitrary names/titles that merely contain an x.
        assert!(!app_matches("x", "chrome", "home"));
        assert!(!app_matches("x", "xbox", "xbox app"));
        assert!(!app_matches("x", "chrome", "home / xbox"));
        assert!(!app_matches("x", "explorer", "index"));
    }

    #[test]
    fn app_matches_telegram_by_app_or_title() {
        assert!(app_matches("telegram", "telegram", ""));
        assert!(app_matches("telegram", "telegramdesktop", ""));
        assert!(app_matches("telegram", "chrome", "telegram web"));
        assert!(!app_matches("telegram", "slack", "general"));
    }

    #[test]
    fn app_matches_unmatched_app_returns_false() {
        assert!(!app_matches("slack", "notepad", "untitled"));
        assert!(!app_matches("x", "notepad", "untitled"));
        assert!(!app_matches("obsidian", "notepad", "untitled"));
    }

    #[test]
    fn app_matches_custom_ids_literally() {
        assert!(app_matches("obsidian", "obsidian", ""));
        assert!(app_matches("obsidian", "chrome", "obsidian - vault"));
        assert!(app_matches("my notes", "my notes", ""));
        assert!(!app_matches("my notes", "notepad", "untitled"));
    }

    #[test]
    fn dpapi_roundtrip_ascii_and_non_ascii() {
        let keys = ["sk-test-ASCII-key-0123456789", "ключ-κλειδί-密钥-clé-🔐"];
        for key in keys {
            let stored = dpapi_protect(key).expect("DPAPI protect should succeed");
            assert!(stored.starts_with(DPAPI_PREFIX), "stored value must carry the dpapi: prefix");
            assert!(!stored.contains(key), "protected value must not contain the plaintext");
            let encoded = stored.strip_prefix(DPAPI_PREFIX).unwrap();
            let plain = dpapi_unprotect(encoded).expect("DPAPI unprotect should succeed");
            assert_eq!(plain, key);
        }
    }

    #[test]
    fn save_encrypts_key_on_disk_and_load_decrypts_it() {
        let temp = TempSettingsFile::new("roundtrip");
        let key = "sk-super-secret-cleanup-key-1234567890";
        let mut settings = Settings::default();
        settings.cleanup_api_key = key.into();
        settings.hotkey = "ctrl+win".into();
        settings.auto_learn = true;
        settings.save(temp.path()).expect("save should succeed");

        let raw = std::fs::read_to_string(temp.path()).expect("saved settings should be readable");
        assert!(!raw.contains(key), "plaintext key must never reach disk");
        assert!(raw.contains("dpapi:"), "protected key must be written with the dpapi: prefix");

        let value: serde_json::Value = serde_json::from_str(&raw).expect("saved JSON must parse");
        let stored = value["cleanup_api_key"].as_str().expect("cleanup_api_key must be a string");
        assert!(stored.starts_with(DPAPI_PREFIX));
        let mut keys: Vec<&str> = value.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec![
                "auto_learn",
                "autostart",
                "cleanup_api_key",
                "cleanup_base_url",
                "cleanup_enabled",
                "cleanup_model",
                "cleanup_prompt",
                "cleanup_reasoning_effort",
                "context_aware",
                "hotkey",
                "insert_method",
                "language",
                "low_cpu",
                "overlay_size",
                "resolve_corrections",
                "restore_clipboard",
                "save_audio",
                "sounds",
                "style",
                "style_groups",
                "voice_commands",
            ]
        );

        let loaded = Settings::load(temp.path());
        assert_eq!(loaded.cleanup_api_key, key);
        assert_eq!(loaded.hotkey, "ctrl+win");
        assert!(loaded.auto_learn, "explicitly saved auto_learn=true must stay true");
    }

    #[test]
    fn resolve_corrections_defaults_on_for_old_settings() {
        let temp = TempSettingsFile::new("legacy-resolve");
        let raw = serde_json::json!({ "hotkey": "ctrl+shift", "cleanup_api_key": "" }).to_string();
        std::fs::write(temp.path(), raw).unwrap();
        let loaded = Settings::load(temp.path());
        assert!(loaded.resolve_corrections, "older settings without the field must default it on");
    }

    #[test]
    fn load_legacy_plaintext_key_returns_it_unchanged() {
        let temp = TempSettingsFile::new("legacy");
        let raw = serde_json::json!({ "cleanup_api_key": "legacy-plaintext-key" }).to_string();
        std::fs::write(temp.path(), raw).unwrap();
        let loaded = Settings::load(temp.path());
        assert_eq!(loaded.cleanup_api_key, "legacy-plaintext-key");
    }

    #[test]
    fn legacy_plaintext_key_is_encrypted_by_the_next_save() {
        let temp = TempSettingsFile::new("legacy-resave");
        let raw = serde_json::json!({ "cleanup_api_key": "legacy-plaintext-key" }).to_string();
        std::fs::write(temp.path(), raw).unwrap();
        let loaded = Settings::load(temp.path());
        assert_eq!(loaded.cleanup_api_key, "legacy-plaintext-key");

        loaded.save(temp.path()).expect("save should succeed");
        let raw = std::fs::read_to_string(temp.path()).unwrap();
        assert!(!raw.contains("legacy-plaintext-key"));
        assert!(raw.contains("dpapi:"));
        assert_eq!(Settings::load(temp.path()).cleanup_api_key, "legacy-plaintext-key");
    }

    #[test]
    fn load_corrupt_dpapi_values_yield_empty_key() {
        let bad_base64 = TempSettingsFile::new("corrupt-base64");
        let raw = serde_json::json!({ "cleanup_api_key": "dpapi:!!!not-base64!!!" }).to_string();
        std::fs::write(bad_base64.path(), raw).unwrap();
        assert_eq!(Settings::load(bad_base64.path()).cleanup_api_key, "");

        let bad_cipher = TempSettingsFile::new("corrupt-cipher");
        let raw = serde_json::json!({
            "cleanup_api_key": format!("dpapi:{}", STANDARD.encode(b"not a dpapi blob"))
        })
        .to_string();
        std::fs::write(bad_cipher.path(), raw).unwrap();
        assert_eq!(Settings::load(bad_cipher.path()).cleanup_api_key, "");
    }

    #[test]
    fn empty_key_stays_empty_on_disk_and_after_load() {
        let temp = TempSettingsFile::new("empty");
        let settings = Settings::default();
        assert!(settings.cleanup_api_key.is_empty());
        settings.save(temp.path()).expect("save should succeed");
        let raw = std::fs::read_to_string(temp.path()).unwrap();
        assert!(!raw.contains("dpapi:"));
        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(value["cleanup_api_key"].as_str(), Some(""));
        assert!(Settings::load(temp.path()).cleanup_api_key.is_empty());
    }
}
