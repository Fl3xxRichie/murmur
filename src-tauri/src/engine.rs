use crate::insert;
use cpal::traits::DeviceTrait;
use crate::settings::Settings;
use crate::store::{now_ms, DictEntry, SnippetEntry};
use crate::AppState;
use serde::Serialize;
use serde_json::json;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tinyasr::{lid, Event, Models, Options, Session, Word};

pub enum EngineCmd {
    PttDown,
    PttUp,
    Cancel,
    Audio { samples: Vec<f32>, level: f32 },
    SettingsChanged,
}

static TX: OnceLock<Sender<EngineCmd>> = OnceLock::new();

pub fn send_cmd(cmd: EngineCmd) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(cmd);
    }
}

fn tx_clone() -> Option<Sender<EngineCmd>> {
    TX.get().cloned()
}

/// Spawn the ASR engine thread. Loads models once; sessions borrow from the loaded Models.
pub fn init(app: AppHandle) {
    let (tx, rx) = mpsc::channel::<EngineCmd>();
    let _ = TX.set(tx);
    let _ = std::thread::Builder::new()
        .name("murmur-engine".into())
        .spawn(move || engine_main(app, rx));
}

#[derive(Clone, Copy, PartialEq)]
enum SessionEnd {
    Done,
    Error,
    Cancelled,
    Empty,
}

fn engine_main(app: AppHandle, rx: Receiver<EngineCmd>) {
    let state = app.state::<AppState>();
    let model_dir = state.paths.model_dir.clone();
    let asr_path = model_dir.join("en-ru-uk.tzf");
    let vad_path = model_dir.join("silero_vad.onnx");
    let para_path = model_dir.join("tinypar.tpar");
    let lid_path = model_dir.join("tinylid.bin");

    let loaded = Models::load_file(&asr_path, &vad_path);
    let mut models: Option<Models> = None;
    let mut lid_model: Option<lid::Model> = None;
    match loaded {
        Ok(mut m) => {
            if para_path.exists() {
                let _ = m.set_para_file(Some(&para_path));
            }
            let threads = std::thread::available_parallelism().map(|n| n.get().min(4)).unwrap_or(4);
            m.set_threads(threads);
            let langs: Vec<String> = m.langs().iter().map(|s| s.to_string()).collect();
            if lid_path.exists() {
                match lid::Model::from_file(&lid_path) {
                    Ok(mut lm) => {
                        if let Ok(vb) = std::fs::read(&vad_path) {
                            let _ = lm.set_vad(&vb);
                        }
                        lid_model = Some(lm);
                    }
                    Err(e) => crate::log_line(&format!("lid load failed: {e}")),
                }
            }
            crate::log_line(&format!("engine ready: langs={:?} threads={threads}", langs));
            {
                let mut st = state.engine.lock();
                st.ready = true;
                st.error = None;
                st.langs = langs;
                st.lid = lid_model.is_some();
                st.model_dir = model_dir.to_string_lossy().to_string();
                let _ = app.emit("engine-ready", st.clone());
            }
            models = Some(m);
        }
        Err(e) => {
            let msg = format!("Could not load models from {}: {e}", model_dir.display());
            crate::log_line(&msg);
            {
                let mut st = state.engine.lock();
                st.ready = false;
                st.error = Some(msg.clone());
                st.model_dir = model_dir.to_string_lossy().to_string();
                let _ = app.emit("engine-error", &msg);
            }
        }
    }

    let mut hide_at: Option<Instant> = None;
    loop {
        let cmd = if let Some(t) = hide_at {
            let now = Instant::now();
            if now >= t {
                hide_overlay(&app);
                hide_at = None;
                continue;
            }
            match rx.recv_timeout(t - now) {
                Ok(c) => c,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    hide_overlay(&app);
                    hide_at = None;
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(c) => c,
                Err(_) => break,
            }
        };

        match cmd {
            EngineCmd::PttDown => {
                hide_at = None;
                if let Some(m) = models.as_ref() {
                    let end = session_run(&app, m, lid_model.as_mut(), &rx);
                    hide_at = match end {
                        SessionEnd::Done => Some(Instant::now() + Duration::from_millis(950)),
                        SessionEnd::Error => Some(Instant::now() + Duration::from_millis(2200)),
                        SessionEnd::Cancelled | SessionEnd::Empty => {
                            hide_overlay(&app);
                            None
                        }
                    };
                }
            }
            _ => {}
        }
    }
}

