pub mod engine;
pub mod hotkey;
pub mod insert;
pub mod settings;
pub mod store;

use parking_lot::Mutex;
use serde::Serialize;
use settings::Settings;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use store::{DictEntry, HistoryRow, SnippetEntry, Stats, Store};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct Paths {
    pub data_dir: PathBuf,
    pub audio_dir: PathBuf,
    pub model_dir: PathBuf,
    pub settings_path: PathBuf,
}

#[derive(Default, Serialize, Clone)]
pub struct EngineStatus {
    pub ready: bool,
    pub error: Option<String>,
    pub langs: Vec<String>,
    pub model_dir: String,
    pub lid: bool,
}

pub struct AppState {
    pub paths: Paths,
    pub store: Store,
    pub settings: Mutex<Settings>,
    pub engine: Mutex<EngineStatus>,
}

static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

pub fn log_line(msg: &str) {
    if let Some(p) = LOG_PATH.get() {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = writeln!(f, "[{}] {}", store::now_ms(), msg);
        }
    }
    #[cfg(debug_assertions)]
    eprintln!("{msg}");
}

/// Soft start tone; non-blocking Windows sound alias.
pub fn beep() {
    use windows::core::PCWSTR;
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FLAGS};
    let alias = wide("SystemNotification");
    unsafe {
        let _ = PlaySoundW(PCWSTR(alias.as_ptr()), None, SND_FLAGS(SND_ALIAS.0 | SND_ASYNC.0));
    }
}

const MODEL_FILES: [&str; 4] = ["en-ru-uk.tzf", "silero_vad.onnx", "tinylid.bin", "tinypar.tpar"];

fn ensure_models(app: &AppHandle, model_dir: &Path) -> Result<(), String> {
    if MODEL_FILES.iter().all(|f| model_dir.join(f).exists()) {
        return Ok(());
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(res) = app.path().resource_dir() {
        candidates.push(res.join("resources").join("models"));
        candidates.push(res.join("models"));
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources").join("models"));
    let src = candidates
        .into_iter()
        .find(|d| d.join("en-ru-uk.tzf").exists())
        .ok_or_else(|| "bundled model files not found".to_string())?;
    std::fs::create_dir_all(model_dir).map_err(|e| e.to_string())?;
    for f in MODEL_FILES {
        let from = src.join(f);
        let to = model_dir.join(f);
        if from.exists() && !to.exists() {
            std::fs::copy(&from, &to).map_err(|e| format!("copy {f}: {e}"))?;
        }
    }
    Ok(())
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let open_i = MenuItem::with_id(app, "open", "Open Murmur", true, None::<&str>)?;
    let quit_i = MenuItem::with_id(app, "quit", "Quit Murmur", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open_i, &quit_i])?;
    let mut builder = TrayIconBuilder::new()
        .tooltip("Murmur: hold Ctrl+Shift to dictate")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "quit" => {
                app.exit(0);
                std::process::exit(0);
            }
            "open" => show_main(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    let _tray = builder.build(app)?;
    Ok(())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Make the overlay window non-activating and click-through at the Win32 level as well.
fn setup_overlay(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("overlay") {
        let _ = w.set_ignore_cursor_events(false);
        #[allow(unused)]
        {
            let _ = w.set_focusable(false);
        }
    }
    // The window may not exist the instant setup runs; retry briefly on a helper thread.
    std::thread::spawn(|| {
        for _ in 0..40 {
            if apply_overlay_exstyle() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    });
}

fn apply_overlay_exstyle() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };
    unsafe {
        let title = wide("Murmur Overlay");
        if let Ok(hwnd) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) {
            if !hwnd.0.is_null() {
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize | WS_EX_TOOLWINDOW.0 as isize);
                return true;
            }
        }
    }
    false
}

