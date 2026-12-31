use crate::insert;
use cpal::traits::DeviceTrait;
use crate::settings::Settings;
use crate::store::{now_ms, DictEntry, SnippetEntry};
use crate::AppState;
use serde::Serialize;
use serde_json::json;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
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
    /// Dev: run a WAV file through the live session pipeline as if the mic had captured it.
    RunWav { path: String },
    /// Close button on the overlay: cancel the session if one is running, hide the pill.
    Dismiss,
}

static VIRTUAL_MIC: AtomicBool = AtomicBool::new(false);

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

#[derive(Clone, Copy, PartialEq, Debug)]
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
                    crate::log_line("engine: session start");
                    let end = guarded_session(&app, m, lid_model.as_mut(), |m, lid| {
                        session_run(&app, m, lid, &rx)
                    });
                    crate::log_line(&format!("engine: session end {end:?}"));
                    hide_at = match schedule_hide(end) {
                        Some(t) => Some(t),
                        None => {
                            hide_overlay(&app);
                            None
                        }
                    };
                }
            }
            EngineCmd::RunWav { path } => {
                hide_at = None;
                if let Some(m) = models.as_ref() {
                    crate::log_line(&format!("engine: dev wav run {path}"));
                    let end = guarded_session(&app, m, lid_model.as_mut(), |m, lid| {
                        run_wav_session(&app, m, lid, &path, &rx)
                    });
                    crate::log_line(&format!("engine: session end {end:?}"));
                    hide_at = match schedule_hide(end) {
                        Some(t) => Some(t),
                        None => {
                            hide_overlay(&app);
                            None
                        }
                    };
                }
            }
            EngineCmd::Dismiss => {
                hide_at = None;
                hide_overlay(&app);
            }
            _ => {}
        }
    }
}

/// Run one session behind `catch_unwind`: a panic must not kill the engine thread, which owns the
/// loaded models and the only receiver on the command channel. Without this guard a single panic
/// leaves the app running (tray, hub) while every later push-to-talk is silently dropped.
fn guarded_session(
    app: &AppHandle,
    models: &Models,
    lid_model: Option<&mut lid::Model>,
    run: impl FnOnce(&Models, Option<&mut lid::Model>) -> SessionEnd,
) -> SessionEnd {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(models, lid_model))) {
        Ok(end) => end,
        Err(payload) => {
            let msg = panic_message(&*payload);
            crate::log_line(&format!("engine: session panicked: {msg}"));
            fail(app, format!("internal error: {msg}"))
        }
    }
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_string()
    }
}

fn schedule_hide(end: SessionEnd) -> Option<Instant> {
    match end {
        SessionEnd::Done => Some(Instant::now() + Duration::from_millis(950)),
        SessionEnd::Error => Some(Instant::now() + Duration::from_millis(2200)),
        SessionEnd::Cancelled | SessionEnd::Empty => None,
    }
}

/// Dev helper: spawn a feeder thread that pushes a WAV through the engine as if it were mic audio,
/// then run the normal session pipeline with the real microphone disabled.
fn run_wav_session(
    app: &AppHandle,
    models: &Models,
    lid_model: Option<&mut lid::Model>,
    path: &str,
    rx: &Receiver<EngineCmd>,
) -> SessionEnd {
    let mut reader = match hound::WavReader::open(path) {
        Ok(r) => r,
        Err(e) => return fail(app, format!("dev wav: {e}")),
    };
    let spec = reader.spec();
    let ch = spec.channels as usize;
    let mut mono: Vec<f32> = Vec::new();
    match spec.sample_format {
        hound::SampleFormat::Float => {
            for (i, s) in reader.samples::<f32>().enumerate() {
                if i % ch == 0 {
                    if let Ok(v) = s {
                        mono.push(v);
                    }
                }
            }
        }
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            for (i, s) in reader.samples::<i32>().enumerate() {
                if i % ch == 0 {
                    if let Ok(v) = s {
                        mono.push(v as f32 * scale);
                    }
                }
            }
        }
    }
    let pcm = if spec.sample_rate != 16000 { lid::resample(&mono, spec.sample_rate, 16000) } else { mono };
    if pcm.is_empty() {
        return fail(app, "dev wav: empty".into());
    }
    let Some(tx) = tx_clone() else {
        return SessionEnd::Empty;
    };
    VIRTUAL_MIC.store(true, Ordering::SeqCst);
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let stop_feeder = stop.clone();
    let feeder = std::thread::spawn(move || {
        let _ = tx.send(EngineCmd::Audio { samples: Vec::new(), level: 0.0 });
        let _ = tx.send(EngineCmd::PttDown);
        for chunk in pcm.chunks(1600) {
            if stop_feeder.load(Ordering::SeqCst) {
                return;
            }
            let rms = (chunk.iter().map(|v| v * v).sum::<f32>() / chunk.len() as f32).sqrt();
            let level = (rms * 4.0).min(1.0).sqrt();
            let _ = tx.send(EngineCmd::Audio { samples: chunk.to_vec(), level });
            std::thread::sleep(Duration::from_millis(85));
        }
        std::thread::sleep(Duration::from_millis(500));
        if !stop_feeder.load(Ordering::SeqCst) {
            let _ = tx.send(EngineCmd::PttUp);
        }
    });
    let end = session_run(app, models, lid_model, rx);
    stop.store(true, Ordering::SeqCst);
    let _ = feeder.join();
    VIRTUAL_MIC.store(false, Ordering::SeqCst);
    end
}

fn hide_overlay(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("overlay") {
        let _ = w.hide();
    }
    insert::hide_window("Murmur Overlay");
    let _ = app.emit("overlay-state", json!({"state": "idle"}));
}

pub(crate) fn overlay_dims(size: &str) -> (f64, f64) {
    if size == "large" {
        (860.0, 172.0)
    } else {
        (660.0, 130.0)
    }
}

pub(crate) fn position_overlay(app: &AppHandle) {
    let size = app.state::<AppState>().settings.lock().overlay_size.clone();
    position_overlay_for(app, &size);
}