fn hide_overlay(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("overlay") {
        let _ = w.hide();
    }
    let _ = app.emit("overlay-state", json!({"state": "idle"}));
}

fn position_overlay(app: &AppHandle) {
    let Some(win) = app.get_webview_window("overlay") else { return };
    let w = 660.0f64;
    let h = 130.0f64;
    let mut mon = None;
    if let Ok(pos) = app.cursor_position() {
        if let Ok(Some(m)) = app.monitor_from_point(pos.x, pos.y) {
            mon = Some(m);
        }
    }
    if mon.is_none() {
        mon = app.primary_monitor().ok().flatten();
    }
    if let Some(m) = mon {
        let mp = m.position();
        let ms = m.size();
        let x = mp.x as f64 + (ms.width as f64 - w) / 2.0;
        let y = mp.y as f64 + ms.height as f64 - h - 60.0;
        let _ = win.set_position(tauri::PhysicalPosition::new(x.round() as i32, y.round() as i32));
    }
}

fn make_session<'m>(
    models: &'m Models,
    lang: &str,
    s: &Settings,
    dict: &[DictEntry],
    title: &str,
    app_name: &str,
) -> Result<Session<'m>, String> {
    let opt = Options { low_cpu: s.low_cpu, ..Options::default() };
    let mut sess = Session::new(models, lang, opt)?;
    if s.context_aware {
        let mut owned: Vec<(String, f32)> = Vec::new();
        let ctx_text = format!("{} — {}", title.trim(), app_name.trim());
        if !title.trim().is_empty() || !app_name.trim().is_empty() {
            owned.push((ctx_text, 1.0));
        }
        let phrases: Vec<String> = dict
            .iter()
            .filter(|d| d.enabled && !d.phrase.trim().is_empty())
            .map(|d| d.phrase.clone())
            .collect();
        if !phrases.is_empty() {
            owned.push((phrases.join(", "), 0.9));
        }
        if !owned.is_empty() {
            let refs: Vec<(&str, f32)> = owned.iter().map(|(t, w)| (t.as_str(), *w)).collect();
            sess.set_context(&refs, 0.0);
        }
    }
    Ok(sess)
}

fn apply_ev(ev: Event, committed: &mut Vec<Word>, open: &mut Vec<Word>, tail: &mut Vec<Word>) {
    match ev {
        Event::Commit(w) => {
            committed.extend(w);
            open.clear();
            tail.clear();
        }
        Event::Replace(w) => {
            *committed = w;
            open.clear();
            tail.clear();
        }
        Event::Partial { open: o, tail: t } => {
            *open = o;
            *tail = t;
        }
        Event::Eou { .. } => {}
    }
}

fn join_seq(committed: &[Word], open: &[Word], tail: &[Word]) -> String {
    let mut out = String::new();
    let mut first = true;
    for group in [committed, open, tail] {
        for w in group {
            if !first && !w.join {
                out.push(' ');
            }
            out.push_str(&w.text);
            first = false;
        }
    }
    out
}

fn fail(app: &AppHandle, message: String) -> SessionEnd {
    crate::log_line(&format!("session error: {message}"));
    let _ = app.emit("overlay-state", json!({"state": "error", "message": message}));
    SessionEnd::Error
}