/// Dev helper: show the overlay with canned content so the pill can be inspected/screenshotted.
#[cfg(debug_assertions)]
#[tauri::command]
fn dev_overlay_preview(app: AppHandle, mode: String, size: Option<String>) {
    let size = size.unwrap_or_else(|| app.state::<AppState>().settings.lock().overlay_size.clone());
    engine::position_overlay_for(&app, &size);
    if let Some(w) = app.get_webview_window("overlay") {
        let _ = w.show();
    }
    match mode.as_str() {
        "listening" => {
            let _ = app.emit("overlay-state", serde_json::json!({"state":"listening","app":"chrome","lang":"en","hotkey":["Ctrl","Shift"],"size":size}));
            let _ = app.emit("overlay-level", serde_json::json!({"level":0.62}));
            let _ = app.emit("overlay-text", serde_json::json!({"text":"I also don't think there's a reason why, under the capture page, they should have an Add Capture button."}));
        }
        "done" => {
            let _ = app.emit("overlay-state", serde_json::json!({"state":"done","text":"Deploy the new build to production and check the dashboard.","ms":214,"app":"chrome","lang":"en","size":size}));
        }
        "error" => {
            let _ = app.emit("overlay-state", serde_json::json!({"state":"error","message":"microphone: no input device","size":size}));
        }
        _ => {
            let _ = app.emit("overlay-state", serde_json::json!({"state":"idle"}));
        }
    }
}

/// Overlay close button: cancels an in-flight session (or just hides the pill when idle).
#[tauri::command]
fn dismiss_overlay() {
    engine::send_cmd(engine::EngineCmd::Dismiss);
}

#[cfg(debug_assertions)]
#[tauri::command]
fn dev_run_wav(path: String) {
    engine::send_cmd(engine::EngineCmd::RunWav { path });
}

#[derive(serde::Serialize)]
struct EditResult {
    edited: String,
    added: Vec<String>,
}

