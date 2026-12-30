# Murmur

Offline dictation for Windows. Hold **Ctrl + Shift**, speak, let go: the words appear in whatever
window has focus. 38 MB speech model, ~120 MB RAM, no account, no cloud, no subscription.
Built as a faster, private alternative to Wispr Flow, powered by
[tinyasr](https://github.com/dkaraush/tinyasr) (INT4 Zipformer, Apache-2.0).

- **Streaming**: live partial text in a pill overlay while you speak, final text with punctuation and
  capitalization when you release.
- **Fast**: ~150 ms from key release to inserted text on the dev laptop (Wispr Flow's own history DB
  averaged 770–1700 ms end-to-end for the same user).
- **Local**: audio never leaves the machine. History is a local SQLite file; recordings are WAVs in the
  app data folder.
- **Context aware**: dictionary phrases bias tinyasr's shallow-fusion decoder (score 3.0: the value
  that rescued Acme/Acme Cloud without hotword loops; 4.0+ hallucinated repeats in testing). Without
  dictionary entries it falls back to auto-extracted rare words from the focused window title.
- **Multilingual**: ships `en-ru-uk` + `tinylid` for auto language detection.

## Features

| | Murmur | Wispr Flow (1.6.1959) |
|---|---|---|
| Speech recognition | tinyasr on-device, INT4 Zipformer | Cloud (Canto-2), always-online |
| Model size | 38 MB | n/a (server side) |
| Streaming partials | Yes, live in the overlay | Yes |
| End-to-end latency | ~150 ms (measured, this laptop) | 770–1700 ms (measured from its DB) |
| Account required | No | Yes (WorkOS) |
| Price | Free / self-hosted | Subscription |
| Dictionary (phrase → replacement) | Yes | Yes |
| Snippets (trigger → expansion) | Yes | Yes |
| Styles (formal / casual / very casual) | Yes (rule-based) | Yes (LLM) |
| Context-aware biasing | Window title + app + dictionary | Screen / AX context (FlowLens) |
| Auto language detection | Yes (`tinylid`, en/ru/uk) | Per-language setting |
| Optional AI cleanup | Any OpenAI-compatible endpoint, off by default | Built-in |
| History + search | Yes, local SQLite | Yes |
| Replay audio | Yes (local WAV) | Yes (cloud) |
| Meeting notetaker / calendar / MCP | No | Yes |
| Telemetry | None | Yes (Segment, Sentry) |
| Works offline | Yes | No |

## Quick start

Requirements: Rust (MSVC toolchain), Node 22+, the Visual Studio C++ build tools.

```bash
npm install
python scripts/fetch_models.py      # ~40 MB: en-ru-uk.tzf, silero_vad.onnx, tinylid.bin, tinypar.tpar
npm run build                       # npx tauri build -> NSIS installer
```

Installer output: `src-tauri/target/release/bundle/nsis/Murmur_0.1.14_x64-setup.exe`.
For iteration: `npm run dev` (debug build; the model runs unoptimised, use release for real use).

`fetch_models.py` verifies the SHA-256 of the four default model files (and refuses to keep a
downloaded file that does not match its pin); extra language packs are not pinned.

## Importing your Wispr Flow dictionary

```bash
python scripts/import_wispr.py     # reads %APPDATA%\Wispr Flow\flow.sqlite -> Murmur dictionary
```

Copies every live Wispr Flow dictionary entry (phrase + replacement) into Murmur, skipping
duplicates. The script reads a copy of the Wispr DB, so it works whether or not Wispr Flow is running.

## Using it