pub(crate) fn position_overlay_for(app: &AppHandle, size: &str) {
    let Some(win) = app.get_webview_window("overlay") else { return };
    let (w, h) = overlay_dims(size);
    let _ = win.set_size(tauri::LogicalSize::new(w, h));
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
        let sf = m.scale_factor();
        let x = mp.x as f64 + (ms.width as f64 - w * sf) / 2.0;
        let y = mp.y as f64 + ms.height as f64 - h * sf - 60.0 * sf;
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
        // Feed the dictionary as raw sources and let tinyasr auto-extract the rare / OOV words; common
        // single-token words are skipped. A score of 2.0 keeps normal words safe: forcing all 64 imported
        // entries as hotwords at 3.0 turned "I meant Paul" into "Hermes Paul" and "3 PM" into "30 PM"
        // in a measured take. Auto-extraction at 2.0 got both right.
        let phrases: Vec<&str> = dict
            .iter()
            .filter(|d| d.enabled && !d.phrase.trim().is_empty())
            .map(|d| d.phrase.trim())
            .take(64)
            .collect();
        if !phrases.is_empty() {
            let sources: Vec<(&str, f32)> = phrases.iter().map(|p| (*p, 1.0)).collect();
            sess.set_context(&sources, 2.0);
        } else {
            // No dictionary yet: fall back to auto-extracted rare words from the focused window.
            let ctx_text = format!("{} - {}", title.trim(), app_name.trim());
            if !title.trim().is_empty() || !app_name.trim().is_empty() {
                sess.set_context(&[(&ctx_text, 1.0)], 2.0);
            }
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
    let size = app.state::<AppState>().settings.lock().overlay_size.clone();
    let _ = app.emit("overlay-state", json!({"state": "error", "message": message, "size": size}));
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
    let style = settings.style_for(&app_name, &title);

    let prev_hwnd = insert::foreground_hwnd();
    position_overlay(app);
    // Show without activation: Tauri's show() activates the overlay even with WS_EX_NOACTIVATE.
    let shown = insert::show_window_no_activate("Murmur Overlay");
    if !shown {
        if let Some(w) = app.get_webview_window("overlay") {
            let _ = w.show();
        }
    }
    insert::restore_foreground(prev_hwnd);
    crate::log_line(&format!("overlay shown={shown} fg={:?}", insert::foreground_info()));
    let hotkey_keys = settings.hotkey_keys();
    let overlay_size = settings.overlay_size.clone();
    let _ = app.emit(
        "overlay-state",
        json!({"state": "listening", "app": app_name, "hotkey": hotkey_keys, "size": overlay_size}),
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

    // Choose the language: fixed right away, or auto (tinylid) after the first two seconds of audio.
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
        let _ = app.emit("overlay-state", json!({"state": "listening", "app": app_name, "lang": lang, "hotkey": hotkey_keys, "size": overlay_size}));
    }

    // Start microphone capture (skipped for the dev WAV feeder).
    let mut recorder: Option<cpal::Stream> = None;
    if !VIRTUAL_MIC.load(Ordering::SeqCst) {
        let Some(tx) = tx_clone() else {
            return fail(app, "engine channel unavailable".into());
        };
        match start_capture(tx) {
            Ok(s) => recorder = Some(s),
            Err(e) => return fail(app, format!("microphone: {e}")),
        }
    }

    let mut last_lid_try = Instant::now();
    let mut last_level_emit = Instant::now();
    let mut cancelled = false;
    let mut chunks: usize = 0;
    let mut peak: f32 = 0.0;

    loop {
        match rx.recv() {
            Ok(EngineCmd::Audio { samples, level }) => {
                chunks += 1;
                if level > peak { peak = level; }
                buffer.extend_from_slice(&samples);
                // A session created by the LID gate below is seeded with `buffer`, which already
                // contains this chunk; remember that so the chunk is not pushed a second time.
                let mut pushed_current = false;
                if last_level_emit.elapsed() >= Duration::from_millis(45) {
                    last_level_emit = Instant::now();
                    let _ = app.emit("overlay-level", json!({"level": level}));
                }

                if session.is_none() && settings.language == "auto" && lid_model.is_some() {
                    // The check starts at 2 s: short clips are unreliable (one English take was called uk at 1 s
                    // with p=0.67 and en from 2 s on). The 4 s top-1 fallback below still starts slow English takes.
                    if buffer.len() >= 16000 * 2 && last_lid_try.elapsed() >= Duration::from_millis(450) {
                        last_lid_try = Instant::now();
                        let chosen = lid_model
                            .as_deref_mut()
                            .and_then(|lm| lm.detect(&buffer, &["en", "ru", "uk"]));
                        // LID confidence on real mic audio can stay low for a long time (measured: p=0.03 at 3 s,
                        // 0.19 at 20 s for plain English). Waiting for p>=0.5 meant the streaming session never
                        // started and the whole recording was pushed at release; a 60 s dictation then took 18 s
                        // to appear. Accept the top-1 language once 4 s of audio exist (or p is confident earlier).
                        let long_enough = buffer.len() >= 16000 * 4;
                        let pick: Option<String> = match chosen {
                            Some((l, p)) if p >= 0.5 => Some(l),
                            Some((l, _)) if long_enough => Some(l),
                            None if long_enough => Some("en".to_string()),
                            _ => None,
                        };
                        {
                            if let Some(l) = pick {
                                let lc = if l == "ru" || l == "uk" { l } else { "en".to_string() };
                                match make_session(models, &lc, &settings, &dict, &title, &app_name) {
                                    Ok(mut sess) => {
                                        for ev in sess.push(&buffer) {
                                            apply_ev(ev, &mut committed, &mut open, &mut tail);
                                        }
                                        lang = lc;
                                        session = Some(sess);
                                        pushed_current = true;
                                        let _ = app.emit(
                                            "overlay-state",
                                            json!({"state": "listening", "app": app_name, "lang": lang, "hotkey": hotkey_keys, "size": overlay_size}),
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

                if !pushed_current {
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
            }
            Ok(EngineCmd::PttUp) => break,
            Ok(EngineCmd::Cancel) | Ok(EngineCmd::Dismiss) => {
                cancelled = true;
                break;
            }
            Ok(EngineCmd::PttDown) => {}
            Ok(EngineCmd::SettingsChanged) => {}
            Ok(EngineCmd::RunWav { .. }) => {}
            Err(_) => {
                cancelled = true;
                break;
            }
        }
    }

    // Stop the microphone.
    drop(recorder.take());
    let t_up = Instant::now();
    crate::log_line(&format!("capture: chunks={chunks} peak={peak:.3} samples={} ({} ms), lang={lang:?}", buffer.len(), buffer.len() / 16));

    if cancelled {
        return SessionEnd::Cancelled;
    }

    let _ = app.emit("overlay-state", json!({"state": "transcribing", "size": overlay_size}));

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

    let rules_text = post_process(&raw, &settings, &dict, &snippets, &style);
    // Optional AI cleanup runs on a worker thread. The engine thread keeps draining commands while
    // it waits (Esc / overlay close cancel immediately, a new PTT press is remembered) and gives up
    // at CLEANUP_DEADLINE, inserting the local text unchanged.
    let mut pending_ptt = false;
    let mut final_text = rules_text.clone();
    let mut cleanup_applied = false;
    if settings.cleanup_enabled {
        match cleanup_with_wait(&rules_text, &settings, &style, rx, &mut pending_ptt) {
            Ok(Some(c)) => {
                let c = c.trim().to_string();
                if !c.is_empty() {
                    final_text = c;
                    cleanup_applied = true;
                }
            }
            Ok(None) => {}
            Err(()) => return SessionEnd::Cancelled,
        }
    }
    let _ = app.emit("overlay-state", json!({"state": "inserting", "text": final_text, "size": overlay_size}));

    let mut insert_err: Option<String> = None;
    crate::log_line(&format!("insert: method={} chars={}", settings.insert_method, final_text.len()));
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
    // Auto-learn only pairs introduced by the AI cleanup pass (rules_text -> cleaned text), never
    // deterministic snippet/dictionary/style edits, and never when cleanup did not run or failed.
    if settings.auto_learn && cleanup_applied {
        let pairs = learn_pairs(&rules_text, &final_text);
        if !pairs.is_empty() {
            let added = state.store.auto_learn(&pairs);
            for a in &added {
                crate::log_line(&format!("autolearn: dictionary += {a}"));
            }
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
        &style,
        ms,
        duration_ms,
        words,
        audio_file.as_deref(),
    );
    let _ = app.emit("history-changed", json!({}));

    if let Some(e) = insert_err {
        if pending_ptt {
            send_cmd(EngineCmd::PttDown);
        }
        return fail(app, format!("insert failed: {e}"));
    }

    let _ = app.emit(
        "overlay-state",
        json!({"state": "done", "text": final_text, "ms": ms, "app": app_name, "lang": lang, "size": overlay_size}),
    );
    // A push-to-talk press that arrived while the cleanup request was in flight starts now.
    if pending_ptt {
        send_cmd(EngineCmd::PttDown);
    }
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
    crate::log_line(&format!(
        "audio input: {} fmt={:?} {}Hz {}ch",
        device,
        cfg.sample_format(),
        cfg.sample_rate(),
        cfg.channels()
    ));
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

fn post_process(raw: &str, settings: &Settings, dict: &[DictEntry], snippets: &[SnippetEntry], style: &str) -> String {
    let mut t = if settings.voice_commands {
        apply_voice_formatting(raw.trim())
    } else {
        raw.trim().to_string()
    };
    if settings.resolve_corrections {
        t = resolve_self_corrections(&t);
    }
    t = apply_list_formatting(&t);
    // Snippets: spoken trigger -> expansion (whole-word, case-insensitive).
    for sn in snippets.iter().filter(|s| s.enabled && !s.trigger.trim().is_empty() && !s.expansion.trim().is_empty()) {
        t = replace_phrase_ci(&t, sn.trigger.trim(), sn.expansion.trim());
    }
    // Dictionary replacements (the phrases themselves already bias the recognizer).
    for d in dict.iter().filter(|d| d.enabled && !d.phrase.trim().is_empty() && !d.replacement.trim().is_empty()) {
        t = replace_phrase_ci(&t, d.phrase.trim(), d.replacement.trim());
    }
    t = apply_style(&t, style);
    t.trim().to_string()
}

/// Lowercase `text` and keep a map from every byte of the folded string back to the original
/// byte offset of the character it came from (`map.len() == folded.len() + 1`, last entry =
/// text.len()). Lowercasing can change a character's byte length (e.g. `İ` -> `i` + combining
/// dot, `ẞ` -> `ß`), so offsets found in the folded string must never slice the original directly.
fn fold_with_map(text: &str) -> (String, Vec<usize>) {
    let mut folded = String::with_capacity(text.len());
    let mut map: Vec<usize> = Vec::with_capacity(text.len() + 1);
    for (i, ch) in text.char_indices() {
        folded.extend(ch.to_lowercase());
        map.resize(folded.len(), i);
    }
    map.push(text.len());
    (folded, map)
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
    let needle_folded = needle.to_lowercase();
    if needle_folded.is_empty() {
        return text.to_string();
    }
    let (folded, map) = fold_with_map(text);
    let mut out = String::with_capacity(text.len() + 16);
    // `fidx` indexes the folded string, `idx` the original; map[fidx] == idx at char boundaries.
    let (mut fidx, mut idx) = (0usize, 0usize);
    while fidx < folded.len() {
        let Some(rel) = folded[fidx..].find(&needle_folded) else { break };
        let fpos = fidx + rel;
        let fend = fpos + needle_folded.len();
        let (pos, end) = (map[fpos], map[fend]);
        if !prev_is_alnum(text, pos) && !next_is_alnum(text, end) {
            out.push_str(&text[idx..pos]);
            out.push_str(repl);
            idx = end;
            fidx = fend;
        } else {
            // Not a whole-word match: skip past the original character the match starts in.
            let Some(c) = text[pos..].chars().next() else { break };
            let next = pos + c.len_utf8();
            let next_f = map.partition_point(|&m| m < next);
            out.push_str(&text[idx..next]);
            idx = next;
            fidx = next_f.max(fidx + 1);
        }
    }
    out.push_str(&text[idx..]);
    out
}

/// Spoken enumerations become a numbered list: "One, ... Two, ... Number three ..." ->
/// "1. ...\n2. ...\n3. ...". Deterministic, no LLM. Needs >= 2 markers in increasing order, each at a
/// sentence boundary, so ordinary prose ("I have one apple and two pears") is untouched.
fn apply_list_formatting(text: &str) -> String {
    const NUMBERS: [&str; 12] = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
    const ORDINALS: [&str; 10] = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth"];

    fn boundary_before(text: &str, pos: usize) -> bool {
        let trimmed = text[..pos].trim_end_matches(|c| c == ' ' || c == '\t');
        match trimmed.chars().next_back() {
            None => true,
            Some(c) => matches!(c, '.' | '!' | '?' | '\n'),
        }
    }

    // word tokens with byte offsets
    let mut toks: Vec<(usize, usize, String)> = Vec::new();
    let mut cur_start: Option<usize> = None;
    for (i, c) in text.char_indices() {
        if c.is_alphanumeric() || c == '\'' {
            if cur_start.is_none() {
                cur_start = Some(i);
            }
        } else if let Some(st) = cur_start.take() {
            toks.push((st, i, text[st..i].to_lowercase()));
        }
    }
    if let Some(st) = cur_start {
        toks.push((st, text.len(), text[st..].to_lowercase()));
    }

    struct Marker {
        start: usize,
        content_start: usize,
        value: u32,
    }
    let mut markers: Vec<Marker> = Vec::new();
    let mut ti = 0usize;
    while ti < toks.len() {
        let (ws, _we, ref w) = toks[ti];
        if !boundary_before(text, ws) {
            ti += 1;
            continue;
        }
        let (mut value, mut after_idx): (Option<u32>, usize) = (None, ti);
        if let Some(pos) = NUMBERS.iter().position(|n| n == w) {
            value = Some(pos as u32 + 1);
            after_idx = ti + 1;
        } else if let Some(pos) = ORDINALS.iter().position(|n| n == w) {
            value = Some(pos as u32 + 1);
            after_idx = ti + 1;
        } else if w == "number" && ti + 1 < toks.len() {
            let (_, _, ref nw) = toks[ti + 1];
            if let Some(pos) = NUMBERS.iter().position(|n| n == nw).or_else(|| ORDINALS.iter().position(|n| n == nw)) {
                value = Some(pos as u32 + 1);
                after_idx = ti + 2;
            }
        }
        let Some(val) = value else {
            ti += 1;
            continue;
        };
        let word_end = toks[after_idx - 1].1;
        // after the marker word: optional punctuation, optional "is", required boundary-ish
        let mut cs = word_end;
        let rest = &text[cs..];
        let mut consumed_punct = false;
        let mut consumed_is = false;
        loop {
            let trimmed = rest.trim_start_matches(|c| c == ' ' || c == '\t');
            let skipped = rest.len() - trimmed.len();
            let Some(c) = trimmed.chars().next() else { break };
            if !consumed_punct && matches!(c, ',' | ':' | '.' | ';' | '-') {
                consumed_punct = true;
                cs += skipped + c.len_utf8();
                // recompute rest by loop
                let rest2 = &text[cs..];
                let trimmed2 = rest2.trim_start_matches(|c| c == ' ' || c == '\t');
                let skipped2 = rest2.len() - trimmed2.len();
                // optional "is "
                if !consumed_is {
                    let l2 = trimmed2.to_lowercase();
                    if l2.starts_with("is ") {
                        consumed_is = true;
                        cs += skipped2 + 3;
                    }
                }
                break;
            }
            break;
        }
        // re-evaluate "is" even without punctuation: "Number three is ..."
        if !consumed_is {
            let rest = &text[cs..];
            let trimmed = rest.trim_start_matches(|c| c == ' ' || c == '\t');
            let skipped = rest.len() - trimmed.len();
            if trimmed.to_lowercase().starts_with("is ") {
                consumed_is = true;
                cs += skipped + 3;
            }
        }
        // must look like a real enumerator: punctuation or "number" or "is" consumed, or end of text
        let rest_after = text[cs..].trim_start_matches(|c| c == ' ' || c == '\t');
        let looks_like_marker = consumed_punct || consumed_is || after_idx > ti + 1 || rest_after.is_empty();
        if !looks_like_marker {
            ti += 1;
            continue;
        }
        markers.push(Marker { start: ws, content_start: cs, value: val });
        ti = after_idx;
    }

    // Keep the longest strictly-increasing run (>= 2 markers).
    let mut best: Vec<usize> = Vec::new();
    let mut run: Vec<usize> = Vec::new();
    for (i, mk) in markers.iter().enumerate() {
        if let Some(&last) = run.last() {
            if mk.value <= markers[last].value {
                if run.len() > best.len() {
                    best = run.clone();
                }
                run.clear();
            }
        }
        run.push(i);
    }
    if run.len() > best.len() {
        best = run;
    }
    if best.len() < 2 {
        return text.to_string();
    }

    let first = &markers[best[0]];
    let prefix = text[..first.start].trim_end();
    let mut out = String::new();
    if !prefix.is_empty() {
        out.push_str(prefix);
        out.push('\n');
    }
    for (k, &mi) in best.iter().enumerate() {
        let mk = &markers[mi];
        let end = best.get(k + 1).map(|&n| markers[n].start).unwrap_or(text.len());
        let item = text[mk.content_start..end].split_whitespace().collect::<Vec<_>>().join(" ");
        let mut item = item.trim().to_string();
        if item.is_empty() {
            continue;
        }
        // capitalize the first letter
        let mut chars = item.chars();
        if let Some(c0) = chars.next() {
            if c0.is_alphabetic() {
                let up: String = c0.to_uppercase().collect();
                item = format!("{up}{}", chars.as_str());
            }
        }
        out.push_str(&format!("{}. {}", k + 1, item));
        out.push('\n');
    }
    out.trim_end().to_string()
}

/// Spoken formatting commands, strict: the phrase must be its own sentence ("... done. New line. Next").
/// A plain mention inside a sentence ("use the new line now") is never touched. Off by default.
fn apply_voice_formatting(text: &str) -> String {
    let mut t = text.to_string();
    for (trigger, repl) in [("new paragraph", "\n\n"), ("line break", "\n"), ("new line", "\n"), ("next line", "\n")] {
        t = replace_cmd(&t, trigger, repl);
    }
    t
}

fn sentence_boundary_before(text: &str, pos: usize) -> bool {
    let trimmed = text[..pos].trim_end_matches(|c| c == ' ' || c == '\t');
    match trimmed.chars().next_back() {
        None => true,
        Some(c) => matches!(c, '.' | '!' | '?' | '\n'),
    }
}

fn sentence_boundary_after(text: &str, end: usize) -> bool {
    let mut chars = text[end..].chars().peekable();
    if let Some(&c) = chars.peek() {
        if matches!(c, '.' | ',' | '!' | '?' | ';' | ':') {
            chars.next();
        }
    }
    while let Some(&c) = chars.peek() {
        if c == ' ' || c == '\t' {
            chars.next();
        } else {
            break;
        }
    }
    match chars.next() {
        None => true,
        Some(c) => c == '\n' || c.is_uppercase(),
    }
}

fn replace_cmd(text: &str, trigger: &str, repl: &str) -> String {
    let needle = trigger.to_lowercase();
    if needle.is_empty() {
        return text.to_string();
    }
    let (folded, map) = fold_with_map(text);
    let mut out = String::with_capacity(text.len());
    let (mut fidx, mut idx) = (0usize, 0usize);
    while fidx < folded.len() {
        let Some(rel) = folded[fidx..].find(&needle) else { break };
        let fpos = fidx + rel;
        let fend = fpos + needle.len();
        let (pos, end) = (map[fpos], map[fend]);
        if !(sentence_boundary_before(text, pos) && sentence_boundary_after(text, end)) {
            let Some(c) = text[pos..].chars().next() else { break };
            let next = pos + c.len_utf8();
            let next_f = map.partition_point(|&m| m < next);
            out.push_str(&text[idx..next]);
            idx = next;
            fidx = next_f.max(fidx + 1);
            continue;
        }
        out.push_str(&text[idx..pos]);
        while out.ends_with(' ') || out.ends_with('\t') {
            out.pop();
        }
        let mut after = end;
        if let Some(c) = text[after..].chars().next() {
            if matches!(c, '.' | ',' | '!' | '?' | ';' | ':') {
                after += c.len_utf8();
            }
        }
        for c in text[after..].chars() {
            if c == ' ' || c == '\t' {
                after += c.len_utf8();
            } else {
                break;
            }
        }
        out.push_str(repl);
        idx = after;
        fidx = map.partition_point(|&m| m < after);
    }
    out.push_str(&text[idx..]);
    out
}

// ---------------------------------------------------------------------------
// offline spoken self-corrections (English, conservative)
// ---------------------------------------------------------------------------

const CORRECTION_MARKERS: &[&str] = &[
    "no", "nope", "wait", "sorry", "actually", "forget", "scratch", "never", "correction", "hold",
];
const LEAD_FILLERS: &[&str] = &["okay", "ok", "so", "and", "now", "well", "please", "just", "um", "uh", "hey"];
const IMPERATIVE_VERBS: &[&str] = &[
    "open", "close", "launch", "start", "stop", "play", "pause", "send", "delete", "remove", "call",
    "message", "search", "book", "buy", "turn", "show", "hide", "go", "click", "type", "create",
    "make", "set", "add", "check", "run", "copy", "paste", "move", "put", "find", "tell", "ask",
    "write", "read", "cancel", "clear", "save", "print", "download", "upload", "install", "uninstall",
    "enable", "disable", "restart", "schedule", "email", "text", "remind", "look", "give", "take",
    "bring", "get", "help", "use", "try", "do", "keep", "leave", "pick", "choose", "answer",
    "reply", "forward", "share", "summarize", "explain", "list", "fix", "update", "change", "edit",
    "rename",
];
const CONTENT_STOPWORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "so", "to", "of", "in", "on", "at", "for", "with",
    "from", "by", "as", "is", "are", "was", "were", "be", "been", "being", "it", "its", "this",
    "that", "these", "those", "i", "im", "me", "my", "you", "your", "yours", "we", "us", "our",
    "he", "she", "they", "them", "their", "his", "her", "do", "does", "did", "don", "t", "dont",
    "not", "no", "yes", "okay", "ok", "now", "then", "well", "hey", "please", "just", "very",
    "really", "can", "could", "would", "should", "will", "shall", "may", "might", "must", "have",
    "has", "had", "want", "wanted", "need", "needed", "like", "about", "into", "onto", "out",
    "up", "down", "over", "again", "also", "too", "some", "any", "all", "thing", "things",
    "something", "anything", "everything", "app", "apps", "application", "page", "site", "website",
    "tab", "window", "browser", "file", "folder", "program", "screen", "one", "ones", "first",
    "second", "next", "last", "right", "left", "here", "there", "what", "which", "who", "how",
    "when", "where", "why", "if", "let", "lets", "try", "trying", "go", "going", "forgot",
    "forget", "scratch", "sorry", "wait", "actually", "correction", "mean", "meant", "hold", "nope",
    "mind", "never", "wrong", "exactly", "instead", "maybe", "probably", "thats", "isnt",
];
const GENERIC_RETRACTIONS: &[&str] = &[
    "scratch that", "forget that", "forget it", "forget about that", "forget about it", "never mind",
    "nevermind", "never mind that", "never mind about that", "cancel that", "ignore that",
    "disregard that", "delete that", "take that back", "dont do that", "do not do that", "dont",
    "do not", "wait", "stop", "stop that", "thats wrong", "thats not what i meant", "thats not it",
    "not that", "my bad", "sorry my bad",
];

fn norm_words(s: &str) -> Vec<String> {
    let cleaned = s.to_lowercase().replace('\'', "").replace('\u{2019}', "");
    cleaned
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn has_phrase(words: &[String], phrase: &str) -> bool {
    let pat: Vec<&str> = phrase.split(' ').collect();
    if pat.is_empty() || pat.len() > words.len() {
        return false;
    }
    words.windows(pat.len()).any(|w| w.iter().zip(&pat).all(|(a, b)| a == b))
}

fn is_instruction(s: &str) -> bool {
    let words = norm_words(s);
    let mut i = 0;
    while i < words.len() && LEAD_FILLERS.contains(&words[i].as_str()) {
        i += 1;
    }
    if i < words.len() && IMPERATIVE_VERBS.contains(&words[i].as_str()) {
        return true;
    }
    let joined = format!(" {} ", words.join(" "));
    [" want you to ", " need you to ", " like you to ", " can you ", " could you ", " would you ", " will you ", " lets "]
        .iter()
        .any(|p| joined.contains(p))
}

fn starts_with_marker(words: &[String]) -> bool {
    let mut i = 0;
    while i < words.len() && LEAD_FILLERS.contains(&words[i].as_str()) {
        i += 1;
    }
    i < words.len() && CORRECTION_MARKERS.contains(&words[i].as_str())
}

fn has_retraction_phrase(words: &[String]) -> bool {
    [
        "dont", "do not", "forget", "never mind", "nevermind", "scratch", "cancel", "ignore",
        "disregard", "delete", "take that back", "stop",
    ]
    .iter()
    .any(|p| has_phrase(words, p))
}

fn is_generic_retraction(s: &str) -> bool {
    let words = norm_words(s);
    let mut i = 0;
    while i < words.len() && LEAD_FILLERS.contains(&words[i].as_str()) {
        i += 1;
    }
    let mut j = i;
    loop {
        let rest = words[j..]
            .iter()
            .filter(|w| w.as_str() != "please")
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        if rest.is_empty() || GENERIC_RETRACTIONS.contains(&rest.as_str()) {
            return true;
        }
        if j < words.len() && CORRECTION_MARKERS.contains(&words[j].as_str()) {
            j += 1;
            continue;
        }
        break;
    }
    false
}

fn content_tokens(words: &[String]) -> Vec<String> {
    words
        .iter()
        .filter(|w| w.len() > 1)
        .filter(|w| !CONTENT_STOPWORDS.contains(&w.as_str()) && !IMPERATIVE_VERBS.contains(&w.as_str()))
        .cloned()
        .collect()
}

/// Split text into (sentence, trailing whitespace) pairs. A sentence ends at . ! ? when followed
/// by whitespace or at a line break; closing quotes stay with the sentence.
fn split_sentences(text: &str) -> Vec<(String, String)> {
    fn flush(out: &mut Vec<(String, String)>, cur: &mut String, sep: String) {
        let trimmed = cur.trim();
        if !trimmed.is_empty() {
            out.push((trimmed.to_string(), sep));
        }
        cur.clear();
    }
    let mut out: Vec<(String, String)> = Vec::new();
    let mut cur = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\n' {
            flush(&mut out, &mut cur, String::new());
            let mut sep = String::from("\n");
            while let Some(&c) = chars.peek() {
                if c == '\n' {
                    sep.push(c);
                    chars.next();
                } else if c == ' ' || c == '\t' {
                    chars.next();
                } else {
                    break;
                }
            }
            if let Some(last) = out.last_mut() {
                last.1.push_str(&sep);
            }
            continue;
        }
        cur.push(ch);
        if matches!(ch, '.' | '!' | '?') {
            while let Some(&c) = chars.peek() {
                if matches!(c, '.' | '!' | '?' | '"' | '\'' | ')' | ']' | '\u{2019}' | '\u{201D}') {
                    cur.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            if chars.peek().map_or(true, |c| c.is_whitespace()) {
                let mut sep = String::new();
                while let Some(&c) = chars.peek() {
                    if c == ' ' || c == '\t' {
                        sep.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                flush(&mut out, &mut cur, sep);
            }
        }
    }
    flush(&mut out, &mut cur, String::new());
    out
}

/// Resolve explicit spoken retractions without an LLM. Conservative and English-only: it deletes
/// an earlier instruction only when a following sentence is a correction marker plus a retraction
/// phrase and refers back to the same content words, or is a generic "scratch that" style retraction.
/// Statements, unrelated negations and corrections that introduce new objects are left untouched.
fn resolve_self_corrections(text: &str) -> String {
    let pieces = split_sentences(text);
    let mut kept: Vec<(String, String)> = Vec::new();
    for (sentence, sep) in pieces {
        let prev = kept.last().filter(|(p, _)| is_instruction(p)).cloned();
        if let Some((prev_text, _)) = prev {
            let words = norm_words(&sentence);
            let marker = starts_with_marker(&words);
            let tokens = content_tokens(&words);
            let prev_tokens = content_tokens(&norm_words(&prev_text));
            let generic = is_generic_retraction(&sentence);
            let retract = marker && has_retraction_phrase(&words);
            let shares = tokens.iter().any(|t| prev_tokens.contains(t));
            let no_new = tokens.iter().all(|t| prev_tokens.contains(t));
            if generic || (retract && shares && no_new) {
                kept.pop();
                continue;
            }
        }
        kept.push((sentence, sep));
    }
    let mut out = String::new();
    for (s, sep) in kept {
        out.push_str(&s);
        out.push_str(&sep);
    }
    out.trim_end().to_string()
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

/// Candidate misheard -> corrected pairs for auto-learning: same-length word substitutions only
/// (1-3 words per side, no digits), which covers the typical ASR mistake without learning filler
/// removals or rewordings.
fn learn_pairs(raw: &str, final_text: &str) -> Vec<(String, String)> {
    let strip = |t: &str| t.trim().trim_matches(|c: char| !c.is_alphanumeric()).trim().to_string();
    let mut out: Vec<(String, String)> = Vec::new();
    for (old, new) in crate::derive_corrections(raw, final_text) {
        let (o, n) = (strip(&old), strip(&new));
        if n.is_empty() || o.chars().count() < 3 {
            continue;
        }
        let ow: Vec<&str> = o.split_whitespace().collect();
        let nw: Vec<&str> = n.split_whitespace().collect();
        if ow.len() != nw.len() || ow.len() > 3 {
            continue;
        }
        if o.to_lowercase() == n.to_lowercase() {
            continue;
        }
        if o.chars().any(|c| c.is_ascii_digit()) || n.chars().any(|c| c.is_ascii_digit()) {
            continue;
        }
        let pair = (o, n);
        if !out.contains(&pair) {
            out.push(pair);
        }
    }
    out
}

/// How long a dictation waits for the optional AI cleanup before inserting the local text anyway.
const CLEANUP_DEADLINE: Duration = Duration::from_secs(6);

/// Drain engine commands while waiting on cleanup. Returns true when the user cancelled.
fn drain_during_cleanup(rx: &Receiver<EngineCmd>, pending_ptt: &mut bool) -> bool {
    loop {
        match rx.try_recv() {
            Ok(EngineCmd::Cancel) | Ok(EngineCmd::Dismiss) => return true,
            Ok(EngineCmd::PttDown) => *pending_ptt = true,
            Ok(EngineCmd::PttUp) => *pending_ptt = false,
            Ok(_) => {}
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => return true,
        }
    }
}

/// Run the optional AI cleanup on a worker thread and wait at most CLEANUP_DEADLINE for it. While
/// waiting, engine commands are still drained so Esc / the overlay close button cancel immediately
/// and a fresh push-to-talk press is remembered (`pending_ptt`) instead of being lost. PttUp clears
/// that flag, so tapping the hotkey during the wait does not leave a stuck dictation.
fn cleanup_with_wait(
    text: &str,
    s: &Settings,
    style: &str,
    rx: &Receiver<EngineCmd>,
    pending_ptt: &mut bool,
) -> Result<Option<String>, ()> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let (tx, crx) = mpsc::channel::<Option<String>>();
    let text = text.to_string();
    let settings = s.clone();
    let style = style.to_string();
    let spawned = std::thread::Builder::new()
        .name("murmur-cleanup".into())
        .spawn(move || {
            let _ = tx.send(llm_cleanup(&text, &settings, &style));
        });
    if spawned.is_err() {
        crate::log_line("cleanup: could not spawn worker; using local text");
        return Ok(None);
    }
    let deadline = Instant::now() + CLEANUP_DEADLINE;
    loop {
        let now = Instant::now();
        if now >= deadline {
            crate::log_line("cleanup: deadline exceeded; using local text");
            return Ok(None);
        }
        match crx.recv_timeout((deadline - now).min(Duration::from_millis(50))) {
            Ok(out) => {
                if drain_during_cleanup(rx, pending_ptt) {
                    return Err(());
                }
                return Ok(out);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if drain_during_cleanup(rx, pending_ptt) {
                    return Err(());
                }
            }
        }
    }
}

/// Always appended to the user's cleanup prompt, so self-corrections resolve even when the saved
/// prompt predates this rule or was customized without it.
const SELF_CORRECTION_RULE: &str = "Resolve spoken self-corrections: when the speaker retracts or replaces something they said earlier in the same dictation (\"No, ...\", \"Wait, ...\", \"Actually, ...\", \"Sorry, ...\", \"Forget about ...\", \"Never mind\", \"Scratch that\", \"I mean ...\"), keep only the final intent and remove the retracted sentences, the earlier version and the correction markers. If instructions change several times, keep only the last one. Example: \"Open Spotify. No, don't open Spotify. Just open YouTube. No, forget about YouTube. Open Chrome.\" -> \"Open Chrome.\" Never remove a negation that is part of the actual message; only remove words the speaker explicitly took back. Only remove words the speaker explicitly retracted. Never drop a sentence that adds a reason, detail or context, such as \"The weather might be terrible.\" or \"Should be fine.\" Output only the formatted text.";

fn cleanup_system_prompt(base: &str, style: &str) -> String {
    let base = base.trim();
    if base.is_empty() {
        format!("{} {}", SELF_CORRECTION_RULE, style_instruction(style))
    } else {
        format!("{} {} {}", base, SELF_CORRECTION_RULE, style_instruction(style))
    }
}

fn llm_cleanup(text: &str, s: &Settings, style: &str) -> Option<String> {
    let base = s.cleanup_base_url.trim().trim_end_matches('/');
    let model = s.cleanup_model.trim();
    if base.is_empty() || model.is_empty() || text.trim().is_empty() {
        return None;
    }
    let url = format!("{base}/chat/completions");
    let prompt = cleanup_system_prompt(&s.cleanup_prompt, style);
    let body = json!({
        "model": model,
        "temperature": 0.15,
        "messages": [
            {"role": "system", "content": prompt},
            {"role": "user", "content": text}
        ]
    });
    let mut body = body;
    if !s.cleanup_reasoning_effort.trim().is_empty() {
        body["reasoning_effort"] = json!(s.cleanup_reasoning_effort.trim());
    }
    let mut req = ureq::post(&url)
        .timeout(CLEANUP_DEADLINE)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_commands_are_strict() {
        // Mentions inside a sentence are never touched (regression: a dictation talking about "new line").
        let s = "It makes sense if I start using new line, new paragraph. Because I know you are gonna like use the new line now.";
        assert_eq!(apply_voice_formatting(s), s);
        let s2 = "Anytime you speak, they just added a new line if they want. They have to break the line, if they want.";
        assert_eq!(apply_voice_formatting(s2), s2);
        // A standalone sentence command works.
        assert_eq!(apply_voice_formatting("Send it to Alice. New line. Then call."), "Send it to Alice.\nThen call.");
        assert_eq!(apply_voice_formatting("First part. New paragraph. Second part."), "First part.\n\nSecond part.");
    }

    #[test]
    fn spoken_enumerations_become_numbered_lists() {
        assert_eq!(
            apply_list_formatting("One, apples. Two, oranges."),
            "1. Apples.\n2. Oranges."
        );
        assert_eq!(
            apply_list_formatting("First, buy milk. Second, call Bob."),
            "1. Buy milk.\n2. Call Bob."
        );
        // Ordinary prose with numbers inside stays untouched.
        let prose = "I have one apple and two pears.";
        assert_eq!(apply_list_formatting(prose), prose);
        // The real 58 s dictation that mixed "One,", "Number three is", "Number four:".
        let d = "Test right now, so you said fixed and running. One, your insert method is back on paste. Momo only set the clipboard and sent Control V. Type Moot Fix anyway.\n\nLine breaks now go out as shifts plus enter. Number three is Settings Description. Updated to say so.\n\nNumber four: Mum 0.1.4 installed. Launch log shows, mum version 0.1.4.";
        let out = apply_list_formatting(d);
        assert!(out.starts_with("Test right now, so you said fixed and running.\n1. Your insert method is back on paste."), "{out}");
        assert!(out.contains("\n2. Settings Description. Updated to say so."), "{out}");
        assert!(out.contains("\n3. Mum 0.1.4 installed."), "{out}");
    }

    #[test]
    fn replacements_are_safe_with_length_changing_lowercase() {
        // Regression: lowercasing `İ` expands it to two chars (`i` + combining dot). Offsets
        // found in the lowercased string used to be applied to the original string directly,
        // which panicked (or silently skipped the replacement) on text containing such chars.
        let prefix = "İİİİİİİİİİ";
        assert_eq!(replace_phrase_ci(&format!("{prefix}: hello"), "hello", "X"), format!("{prefix}: X"));
        assert_eq!(replace_phrase_ci("İİ hello there", "hello", "Hi"), "İİ Hi there");
        assert_eq!(replace_phrase_ci("Straße test", "test", "X"), "Straße X");
        // Whole-word behavior is preserved.
        assert_eq!(replace_phrase_ci("İİ othello hello", "hello", "X"), "İİ othello X");
        assert_eq!(replace_phrase_ci("İİ nothing", "hello", "X"), "İİ nothing");
        assert_eq!(replace_phrase_ci("Hello WORLD", "world", "X"), "Hello X");
        // Spoken line commands after a lower-case-expanding char.
        assert_eq!(replace_cmd("İİİİİİİİİİ. New line. Next.", "new line", "\n"), "İİİİİİİİİİ.\nNext.");
        assert_eq!(replace_cmd("İİ talk about new line here.", "new line", "\n"), "İİ talk about new line here.");
        assert_eq!(replace_cmd("İİ. NEW LINE. Next.", "new line", "\n"), "İİ.\nNext.");
    }

    #[test]
    fn cleanup_prompt_always_carries_the_self_correction_rule() {
        let p = cleanup_system_prompt("Custom prompt.", "formal");
        assert!(p.starts_with("Custom prompt. "), "{p}");
        assert!(p.contains("Resolve spoken self-corrections"), "{p}");
        assert!(p.contains("keep only the final intent"), "{p}");
        assert!(p.contains("Never drop a sentence that adds a reason"), "{p}");
        assert!(p.ends_with("Formal: full capitalization and punctuation."), "{p}");
        let bare = cleanup_system_prompt("   ", "casual");
        assert!(bare.starts_with("Resolve spoken self-corrections"), "{bare}");
        assert!(bare.ends_with("Casual: keep capitalization and punctuation light."), "{bare}");
    }

    #[test]
    fn self_corrections_resolve_to_the_last_instruction() {
        let d = "Let's try to test something. I want to see if we can do this: talk about something and we tell it to Council, and we don't want what to say before. Okay, now I want you to open my Spotify app. No, don't open the Spotify. Just open the YouTube app. No, forget about the YouTube app. Open the Chrome app.";
        let out = resolve_self_corrections(d);
        assert_eq!(
            out,
            "Let's try to test something. I want to see if we can do this: talk about something and we tell it to Council, and we don't want what to say before. Open the Chrome app."
        );
    }

    #[test]
    fn self_correction_guardrails() {
        // No previous instruction: leave it alone.
        assert_eq!(resolve_self_corrections("No, I don't want tea."), "No, I don't want tea.");
        // Previous sentence is a statement, not an instruction: never delete it.
        let statement = "I love Spotify. No, don't open Spotify.";
        assert_eq!(resolve_self_corrections(statement), statement);
        // A correction that adds a new object is left for AI cleanup.
        let mixed = "Open Spotify. No, don't open Spotify, open Chrome.";
        assert_eq!(resolve_self_corrections(mixed), mixed);
        // An unrelated negative instruction is kept.
        let unrelated = "Open Spotify. No, don't cancel the order.";
        assert_eq!(resolve_self_corrections(unrelated), unrelated);
        // Generic retractions pop the previous instruction.
        assert_eq!(resolve_self_corrections("Open Spotify. Scratch that. Open Chrome."), "Open Chrome.");
        assert_eq!(resolve_self_corrections("Open Spotify. Actually, never mind."), "");
        assert_eq!(resolve_self_corrections("Open Spotify. No, don't do that. Open Chrome."), "Open Chrome.");
        // No correction: text is unchanged, including its spacing.
        let plain = "Open Spotify. Then open Chrome.";
        assert_eq!(resolve_self_corrections(plain), plain);
        // Works on multiline text from the spoken line commands.
        assert_eq!(resolve_self_corrections("Open Spotify.\nNo, don't open Spotify.\nOpen Chrome."), "Open Chrome.");
    }
}

#[cfg(test)]
mod learn_tests {
    use super::*;
    use crate::settings::StyleGroup;

    #[test]
    fn learn_pairs_filters() {
        // typical corrections
        assert_eq!(
            learn_pairs("I studied composer science", "I studied computer science"),
            vec![("composer".to_string(), "computer".to_string())]
        );
        // filler removal / reordering is not a learnable pair
        assert!(learn_pairs("so I tested it some of it right", "I tested some of it, right").is_empty());
        // a word substitution is still learned even when digits sit elsewhere in the sentence
        assert_eq!(
            learn_pairs("1, number 1. Your division", "1. Your dictation"),
            vec![("division".to_string(), "dictation".to_string())]
        );
        // hunks that include a changed number are ignored
        assert!(learn_pairs("is red oil 7,000 Nera", "is red oil 7,500 Naira").is_empty());
        // same-length swap of a known misheard word
        assert_eq!(
            learn_pairs("other futures we can add", "other features we can add"),
            vec![("futures".to_string(), "features".to_string())]
        );
    }

    #[test]
    fn style_for_matches_groups() {
        let mut st = Settings::default();
        st.style = "formal".into();
        st.style_groups = vec![
            StyleGroup { id: "personal".into(), apps: vec!["telegram".into()], style: "very_casual".into() },
            StyleGroup { id: "email".into(), apps: vec!["gmail".into()], style: "casual".into() },
            StyleGroup { id: "other".into(), apps: vec!["Notepad".into()], style: "casual".into() },
        ];
        assert_eq!(st.style_for("Telegram", "Telegram"), "very_casual");
        assert_eq!(st.style_for("chrome", "Inbox - Gmail"), "casual");
        assert_eq!(st.style_for("notepad", "notes.txt"), "casual");
        assert_eq!(st.style_for("explorer", "Downloads"), "formal");
    }
}