fn norm_token(t: &str) -> String {
    t.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

/// Word-level LCS diff between the inserted transcript and the user's corrected version.
/// Returns replacement pairs for each changed span: (what was inserted, what it should be).
pub(crate) fn derive_corrections(before: &str, after: &str) -> Vec<(String, String)> {
    let a: Vec<&str> = before.split_whitespace().collect();
    let b: Vec<&str> = after.split_whitespace().collect();
    let na: Vec<String> = a.iter().map(|t| norm_token(t)).collect();
    let nb: Vec<String> = b.iter().map(|t| norm_token(t)).collect();
    let (n, m) = (a.len(), b.len());
    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if !na[i].is_empty() && na[i] == nb[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let mut pairs: Vec<(String, String)> = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    let mut old_run: Vec<&str> = Vec::new();
    let mut new_run: Vec<&str> = Vec::new();
    let flush = |old_run: &mut Vec<&str>, new_run: &mut Vec<&str>, pairs: &mut Vec<(String, String)>| {
        if !old_run.is_empty() && !new_run.is_empty() && old_run.len() <= 5 && new_run.len() <= 5 {
            let old_phrase = old_run.join(" ");
            let new_phrase = new_run.join(" ");
            if old_phrase.to_lowercase() != new_phrase.to_lowercase() {
                pairs.push((old_phrase, new_phrase));
            }
        }
        old_run.clear();
        new_run.clear();
    };
    while i < n || j < m {
        if i < n && j < m && !na[i].is_empty() && na[i] == nb[j] {
            flush(&mut old_run, &mut new_run, &mut pairs);
            i += 1;
            j += 1;
        } else if j < m && (i >= n || dp[i][j + 1] >= dp[i + 1][j]) {
            new_run.push(b[j]);
            j += 1;
        } else {
            old_run.push(a[i]);
            i += 1;
        }
    }
    flush(&mut old_run, &mut new_run, &mut pairs);
    pairs
}

/// Save a corrected transcript. With `learn`, changed spans become dictionary entries
/// (old phrase -> new phrase) plus a bias phrase for the corrected wording.
#[tauri::command]
fn edit_history(app: AppHandle, state: State<AppState>, id: i64, text: String, learn: bool) -> Result<EditResult, String> {
    let row = state.store.get_history_row(id).ok_or_else(|| "Transcript not found".to_string())?;
    let before = if row.edited.trim().is_empty() { row.text.clone() } else { row.edited.clone() };
    let after = text.trim().to_string();
    state.store.set_history_edited(id, &after)?;
    let mut added: Vec<String> = Vec::new();
    if learn && !after.is_empty() {
        for (old, new) in derive_corrections(&before, &after) {
            let strip = |t: &str| t.trim().trim_matches(|c: char| !c.is_alphanumeric()).trim().to_string();
            let (old, new) = (strip(&old), strip(&new));
            if old.chars().count() < 2 || new.is_empty() {
                continue;
            }
            if state.store.add_dictionary_if_missing(&old, &new)? {
                added.push(format!("{old} → {new}"));
            }
            if new.split_whitespace().count() <= 2 && state.store.add_dictionary_if_missing(&new, "")? {
                added.push(new.clone());
            }
        }
        engine::send_cmd(engine::EngineCmd::SettingsChanged);
    }
    let _ = app.emit("history-changed", serde_json::json!({}));
    Ok(EditResult { edited: after, added })
}

#[cfg(debug_assertions)]
#[tauri::command]
fn dev_overlay_hide(app: AppHandle) {
    if let Some(w) = app.get_webview_window("overlay") {
        let _ = w.hide();
    }
    let _ = app.emit("overlay-state", serde_json::json!({"state":"idle"}));
}

pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let handle = app.handle().clone();
            let data_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
            let audio_dir = data_dir.join("audio");
            std::fs::create_dir_all(&audio_dir).map_err(|e| e.to_string())?;
            let _ = LOG_PATH.set(data_dir.join("murmur.log"));
            log_line(&format!("Murmur {} starting", env!("CARGO_PKG_VERSION")));

            let settings_path = data_dir.join("settings.json");
            let model_dir = data_dir.join("models");
            if let Err(e) = ensure_models(&handle, &model_dir) {
                log_line(&format!("models: {e}"));
            }
            let settings = Settings::load(&settings_path);
            let store = Store::open(&data_dir.join("history.db")).map_err(|e| e.to_string())?;
            let paths = Paths { data_dir, audio_dir, model_dir: model_dir.clone(), settings_path };
            app.manage(AppState {
                paths,
                store,
                settings: Mutex::new(settings.clone()),
                engine: Mutex::new(EngineStatus { model_dir: model_dir.to_string_lossy().to_string(), ..Default::default() }),
            });

            hotkey::set_combo(&settings.hotkey);
            setup_overlay(&handle);
            if let Err(e) = setup_tray(&handle) {
                log_line(&format!("tray: {e}"));
            }
            engine::init(handle.clone());
            hotkey::install();
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        });

    #[cfg(debug_assertions)]
    let builder = builder.invoke_handler(tauri::generate_handler![
        get_settings,
        save_settings,
        get_engine_status,
        get_stats,
        list_history,
        delete_history,
        clear_history,
        get_audio,
        list_dictionary,
        add_dictionary,
        update_dictionary,
        delete_dictionary,
        list_snippets,
        add_snippet,
        update_snippet,
        delete_snippet,
        copy_text,
        open_data_dir,
        hide_main,
        quit_app,
        dev_overlay_preview,
        dev_overlay_hide,
        dev_run_wav,
        dismiss_overlay,
        edit_history,
        open_link,
        check_update,
        install_update,
    ]);

    #[cfg(not(debug_assertions))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        get_settings,
        save_settings,
        get_engine_status,
        get_stats,
        list_history,
        delete_history,
        clear_history,
        get_audio,
        list_dictionary,
        add_dictionary,
        update_dictionary,
        delete_dictionary,
        list_snippets,
        add_snippet,
        update_snippet,
        delete_snippet,
        copy_text,
        open_data_dir,
        hide_main,
        quit_app,
        dismiss_overlay,
        edit_history,
        open_link,
        check_update,
        install_update,
    ]);

    builder
        .run(tauri::generate_context!())
        .expect("error while running Murmur");
}

// ---------------------------------------------------------------------------
// commands
// ---------------------------------------------------------------------------

#[tauri::command]
fn get_settings(state: State<AppState>) -> Settings {
    state.settings.lock().clone()
}