1. Launch Murmur. It lives in the tray; the hub window shows your dictations.
2. Hold **Ctrl + Shift** (the default: Ctrl+Win stays free for Wispr Flow; configurable in Settings:
   Ctrl+Win, Ctrl+Alt, Alt+Shift) and speak. Insert method defaults to **Paste**; "Type" mode types
   each character and sends line breaks as Shift+Enter (never a bare Enter, so chat boxes don't submit).
   The pill appears at the bottom of the screen with live text and a waveform.
3. Release either key. The cleaned text is inserted into the focused window (clipboard paste by
   default, or unicode typing if you prefer). Paste restores the previous clipboard text afterwards
   only if the clipboard still holds the transcript; if the clipboard holds an image or files, Murmur
   types the text instead so that content is not destroyed.
4. **Esc** cancels an in-flight dictation, and the pill has a **✕** button that closes it. The overlay
   never takes focus; it hides itself automatically when the session ends (Done after ~1 s, cancelled or
   empty immediately).
5. **Lists**: speaking an enumeration ("One, … Two, … Number three …" or "First, … Second, …") is
   formatted as a numbered list automatically by a deterministic rule, no LLM involved (it needs two or more markers in
   order, each at a sentence boundary; ordinary prose with numbers inside is left alone).
6. **Line breaks**: long multi-sentence dictations (>300 characters) are split into paragraphs
   automatically by tinypar (content-based, like Wispr Flow's formatter). Short utterances stay one
   line unless the optional AI cleanup is enabled. An optional **Spoken line commands** toggle
   (Settings, off by default) lets you say "New line." / "New paragraph." as its own sentence to force
   a break. Strict matching means mentioning the words inside a sentence never changes the text.
7. Tune in the hub:
   - **Dictionary**: phrases bias the recognizer; optional replacement rewrites the text after
     transcription. Use it for names, products, email addresses.
   - **Snippets**: spoken trigger → expansion ("my email" → your address).
   - **Per-app styles (groups)**: Style page tabs: Everything else / Personal messages / Work messages /
     Email / Other. Pick a tab, add apps from the picker (WhatsApp, Telegram, Discord, Instagram, Messenger,
     Slack, Teams, Gmail, Outlook, X, LinkedIn, Notion, ChatGPT, Claude, Gemini, or any custom app/title),
     then choose the style for that group. Matching is on program name or window title, case-insensitive.
   - **Auto-learn**: when AI cleanup turns a repeated mishearing into the right word (twice), the pair is
     promoted into the Dictionary automatically as a replacement rule + bias phrase (LLM-cleaned vs
     pre-cleanup word diff, same-length substitutions only; off by default, toggle in Settings).
   - **AI cleanup**: optional formatting pass (Settings → Style): any OpenAI-compatible endpoint,
     e.g. Ollama Cloud `https://ollama.com/v1` with `deepseek-v4.1-flash:1214` and reasoning effort
     `none` (~1.7 s). Rewrites punctuation/structure: spoken enumerations become numbered lists, topic
     changes become paragraphs. Off by default; runs after the local models. The request runs off the
     engine thread with a 6 s deadline. If the endpoint is slow or down, the local text is inserted
     unchanged and dictation stays responsive.
   - **Fix a transcript**: click the pencil on any dictation, correct the text and save. With
     "Learn corrections into Dictionary" ticked, each changed span is stored as a replacement rule
     (old → new) plus a bias phrase for the corrected wording, the Wispr Flow edit-and-learn
     behaviour, done locally (word-level diff, nothing uploaded).
   - **Style**: Formal / Casual / Very casual, plus optional AI cleanup via any OpenAI-compatible
     `/chat/completions` endpoint.
   - **Settings**: hotkey, language (auto/en/ru/uk), insert method, overlay size (small/large), clipboard restore, sounds,
     audio saving, low-CPU mode, launch at login.

## Architecture

```
┌──────────── keyboard hook thread (WH_KEYBOARD_LL) ────────────┐
│ tracks Ctrl/Win/Shift/Alt, fires PttDown / PttUp / Esc=cancel  │
└───────────────────────────────┬───────────────────────────────┘
                                │ std::sync::mpsc
┌───────────────────────────────▼───────────────────────────────┐
│ engine thread (owns tinyasr Models + tinylid, never blocks UI) │
│  Start: capture foreground app/title → open Session(lang)      │
│         auto lang: tinylid.detect after ~1 s of speech         │
│  Audio: 200 ms blocks from cpal → resample 16 kHz →            │
│         Session::push → Event::{Commit,Partial,Replace,Eou}    │
│  Stop:  Session::finish → snippets → dictionary → style →      │
│         optional LLM cleanup → insert → WAV + SQLite history   │
└───────────────┬───────────────────────────────┬───────────────┘
                │ Tauri events                  │ Win32
        overlay window (pill)          clipboard + SendInput (Ctrl+V)
```

- **Audio**: `cpal` default input device (any rate/format) → mono → `tinyasr::lid::resample` →
  16 kHz float → `EngineCmd::Audio` channel. cpal's `Stream` is created and dropped on the engine
  thread; the callback only downmixes, resamples 200 ms blocks and sends.
- **Recognition**: vendored `vendor/tinyasr` (Apache-2.0). One language per session; context biasing
  via `Session::set_context` with the window title/app and dictionary phrases. `tinypar` adds
  paragraph breaks on longer dictations.
- **Insertion**: save clipboard text → set clipboard → `SendInput` Ctrl+V → restore the previous text
  only if the clipboard still holds the transcript. If the clipboard holds non-text content (images,
  files), the text is typed with `SendInput` instead so the clipboard is never overwritten.
  `insert::wait_modifiers_up` ensures the user has released the hotkey chord first.
- **Overlay**: a second Tauri window (`overlay.html`), transparent, `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`,
  non-activating but clickable (✕ dismisses), positioned bottom-centre of the monitor under the cursor,
  resizable via the Overlay size setting (660×130 small / 860×172 large). Driven by Tauri events
  (`overlay-state`, `overlay-text`, `overlay-level`).
- **Storage** (`%APPDATA%\cc.crenel.murmur\`): `settings.json`, `history.db` (SQLite/WAL), `audio/*.wav`,
  `models/` (copied from the bundled resources on first run), `murmur.log`.
- **Tray**: shows the hub; closing the hub hides it instead of quitting.

## Repo layout

```
ui/                 hub (index.html, styles.css, app.js) + overlay.html
src-tauri/          Rust app
  src/lib.rs        Tauri setup, tray, commands, AppState
  src/engine.rs     mic → tinyasr session → post-process → insert → history
  src/hotkey.rs     WH_KEYBOARD_LL hook (modifier-only PTT, Esc cancel)
  src/insert.rs     foreground window info, clipboard paste, unicode typing
  src/store.rs      SQLite history / dictionary / snippets / stats
  src/settings.rs   settings model
  resources/models/ fetched models (gitignored)
vendor/tinyasr/     tinyasr crate source, pinned (Apache-2.0)
tools/asr-probe/    CLI probe used to benchmark tinyasr on a WAV
scripts/            fetch_models.py, import_wispr.py, make_icon.py, cdp.mjs (WebView CDP driver)
docs/               wispr-flow-teardown.md (RE notes on the app this replaces)
```

## Models

Default: `en-ru-uk.tzf` (38 MB uncompressed), `silero_vad.onnx` (2.2 MB), `tinylid.bin` (4.4 MB),
`tinypar.tpar` (0.8 MB). Other language packs (`fr-de`, `en-es-it-pt`, `zh`, `ja`, …) can be dropped
into `%APPDATA%\cc.crenel.murmur\models\` and wired in `engine.rs` (one model per session; `tinylid`
covers 78 languages for detection).

Measured on the dev laptop (8 threads, 4 used): models load in ~0.3 s, 14.5 s of audio transcribes at
~1.7–2.4× realtime with streaming re-decodes, `finish()` takes ~130–275 ms, and key-release → inserted
text measured 150 ms end-to-end through the app.

Dev helpers (registered as Tauri commands in debug builds only, used for testing): `dev_overlay_preview(mode)` shows the
pill with canned states, `dev_run_wav(path)` pushes a WAV through the real session pipeline without
the microphone, `dev_overlay_hide()`.

## Known limits

- The hotkey is a low-level keyboard hook in a normal-privilege process: it cannot see input while an
  administrator-elevated window has focus (run Murmur elevated if you dictate there).
- One language per session by design; auto-detect picks from en/ru/uk using the first ~1 s of speech.
- No meeting notetaker, calendar, screen context or cloud sync.
- Windows only (Win32 hook, SendInput, cpal/WASAPI). The engine is portable; the shell is not.

## Credits

- [tinyasr](https://github.com/dkaraush/tinyasr) by dkaraush (Apache-2.0); models trained on YODAS v3
  (CC BY 3.0), Silero VAD (MIT).
- Tauri v2, cpal, rusqlite, arboard, hound, ureq, windows-rs.
- UI fonts: Space Grotesk and JetBrains Mono (SIL Open Font License 1.1), bundled under `ui/fonts/`.

License: MIT (see LICENSE). Vendored tinyasr keeps its own Apache-2.0 LICENSE.