fn session_run(
    app: &AppHandle,
    models: &Models,
    mut lid_model: Option<&mut lid::Model>,
    rx: &Receiver<EngineCmd>,
) -> SessionEnd {
    let state = app.state::<AppState>();
    let settings = state.settings.lock().clone();
    let dict = state.store.list_dictionary();
    let snippets = state.store.list_snippets();
    let (app_name, title) = insert::foreground_info();

    position_overlay(app);
    if let Some(w) = app.get_webview_window("overlay") {
        let _ = w.show();
    }
    let hotkey_keys = settings.hotkey_keys();
    let _ = app.emit(
        "overlay-state",
        json!({"state": "listening", "app": app_name, "hotkey": hotkey_keys}),
    );
    if settings.sounds {
        crate::beep();
    }

    let mut buffer: Vec<f32> = Vec::with_capacity(16000 * 20);
    let mut session: Option<Session<'_>> = None;
    let mut lang = String::new();
    let mut committed: Vec<Word> = Vec::new();
    let mut open: Vec<Word> = Vec::new();
    let mut tail: Vec<Word> = Vec::new();

    // Choose the language: fixed right away, or auto (tinylid) after the first second of audio.
    if settings.language != "auto" {
        match make_session(models, &settings.language, &settings, &dict, &title, &app_name) {
            Ok(s) => {
                lang = settings.language.clone();
                session = Some(s);
            }
            Err(e) => return fail(app, format!("language {}: {e}", settings.language)),
        }
    } else if lid_model.is_none() {
        match make_session(models, "en", &settings, &dict, &title, &app_name) {
            Ok(s) => {
                lang = "en".into();
                session = Some(s);
            }
            Err(e) => return fail(app, e),
        }
    }
    if !lang.is_empty() {
        let _ = app.emit("overlay-state", json!({"state": "listening", "app": app_name, "lang": lang, "hotkey": hotkey_keys}));
    }

    // Start microphone capture.
    let Some(tx) = tx_clone() else {
        return fail(app, "engine channel unavailable".into());
    };
    let mut recorder = match start_capture(tx) {
        Ok(s) => Some(s),
        Err(e) => return fail(app, format!("microphone: {e}")),
    };

    let mut last_lid_try = Instant::now() - Duration::from_secs(1);
    let mut last_level_emit = Instant::now() - Duration::from_secs(1);
    let mut cancelled = false;

    loop {
        match rx.recv() {
            Ok(EngineCmd::Audio { samples, level }) => {
                buffer.extend_from_slice(&samples);
                if last_level_emit.elapsed() >= Duration::from_millis(45) {
                    last_level_emit = Instant::now();
                    let _ = app.emit("overlay-level", json!({"level": level}));
                }

                if session.is_none() && settings.language == "auto" && lid_model.is_some() {
                    if buffer.len() >= 16000 && last_lid_try.elapsed() >= Duration::from_millis(450) {
                        last_lid_try = Instant::now();
                        let chosen = lid_model
                            .as_deref_mut()
                            .and_then(|lm| lm.detect(&buffer, &["en", "ru", "uk"]));
                        if let Some((l, p)) = chosen {
                            if p >= 0.5 {
                                let lc = if l == "ru" || l == "uk" { l } else { "en".to_string() };
                                match make_session(models, &lc, &settings, &dict, &title, &app_name) {
                                    Ok(mut sess) => {
                                        for ev in sess.push(&buffer) {
                                            apply_ev(ev, &mut committed, &mut open, &mut tail);
                                        }
                                        lang = lc;
                                        session = Some(sess);
                                        let _ = app.emit(
                                            "overlay-state",
                                            json!({"state": "listening", "app": app_name, "lang": lang, "hotkey": hotkey_keys}),
                                        );
                                        let text = join_seq(&committed, &open, &tail);
                                        if !text.is_empty() {
                                            let _ = app.emit("overlay-text", json!({"text": text}));
                                        }
                                    }
                                    Err(e) => return fail(app, e),
                                }
                            }
                        }
                    }
                }

                if let Some(sess) = session.as_mut() {
                    let evs = sess.push(&samples);
                    if !evs.is_empty() {
                        for ev in evs {
                            apply_ev(ev, &mut committed, &mut open, &mut tail);
                        }
                        let text = join_seq(&committed, &open, &tail);
                        let _ = app.emit("overlay-text", json!({"text": text}));
                    }
                }
            }
            Ok(EngineCmd::PttUp) => break,
            Ok(EngineCmd::Cancel) => {
                cancelled = true;
                break;
            }
            Ok(EngineCmd::PttDown) => {}
            Ok(EngineCmd::SettingsChanged) => {}
            Err(_) => {
                cancelled = true;
                break;
            }
        }
    }

    // Stop the microphone.
    drop(recorder.take());
    let t_up = Instant::now();

    if cancelled {
        return SessionEnd::Cancelled;
    }

    let _ = app.emit("overlay-state", json!({"state": "transcribing"}));

    // If auto-detect never fired, give it one last try before finishing.
    if session.is_none() {
        if buffer.is_empty() {
            return SessionEnd::Empty;
        }
        let mut chosen: Option<String> = None;
        if let Some(lm) = lid_model.as_deref_mut() {
            if let Some((l, p)) = lm.detect(&buffer, &["en", "ru", "uk"]) {
                if p >= 0.4 {
                    chosen = Some(l);
                }
            }
        }
        let lc = chosen.unwrap_or_else(|| "en".into());
        let lc = if lc == "ru" || lc == "uk" { lc } else { "en".to_string() };
        match make_session(models, &lc, &settings, &dict, &title, &app_name) {
            Ok(mut sess) => {
                for ev in sess.push(&buffer) {
                    apply_ev(ev, &mut committed, &mut open, &mut tail);
                }
                lang = lc;
                session = Some(sess);
            }
            Err(e) => return fail(app, e),
        }
    }

    if let Some(mut sess) = session.take() {
        let evs = sess.finish();
        for ev in evs {
            apply_ev(ev, &mut committed, &mut open, &mut tail);
        }
    }
    let raw = join_seq(&committed, &open, &tail).trim().to_string();
    if raw.is_empty() {
        return SessionEnd::Empty;
    }

    let final_text = post_process(&raw, &settings, &dict, &snippets);
    let _ = app.emit("overlay-state", json!({"state": "inserting", "text": final_text}));

    let mut insert_err: Option<String> = None;
    if final_text.trim().is_empty() {
        // nothing to insert
    } else if settings.insert_method == "type" {
        if let Err(e) = insert::type_text(&final_text) {
            insert_err = Some(e);
        }
    } else if let Err(e) = insert::paste_text(&final_text, settings.restore_clipboard) {
        insert_err = Some(e);
    }
    let ms = t_up.elapsed().as_millis() as i64;

    // Persist audio + history.
    let ts = now_ms();
    let duration_ms = (buffer.len() / 16) as i64;
    let mut audio_file: Option<String> = None;
    if settings.save_audio && !buffer.is_empty() {
        let name = format!("{ts}.wav");
        let path = state.paths.audio_dir.join(&name);
        if save_wav(&path, &buffer).is_ok() {
            audio_file = Some(name);
        }
    }
    let words = final_text.split_whitespace().count() as i64;
    let _ = state.store.add_history(
        ts,
        &app_name,
        &title,
        &raw,
        &final_text,
        &lang,
        &settings.style,
        ms,
        duration_ms,
        words,
        audio_file.as_deref(),
    );
    let _ = app.emit("history-changed", json!({}));

    if let Some(e) = insert_err {
        return fail(app, format!("insert failed: {e}"));
    }

    let _ = app.emit(
        "overlay-state",
        json!({"state": "done", "text": final_text, "ms": ms, "app": app_name, "lang": lang}),
    );
    SessionEnd::Done
}