#[tauri::command]
fn save_settings(app: AppHandle, state: State<AppState>, new_settings: Settings) -> Result<Settings, String> {
    use tauri_plugin_autostart::ManagerExt;
    let launcher = app.autolaunch();
    if new_settings.autostart {
        let _ = launcher.enable();
    } else {
        let _ = launcher.disable();
    }
    new_settings.save(&state.paths.settings_path)?;
    *state.settings.lock() = new_settings.clone();
    hotkey::set_combo(&new_settings.hotkey);
    engine::send_cmd(engine::EngineCmd::SettingsChanged);
    Ok(new_settings)
}

#[tauri::command]
fn get_engine_status(state: State<AppState>) -> EngineStatus {
    state.engine.lock().clone()
}

#[tauri::command]
fn get_stats(state: State<AppState>) -> Stats {
    state.store.stats().unwrap_or_default()
}

#[tauri::command]
fn list_history(state: State<AppState>, query: Option<String>) -> Vec<HistoryRow> {
    state.store.list_history(query.as_deref().unwrap_or("")).unwrap_or_default()
}

#[tauri::command]
fn delete_history(app: AppHandle, state: State<AppState>, id: i64) -> Result<(), String> {
    if let Some(name) = state.store.history_audio(id) {
        let _ = std::fs::remove_file(state.paths.audio_dir.join(name));
    }
    state.store.delete_history(id)?;
    let _ = app.emit("history-changed", serde_json::json!({}));
    Ok(())
}

#[tauri::command]
fn clear_history(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    if let Ok(rows) = state.store.list_history("") {
        for r in rows {
            if let Some(name) = r.audio {
                let _ = std::fs::remove_file(state.paths.audio_dir.join(name));
            }
        }
    }
    state.store.clear_history()?;
    let _ = app.emit("history-changed", serde_json::json!({}));
    Ok(())
}

#[tauri::command]
fn get_audio(state: State<AppState>, id: i64) -> Option<String> {
    use base64::Engine as _;
    let name = state.store.history_audio(id)?;
    let bytes = std::fs::read(state.paths.audio_dir.join(name)).ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(bytes))
}

#[tauri::command]
fn list_dictionary(state: State<AppState>) -> Vec<DictEntry> {
    state.store.list_dictionary()
}

#[tauri::command]
fn add_dictionary(state: State<AppState>, phrase: String, replacement: String) -> Result<Vec<DictEntry>, String> {
    if phrase.trim().is_empty() {
        return Err("phrase is empty".into());
    }
    state.store.add_dictionary(&phrase, &replacement)?;
    engine::send_cmd(engine::EngineCmd::SettingsChanged);
    Ok(state.store.list_dictionary())
}

#[tauri::command]
fn update_dictionary(
    state: State<AppState>,
    id: i64,
    phrase: String,
    replacement: String,
    enabled: bool,
) -> Result<Vec<DictEntry>, String> {
    if phrase.trim().is_empty() {
        return Err("phrase is empty".into());
    }
    state.store.update_dictionary(id, &phrase, &replacement, enabled)?;
    engine::send_cmd(engine::EngineCmd::SettingsChanged);
    Ok(state.store.list_dictionary())
}

#[tauri::command]
fn delete_dictionary(state: State<AppState>, id: i64) -> Result<Vec<DictEntry>, String> {
    state.store.delete_dictionary(id)?;
    engine::send_cmd(engine::EngineCmd::SettingsChanged);
    Ok(state.store.list_dictionary())
}

#[tauri::command]
fn list_snippets(state: State<AppState>) -> Vec<SnippetEntry> {
    state.store.list_snippets()
}

#[tauri::command]
fn add_snippet(state: State<AppState>, trigger: String, expansion: String) -> Result<Vec<SnippetEntry>, String> {
    if trigger.trim().is_empty() {
        return Err("trigger is empty".into());
    }
    state.store.add_snippet(&trigger, &expansion)?;
    Ok(state.store.list_snippets())
}

