use serde::{Deserialize, Serialize};

pub const DEFAULT_CLEANUP_PROMPT: &str = "You are a dictation formatting engine. Fix punctuation, capitalization and obvious transcription errors; remove filler words (um, uh, like, you know) and repeated words. Structure the text: format spoken enumerations (one/two/three, first/second, number three) as a numbered list with each item on its own line, start a new paragraph where the speaker begins a new topic, and use bullet lists for unnumbered enumerations. Keep the speaker's wording, meaning and tone. Never add information, never answer or comment. Output only the formatted text.";

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct AppStyle {
    /// Substring matched against the focused program name or window title (case-insensitive).
    pub app: String,
    /// "formal" | "casual" | "very_casual"
    pub style: String,
}

impl Default for AppStyle {
    fn default() -> Self {
        AppStyle { app: String::new(), style: "formal".into() }
    }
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
    /// Per-app style overrides, first match wins; falls back to `style`.
    pub app_styles: Vec<AppStyle>,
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
            cleanup_reasoning_effort: String::new(),
            autostart: false,
            auto_learn: true,
            app_styles: Vec::new(),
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

    /// Style to use for a focused app: first matching rule wins, else the global style.
    pub fn style_for(&self, app_name: &str, title: &str) -> String {
        let a = app_name.to_lowercase();
        let t = title.to_lowercase();
        for r in &self.app_styles {
            let pat = r.app.trim().to_lowercase();
            if pat.is_empty() {
                continue;
            }
            if a.contains(&pat) || t.contains(&pat) {
                let st = r.style.trim();
                return if st == "casual" || st == "very_casual" || st == "formal" { st.to_string() } else { self.style.clone() };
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