// ---------------------------------------------------------------------------
// audio capture
// ---------------------------------------------------------------------------

fn start_capture(tx: Sender<EngineCmd>) -> Result<cpal::Stream, String> {
    use cpal::traits::{HostTrait, StreamTrait};
    let host = cpal::default_host();
    let device = host.default_input_device().ok_or_else(|| "no input device".to_string())?;
    let cfg = device.default_input_config().map_err(|e| e.to_string())?;
    let sr = cfg.sample_rate();
    let ch = cfg.channels() as usize;
    let stream_cfg: cpal::StreamConfig = cfg.clone().into();
    let err_fn = |e: cpal::Error| crate::log_line(&format!("audio stream error: {e}"));
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => build_input::<f32>(&device, stream_cfg, sr, ch, tx, err_fn)?,
        cpal::SampleFormat::I16 => build_input::<i16>(&device, stream_cfg, sr, ch, tx, err_fn)?,
        cpal::SampleFormat::U16 => build_input::<u16>(&device, stream_cfg, sr, ch, tx, err_fn)?,
        cpal::SampleFormat::I32 => build_input::<i32>(&device, stream_cfg, sr, ch, tx, err_fn)?,
        cpal::SampleFormat::F64 => build_input::<f64>(&device, stream_cfg, sr, ch, tx, err_fn)?,
        other => return Err(format!("unsupported sample format {other:?}")),
    };
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