#[tauri::command]
fn update_snippet(
    state: State<AppState>,
    id: i64,
    trigger: String,
    expansion: String,
    enabled: bool,
) -> Result<Vec<SnippetEntry>, String> {
    if trigger.trim().is_empty() {
        return Err("trigger is empty".into());
    }
    state.store.update_snippet(id, &trigger, &expansion, enabled)?;
    Ok(state.store.list_snippets())
}

#[tauri::command]
fn delete_snippet(state: State<AppState>, id: i64) -> Result<Vec<SnippetEntry>, String> {
    state.store.delete_snippet(id)?;
    Ok(state.store.list_snippets())
}

#[tauri::command]
fn copy_text(text: String) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut cb| cb.set_text(text))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_data_dir(state: State<AppState>) {
    let _ = std::process::Command::new("explorer").arg(&state.paths.data_dir).spawn();
}

#[tauri::command]
fn hide_main(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

// ---------------------------------------------------------------------------
// updates (signed, opt-in; endpoint and public key live under plugins.updater)
// ---------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateInfo {
    available: bool,
    current: String,
    version: Option<String>,
    notes: Option<String>,
}

#[tauri::command]
async fn check_update(app: AppHandle) -> Result<UpdateInfo, String> {
    use tauri_plugin_updater::UpdaterExt;
    let current = app.package_info().version.to_string();
    let found = app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())?;
    match found {
        Some(u) => {
            log_line(&format!("update: {} is available (running {current})", u.version));
            Ok(UpdateInfo {
                available: true,
                current,
                version: Some(u.version.clone()),
                notes: u.body.clone(),
            })
        }
        None => Ok(UpdateInfo { available: false, current, version: None, notes: None }),
    }
}

#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_updater::UpdaterExt;
    let update = app
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Murmur is already up to date".to_string())?;
    let version = update.version.clone();
    log_line(&format!("update: downloading {version}"));
    let mut downloaded: u64 = 0;
    let mut last_emit = std::time::Instant::now();
    let progress_app = app.clone();
    let done_app = app.clone();
    update
        .download_and_install(
            move |chunk_length, content_length| {
                downloaded += chunk_length as u64;
                if last_emit.elapsed().as_millis() >= 120 {
                    last_emit = std::time::Instant::now();
                    let _ = progress_app.emit(
                        "update-progress",
                        serde_json::json!({"phase": "downloading", "downloaded": downloaded, "total": content_length}),
                    );
                }
            },
            move || {
                let _ = done_app.emit("update-progress", serde_json::json!({"phase": "installing"}));
            },
        )
        .await
        .map_err(|e| {
            let msg = format!("update {version} failed: {e}");
            log_line(&format!("update: {msg}"));
            msg
        })?;
    log_line(&format!("update: {version} installed, restarting"));
    app.restart();
}

fn link_url(key: &str) -> Option<&'static str> {
    Some(match key {
        "github" => "https://github.com/Fl3xxRichie/murmur",
        "releases" => "https://github.com/Fl3xxRichie/murmur/releases",
        "issues" => "https://github.com/Fl3xxRichie/murmur/issues",
        "license" => "https://github.com/Fl3xxRichie/murmur/blob/master/LICENSE",
        _ => return None,
    })
}

/// Open one of the project's own pages in the default browser. Keys are allow-listed in Rust so
/// the webview cannot ask the shell to open arbitrary URLs.
#[tauri::command]
fn open_link(link: String) -> Result<(), String> {
    let url = link_url(&link).ok_or_else(|| "unknown link".to_string())?;
    std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::link_url;

    #[test]
    fn links_are_allowlisted() {
        assert_eq!(link_url("github"), Some("https://github.com/Fl3xxRichie/murmur"));
        assert!(link_url("releases").unwrap().ends_with("/releases"));
        assert!(link_url("issues").unwrap().ends_with("/issues"));
        assert!(link_url("license").unwrap().ends_with("/LICENSE"));
        assert_eq!(link_url("https://example.com"), None);
        assert_eq!(link_url("github "), None);
        assert_eq!(link_url(""), None);
    }
}
