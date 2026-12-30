//! Probe: transcribe a WAV file with tinyasr (streaming session, same path the app uses).
//! usage: asr-probe <wav> <model.tzf> <silero_vad.onnx> [para.tpar] [lang]

use std::time::Instant;
use tinyasr::{lid, Event, Models, Options, Session, Word};

fn join_words(words: &[Word]) -> String {
    let mut s = String::new();
    for w in words {
        if !s.is_empty() && !w.join {
            s.push(' ');
        }
        s.push_str(&w.text);
    }
    s
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: asr-probe <wav> <model.tzf> <silero_vad.onnx> [para.tpar] [lang]");
        std::process::exit(2);
    }
    let wav_path = &args[1];
    let asr_path = &args[2];
    let vad_path = &args[3];
    let para_path = args.get(4).filter(|s| !s.is_empty());
    let lang = args.get(5).map(|s| s.as_str()).unwrap_or("en");
    let beam: usize = args.get(6).and_then(|s| s.parse().ok()).unwrap_or(0);
    let low_cpu = args.get(7).map(|s| s == "low").unwrap_or(false);
    let threads: usize = args.get(8).and_then(|s| s.parse().ok()).unwrap_or(4);

    let mut reader = hound::WavReader::open(wav_path).expect("open wav");
    let spec = reader.spec();
    let channels = spec.channels as usize;
    let mut mono: Vec<f32> = Vec::new();
    match spec.sample_format {
        hound::SampleFormat::Float => {
            for (i, s) in reader.samples::<f32>().enumerate() {
                if i % channels == 0 {
                    mono.push(s.expect("sample"));
                }
            }
        }
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            for (i, s) in reader.samples::<i32>().enumerate() {
                if i % channels == 0 {
                    mono.push(s.expect("sample") as f32 * scale);
                }
            }
        }
    }
    let pcm = if spec.sample_rate != 16000 {
        lid::resample(&mono, spec.sample_rate, 16000)
    } else {
        mono
    };
    let dur = pcm.len() as f32 / 16000.0;
    println!("wav: {} Hz {} ch, {:.2}s of audio", spec.sample_rate, channels, dur);

    if std::env::var("LIDPREV").is_ok() {
        let lidp = std::path::Path::new(vad_path).with_file_name("tinylid.bin");
        let mut lm = lid::Model::from_file(&lidp).expect("load lid");
        let vb = std::fs::read(vad_path).expect("read vad");
        let _ = lm.set_vad(&vb);
        for secs in [1usize, 2, 3, 5, 10, 20, 40] {
            let n = (16000 * secs).min(pcm.len());
            let speech = lm.speech(&pcm[..n]).map(|v| v.len()).unwrap_or(0);
            let t = Instant::now();
            let r = lm.detect(&pcm[..n], &["en", "ru", "uk"]);
            println!("prefix {:>2}s speech_samples={:>6} -> {:?} in {:?}", secs, speech, r, t.elapsed());
        }
        return;
    }
    let t0 = Instant::now();
    let mut models = Models::load_file(asr_path, vad_path).expect("load models");
    println!("models loaded in {:?}; langs: {:?}", t0.elapsed(), models.langs());
    if let Some(p) = para_path {
        models.set_para_file(Some(std::path::Path::new(p))).expect("load para");
    }
    models.set_threads(threads);

    let t1 = Instant::now();
    let opt = Options { beam: if beam > 0 { beam } else { Options::default().beam }, low_cpu, ..Options::default() };
    let mut s = Session::new(&models, lang, opt).expect("session");
    let ctx_mode = std::env::var("CTX").unwrap_or_default();
    if let Some(phrases) = ctx_mode.strip_prefix("phrases:") {
        let v: Vec<&str> = phrases.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()).collect();
        let sc: f32 = std::env::var("CTXSCORE").ok().and_then(|x| x.parse().ok()).unwrap_or(0.0);
        s.set_context_phrases(&v, sc);
        println!("context phrases: {:?}", v);
    } else if ctx_mode == "none" {
    } else {
        s.set_context(&[("Acme panel Acme Cloud Acme Notes Acme Firewall Acme Ledger Murmur", 1.0)], 0.0);
    }
    let mut committed: Vec<Word> = Vec::new();
    let mut partial_seen = 0usize;
    let live = args.get(9).map(|s| s == "live").unwrap_or(false);
    let t_push = Instant::now();
    for chunk in pcm.chunks(320 * 5) {
        if live { std::thread::sleep(std::time::Duration::from_millis(100)); }
        for ev in s.push(chunk) {
            match ev {
                Event::Commit(w) => committed.extend(w),
                Event::Replace(w) => committed = w,
                Event::Partial { open, tail } => {
                    partial_seen += 1;
                    if partial_seen % 50 == 1 {
                        let mut all = open.clone();
                        all.extend(tail);
                        eprintln!("  partial[{}]: {}", partial_seen, join_words(&all));
                    }
                }
                Event::Eou { .. } => {}
            }
        }
    }
    let t_push = t_push.elapsed();
    let t_fin = Instant::now();
    for ev in s.finish() {
        match ev {
            Event::Commit(w) => committed.extend(w),
            Event::Replace(w) => committed = w,
            _ => {}
        }
    }
    let elapsed = t1.elapsed();
    println!("final ({} partials, push {:?}, finish {:?}, total {:?}, {:.1}x realtime):", partial_seen, t_push, t_fin.elapsed(), elapsed, dur / t_push.as_secs_f32());
    println!("{}", join_words(&committed));

    // language id
    let lid_path = std::path::Path::new(vad_path).with_file_name("tinylid.bin");
    if lid_path.exists() {
        let mut lm = lid::Model::from_file(&lid_path).expect("load lid");
        let vad_bytes = std::fs::read(vad_path).expect("read vad");
        let _ = lm.set_vad(&vad_bytes);
        let t2 = Instant::now();
        let detected = lm.detect(&pcm, &["en", "ru", "uk"]);
        println!("lid ({:?}): {:?}", t2.elapsed(), detected);
    }
}