trait ToF32 {
    fn to_f32(&self) -> f32;
}
impl ToF32 for f32 {
    fn to_f32(&self) -> f32 {
        *self
    }
}
impl ToF32 for f64 {
    fn to_f32(&self) -> f32 {
        *self as f32
    }
}
impl ToF32 for i16 {
    fn to_f32(&self) -> f32 {
        *self as f32 / 32768.0
    }
}
impl ToF32 for u16 {
    fn to_f32(&self) -> f32 {
        (*self as f32 - 32768.0) / 32768.0
    }
}
impl ToF32 for i32 {
    fn to_f32(&self) -> f32 {
        *self as f32 / 2147483648.0
    }
}

fn build_input<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    sr: u32,
    ch: usize,
    tx: Sender<EngineCmd>,
    err_fn: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + ToF32,
{
    let block = ((sr as usize) / 5).max(800); // ~200 ms of mono audio
    let mut pending: Vec<f32> = Vec::with_capacity(block * 2);
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                for frame in data.chunks(ch) {
                    let mut acc = 0.0f32;
                    for s in frame {
                        acc += s.to_f32();
                    }
                    pending.push(acc / ch as f32);
                }
                while pending.len() >= block {
                    let blk: Vec<f32> = pending.drain(..block).collect();
                    let out = lid::resample(&blk, sr, 16000);
                    if out.is_empty() {
                        continue;
                    }
                    let rms = (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt();
                    let level = (rms * 4.0).min(1.0).sqrt();
                    let _ = tx.send(EngineCmd::Audio { samples: out, level });
                }
            },
            err_fn,
            None,
        )
        .map_err(|e| e.to_string())
}

fn save_wav(path: &Path, samples: &[f32]) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        w.write_sample(v).map_err(|e| e.to_string())?;
    }
    w.finalize().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// post-processing
// ---------------------------------------------------------------------------

fn post_process(raw: &str, settings: &Settings, dict: &[DictEntry], snippets: &[SnippetEntry]) -> String {
    let mut t = raw.trim().to_string();
    // Snippets: spoken trigger -> expansion (whole-word, case-insensitive).
    for sn in snippets.iter().filter(|s| s.enabled && !s.trigger.trim().is_empty() && !s.expansion.trim().is_empty()) {
        t = replace_phrase_ci(&t, sn.trigger.trim(), sn.expansion.trim());
    }
    // Dictionary replacements (the phrases themselves already bias the recognizer).
    for d in dict.iter().filter(|d| d.enabled && !d.phrase.trim().is_empty() && !d.replacement.trim().is_empty()) {
        t = replace_phrase_ci(&t, d.phrase.trim(), d.replacement.trim());
    }
    t = apply_style(&t, &settings.style);
    if settings.cleanup_enabled {
        if let Some(c) = llm_cleanup(&t, settings) {
            t = c;
        }
    }
    t.trim().to_string()
}

