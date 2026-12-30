use serde::{Deserialize, Serialize};

pub const DEFAULT_CLEANUP_PROMPT: &str = "You are a dictation cleanup engine. Fix punctuation, capitalization and obvious transcription errors, remove filler words (um, uh, like, you know) and repeated words. Keep the speaker's wording, meaning and tone. Never add information. Output only the cleaned text.";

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
    pub cleanup_enabled: bool,
    pub cleanup_base_url: String,
    pub cleanup_api_key: String,
    pub cleanup_model: String,
    pub cleanup_prompt: String,
    pub autostart: bool,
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
            cleanup_enabled: false,
            cleanup_base_url: "https://api.openai.com/v1".into(),
            cleanup_api_key: String::new(),
            cleanup_model: "gpt-4o-mini".into(),
            cleanup_prompt: DEFAULT_CLEANUP_PROMPT.into(),
            autostart: false,
        }
    }
}

impl Settings {
    pub fn load(path: &std::path::Path) -> Settings {
        match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
            Err(_) => Settings::default(),
        }
    }

    pub fn save(&self, path: &std::path::Path) -> Result<(), String> {
        let s = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, s).map_err(|e| e.to_string())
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