fn prev_is_alnum(text: &str, pos: usize) -> bool {
    text[..pos].chars().next_back().map(|c| c.is_alphanumeric()).unwrap_or(false)
}

fn next_is_alnum(text: &str, pos: usize) -> bool {
    text[pos..].chars().next().map(|c| c.is_alphanumeric()).unwrap_or(false)
}

/// Case-insensitive whole-word (or whole-phrase) replacement.
pub fn replace_phrase_ci(text: &str, needle: &str, repl: &str) -> String {
    let needle = needle.trim();
    if needle.is_empty() {
        return text.to_string();
    }
    let lower_text = text.to_lowercase();
    let lower_needle = needle.to_lowercase();
    let mut out = String::with_capacity(text.len() + 16);
    let mut idx = 0usize;
    while idx < text.len() {
        let Some(rel) = lower_text[idx..].find(&lower_needle) else { break };
        let pos = idx + rel;
        let end = pos + lower_needle.len();
        if !prev_is_alnum(text, pos) && !next_is_alnum(text, end) {
            out.push_str(&text[idx..pos]);
            out.push_str(repl);
            idx = end;
        } else {
            let Some(c) = text[pos..].chars().next() else { break };
            out.push_str(&text[idx..pos + c.len_utf8()]);
            idx = pos + c.len_utf8();
        }
    }
    out.push_str(&text[idx..]);
    out
}

fn apply_style(text: &str, style: &str) -> String {
    match style {
        "casual" => drop_final_periods(text),
        "very_casual" => lowercase_sentences(&drop_final_periods(text)),
        _ => text.to_string(),
    }
}

/// Drop the period that ends each line/paragraph ("less punctuation").
fn drop_final_periods(text: &str) -> String {
    let mut out = String::new();
    let mut current = String::new();
    let flush = |cur: &mut String, out: &mut String| {
        let trimmed = cur.trim_end();
        if let Some(stripped) = trimmed.strip_suffix('.') {
            out.push_str(stripped);
        } else {
            out.push_str(trimmed);
        }
        cur.clear();
    };
    for ch in text.chars() {
        if ch == '\n' {
            flush(&mut current, &mut out);
            out.push('\n');
        } else {
            current.push(ch);
        }
    }
    flush(&mut current, &mut out);
    out
}

fn lowercase_sentences(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut start = true;
    for ch in text.chars() {
        if ch.is_alphabetic() && start {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            start = false;
        } else {
            out.push(ch);
            if matches!(ch, '.' | '!' | '?' | '\n') {
                start = true;
            } else if !ch.is_whitespace() {
                start = false;
            }
        }
    }
    out
}

fn style_instruction(style: &str) -> &'static str {
    match style {
        "casual" => "Casual: keep capitalization and punctuation light.",
        "very_casual" => "Very casual: lowercase sentence starts, minimal punctuation.",
        _ => "Formal: full capitalization and punctuation.",
    }
}

fn llm_cleanup(text: &str, s: &Settings) -> Option<String> {
    let base = s.cleanup_base_url.trim().trim_end_matches('/');
    let model = s.cleanup_model.trim();
    if base.is_empty() || model.is_empty() || text.trim().is_empty() {
        return None;
    }
    let url = format!("{base}/chat/completions");
    let prompt = format!("{} {}", s.cleanup_prompt.trim(), style_instruction(&s.style));
    let body = json!({
        "model": model,
        "temperature": 0.15,
        "messages": [
            {"role": "system", "content": prompt},
            {"role": "user", "content": text}
        ]
    });
    let mut req = ureq::post(&url)
        .timeout(Duration::from_secs(14))
        .set("Content-Type", "application/json");
    if !s.cleanup_api_key.trim().is_empty() {
        req = req.set("Authorization", &format!("Bearer {}", s.cleanup_api_key.trim()));
    }
    let resp: serde_json::Value = req.send_json(body).ok()?.into_json().ok()?;
    let out = resp["choices"][0]["message"]["content"].as_str()?.trim().to_string();
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

#[derive(Serialize)]
pub struct _Unused;
