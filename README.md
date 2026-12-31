<p align="center">
  <img src="app-icon.png" width="84" alt="Murmur app icon">
</p>

<h1 align="center">Murmur</h1>

<p align="center">
  <strong>Private, offline dictation for Windows.</strong><br>
  Hold <kbd>Ctrl</kbd> + <kbd>Shift</kbd>, speak, release. Your words land in the focused window.
</p>

<p align="center">
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-1A7F4E?style=flat-square"></a>
  <img alt="Platform: Windows 10 and 11" src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-1A1A1A?style=flat-square">
  <img alt="Tauri v2" src="https://img.shields.io/badge/Tauri-v2-1A1A1A?style=flat-square">
  <a href="https://github.com/Fl3xxRichie/murmur/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/Fl3xxRichie/murmur?style=flat-square&color=1A1A1A"></a>
  <a href="https://github.com/Fl3xxRichie/murmur/actions/workflows/ci.yml"><img alt="CI status" src="https://img.shields.io/github/actions/workflow/status/Fl3xxRichie/murmur/ci.yml?style=flat-square"></a>
  <img alt="29 tests passing" src="https://img.shields.io/badge/tests-29%20passing-1A7F4E?style=flat-square">
</p>

Murmur is a small desktop dictation app for Windows. A 38 MB speech model runs entirely on your
machine (INT4 Zipformer via [tinyasr](https://github.com/dkaraush/tinyasr)), streaming text into a
floating pill while you talk and inserting the finished transcript into the focused window when you
let go. No account, no cloud, no subscription, no telemetry.

## Download

[**Download the latest Windows installer**](https://github.com/Fl3xxRichie/murmur/releases/latest) from GitHub Releases. Each release includes `Murmur_<version>_x64-setup.exe` and a `SHA256SUMS.txt` checksum file.

**New in 0.1.20:** steadier recognition with large dictionaries (rare-word biasing at 2.0 instead of forcing every entry as a hotword), a 2 second minimum before automatic language detection can lock, and AI cleanup that never drops a sentence you did not retract. See the [v0.1.20 release notes](https://github.com/Fl3xxRichie/murmur/releases/tag/v0.1.20).

The installer is not code-signed yet, so Windows SmartScreen may show "Windows protected your PC". Choose **More info**, then **Run anyway**. You can verify the download against `SHA256SUMS.txt` from the same release.

Murmur 0.1.17 and later can update themselves: open **Settings → Updates**, click **Check for updates**, and when a newer version exists click **Download and install**. The installer is verified against the updater key bundled in the app before it runs, then Murmur restarts. There are no background update checks; Murmur contacts GitHub only when you click the button. Users on 0.1.16 or older need to install 0.1.17 or newer manually once.

![Murmur dictations window](docs/screenshots/dictations.png)

## Video

[![Watch the Murmur promo video](docs/video/murmur-poster-16x9.png)](https://github.com/Fl3xxRichie/murmur/releases/download/promo-v1/murmur-promo-16x9-1080p60.mp4)

A 38-second overview with voiceover, original music and sound design, rendered from the real UI.

| File | What it is |
|---|---|
| [murmur-promo-16x9-1080p60.mp4](https://github.com/Fl3xxRichie/murmur/releases/download/promo-v1/murmur-promo-16x9-1080p60.mp4) | Main video, 1920x1080 at 60 fps, H.264 + AAC, 38 s |
| [murmur-promo-9x16-1080x1920-60fps.mp4](https://github.com/Fl3xxRichie/murmur/releases/download/promo-v1/murmur-promo-9x16-1080x1920-60fps.mp4) | Vertical 9:16 cut for Shorts, Reels and TikTok |
| [murmur-promo-9x16-1080x1920-60fps-captions.mp4](https://github.com/Fl3xxRichie/murmur/releases/download/promo-v1/murmur-promo-9x16-1080x1920-60fps-captions.mp4) | Vertical cut with burned-in captions |
| [murmur-promo.srt](docs/video/murmur-promo.srt) | Captions for the main video |
| [murmur-poster-16x9.png](docs/video/murmur-poster-16x9.png) | 16:9 poster frame |
| [murmur-poster-9x16.png](docs/video/murmur-poster-9x16.png) | 9:16 poster frame |
| [murmur-thumbnail-16x9.png](docs/video/murmur-thumbnail-16x9.png) | 16:9 hook / thumbnail frame |

## Screenshots

| Dictionary | Snippets |
|:---:|:---:|
| ![Dictionary](docs/screenshots/dictionary.png) | ![Snippets](docs/screenshots/snippets.png) |
| **Style groups and AI cleanup** | **Settings** |
| ![Style groups](docs/screenshots/style.png) | ![Settings](docs/screenshots/settings.png) |

<p align="center">
  <img src="docs/screenshots/about.png" alt="Murmur About page listing every feature" width="760">
  <br><sub>The About page: every feature in one place, including Spoken corrections.</sub>
</p>

<p align="center">
  <img src="docs/screenshots/overlay.png" alt="Floating dictation pill" width="760">
  <br><sub>The overlay pill while listening: live text, waveform, language and target app.</sub>
</p>

## Highlights

- **Offline by default.** Audio never leaves the machine. History is a local SQLite database and
  recordings are WAV files in the app data folder.
- **Fast.** About 150 ms from key release to inserted text on the development laptop
  (Wispr Flow's own history database averaged 770–1700 ms end to end for the same user).
- **Streaming.** Live partial text in the overlay while you speak, final text with punctuation and
  capitalization when you release.
- **Context aware.** Dictionary phrases bias tinyasr's shallow-fusion decoder (score 3.0, the value
  that kept uncommon terms from being dropped without hotword loops; 4.0 and above hallucinated
  repeats in testing). Without dictionary entries it falls back to rare words from the focused
  window title.
- **Multilingual.** Ships `en-ru-uk` plus `tinylid` for automatic language detection, and `tinypar`
  for paragraph breaks on longer dictations.
- **Per-app styles.** Pick a style (Formal, Casual, Very casual) for groups of apps: personal
  messengers, work apps, email, or anything else.
- **Spoken corrections.** Take back an instruction out loud ("Open Spotify. No, don't open Spotify.
  Just open YouTube. No, forget about YouTube. Open Chrome.") and only the final intent is inserted
  ("Open Chrome."). A conservative offline pass covers explicit English retractions; the optional AI
  cleanup prompt always resolves them too.
- **Optional AI cleanup.** Any OpenAI-compatible endpoint can format the transcript. Off by default,
  with a 6 second deadline so a slow endpoint never blocks dictation.

## Features

| | Murmur | Wispr Flow (1.6.1959) |
|---|---|---|
| Speech recognition | tinyasr on-device, INT4 Zipformer | Cloud (Canto-2), always online |
| Model size | 38 MB | n/a (server side) |
| Streaming partials | Yes, live in the overlay | Yes |
| End-to-end latency | ~150 ms (measured, this laptop) | 770–1700 ms (measured from its database) |
| Account required | No | Yes (WorkOS) |
| Price | Free / self-hosted | Subscription |
| Dictionary (phrase to replacement) | Yes | Yes |
| Snippets (trigger to expansion) | Yes | Yes |
| Styles (formal / casual / very casual) | Yes, plus per-app style groups | Yes (LLM) |
| Auto-learn from corrections | Optional (local word diff) | Yes |
| Context-aware biasing | Window title + app + dictionary | Screen / AX context (FlowLens) |
| Auto language detection | Yes (`tinylid`, en/ru/uk) | Per-language setting |
| Optional AI cleanup | Any OpenAI-compatible endpoint, off by default | Built-in |
| History + search | Yes, local SQLite | Yes |
| Replay audio | Yes (local WAV) | Yes (cloud) |
| Meeting notetaker / calendar / MCP | No | Yes |
| Telemetry | None | Yes (Segment, Sentry) |
| Works offline | Yes | No |

## Quick start

Requirements: Windows 10 or 11, Rust with the MSVC toolchain, Node 22+, the Visual Studio C++
build tools, and Python 3 for the helper scripts (Pillow is only needed to regenerate the icon).

```bash
npm install
python scripts/fetch_models.py      # ~40 MB: en-ru-uk.tzf, silero_vad.onnx, tinylid.bin, tinypar.tpar
npm run build                       # npx tauri build -> NSIS installer
```

The installer is written to `src-tauri/target/release/bundle/nsis/`.
Run it, then launch Murmur from the Start menu. It starts in the tray.

For iteration, `npm run dev` builds a debug binary. The model runs unoptimized in debug builds, so
use a release build for real dictation.

`fetch_models.py` verifies the SHA-256 of the four default model files and refuses to keep a
downloaded file that does not match its pin. Extra language packs are not pinned.

## Using Murmur

1. Launch Murmur. It lives in the tray; the hub window shows your dictations, dictionary, styles and
   settings.
2. Hold **Ctrl + Shift** (the default; Ctrl+Win, Ctrl+Alt and Alt+Shift are available in Settings)
   and speak. The pill appears at the bottom of the screen with live text and a waveform.
3. Release either key. The cleaned text is inserted into the focused window. Paste is the default;
   Type mode sends unicode keystrokes and writes line breaks as Shift+Enter, so chat boxes do not
   submit early.
4. Press **Esc** or click the **✕** on the pill to cancel. The overlay never takes focus and hides
   itself when the session ends.
5. Closing the hub hides it; Murmur keeps running in the tray. Use the tray menu to quit.

### Dictionary

Add names, jargon and products so the recognizer hears them correctly. Phrases bias the recognizer
through shallow fusion; an optional replacement rewrites the text after transcription. Entries can be
toggled on and off or deleted at any time.

### Snippets

Say a trigger, get an expansion. Matching is whole-phrase and case-insensitive, so "my email"
becomes whatever address you configured.

### Per-app styles

The Style page has five tabs: Everything else, Personal messages, Work messages, Email and Other.
Pick a tab, add apps from the picker (WhatsApp, Telegram, Discord, Instagram, Messenger, Slack,
Teams, Gmail, Outlook, X, LinkedIn, Notion, ChatGPT, Claude, Gemini, or any custom app or window
title), then choose the style for that group. Matching checks the program name and window title,
case-insensitively. Everything else keeps the main style.

### AI cleanup (optional)

Murmur can send the transcript through any OpenAI-compatible `/chat/completions` endpoint for a
formatting pass: fix punctuation and capitalization, remove filler words, turn spoken enumerations
into numbered lists and split topic changes into paragraphs. A self-correction rule is always
appended to the system prompt, so when the speaker retracts or replaces an instruction ("No, don't
open Spotify. Open Chrome.") the model keeps only the final intent, even with a customized prompt.
It is off by default and runs after the local models. The request runs on a worker thread with a 6
second deadline, so if the endpoint is slow or down the local text is inserted unchanged and
dictation stays responsive.

Example: Ollama Cloud at `https://ollama.com/v1` with `deepseek-v4.1-flash:1214` and reasoning
effort `none` takes about 1.7 s.

### Edit and learn

Click the pencil on any dictation to correct the text and save it. With "Learn corrections into
Dictionary" ticked, each changed span is stored as a replacement rule (old to new) plus a bias
phrase for the corrected wording. The diff runs locally; nothing is uploaded.

With **Auto-learn dictionary** enabled (off by default), corrections introduced by AI cleanup are
counted and, after the same correction appears twice, promoted into the Dictionary as a replacement
rule and bias phrase. Only words changed by the cleanup pass are considered (same-length
substitutions, no digits), never deterministic snippet, dictionary or style edits.

### Lists and line breaks

Spoken enumerations ("One, ... Two, ... Number three ..." or "First, ... Second, ...") are formatted
as numbered lists automatically by a deterministic rule with no LLM involved. It needs two or more
markers in increasing order, each at a sentence boundary; ordinary prose with numbers inside is left
alone.

Long multi-sentence dictations (over 300 characters) are split into paragraphs by `tinypar`. Short
utterances stay on one line unless AI cleanup is enabled. An optional **Spoken line commands**
toggle (Settings, off by default) turns a standalone "New line." or "New paragraph." into a break.
Strict matching means mentioning the words inside a sentence never changes the text.

### Spoken corrections

When a dictation retracts or replaces an instruction ("Open Spotify. No, don't open Spotify. Just
open YouTube. No, forget about YouTube. Open Chrome."), the final intent is what should be inserted.
Murmur handles this in two layers:

- **AI cleanup** always appends a self-correction rule to the system prompt, so the model drops the
  retracted sentences and correction markers and keeps only the last instruction. It is told never to
  drop a sentence that adds a reason or detail (such as "The weather might be terrible.") unless the
  speaker took it back. This is the most accurate path and needs an AI cleanup endpoint.
- **Dictionary recognition bias** feeds the enabled Dictionary entries to tinyasr as raw sources and
  lets it auto-extract rare or out-of-vocabulary words at score 2.0, instead of forcing every entry
  as a hotword at 3.0. With imported dictionaries of 60+ terms, the old hotword list could turn
  "I meant Paul" into "Hermes Paul" and "3 PM" into "30 PM"; auto-extraction at 2.0 avoids both.
- **Automatic language detection** waits for 2 seconds of audio before using a confident tinylid
  result, because short English clips can be misread as Ukrainian. Slow takes still fall back at 4
  seconds.
- **Resolve spoken corrections** (Settings, on by default) is a deterministic offline pass for
  English. It removes a previous instruction when a following sentence starts with a correction
  marker ("No, ...", "Wait, ...", "Sorry, ...", "Actually, ...", "Forget about ...", "Scratch that",
  "Never mind") plus a retraction phrase or generic "scratch that" wording, and refers to the same
  content words as the instruction it retracts. It never removes a statement, an unrelated negation
  ("No, I don't want tea."), or a correction that introduces new content; those are left for AI
  cleanup. Turn it off in Settings if you prefer raw wording.

The raw transcript is always kept in History, separate from the inserted text, so an aggressive
cleanup never loses the original wording.

## Privacy and security

- Audio, history and settings stay on this machine, under `%APPDATA%\cc.crenel.murmur\`.
- AI cleanup is opt-in and sends only the transcript text (never audio) to the endpoint you configure.
- The cleanup API key is encrypted at rest with Windows DPAPI for the current user and decrypted
  only in memory. Settings files copied to another user or machine cannot decrypt it.
- The webview runs under a strict Content Security Policy, and the developer test commands exist
  only in debug builds.
- `scripts/fetch_models.py` verifies SHA-256 hashes of the default model files.
- No telemetry, analytics or crash reporting.
- Update checks are opt-in: Murmur contacts GitHub Releases only when you click Settings → Updates → Check for updates. The installer is verified against the bundled updater public key before it runs.
- Paste never destroys non-text clipboard content: if the clipboard holds an image or files, Murmur
  types the transcript instead. Previous clipboard text is restored only if the clipboard still holds
  the transcript after insertion.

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
- **Engine safety**: each session runs behind `catch_unwind`, so a panic surfaces as an error and the
  engine thread keeps accepting push-to-talk. Optional AI cleanup runs on a worker thread with a
  6 second deadline while the engine keeps draining Esc, overlay close and push-to-talk commands.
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

## Repository layout

```
ui/                      hub (index.html, styles.css, app.js, fonts/, textures/) + overlay.html/overlay.js
src-tauri/               Rust app
  src/lib.rs             Tauri setup, tray, commands, AppState
  src/engine.rs          mic → tinyasr session → post-process → insert → history
  src/hotkey.rs          WH_KEYBOARD_LL hook (modifier-only PTT, Esc cancel, 500 ms watchdog)
  src/insert.rs          foreground window info, clipboard paste, unicode typing
  src/store.rs           SQLite history / dictionary / snippets / stats
  src/settings.rs        settings model, per-app styles, DPAPI key protection
  resources/models/      fetched models (gitignored)
  capabilities/          Tauri capability allowlist
vendor/tinyasr/          tinyasr crate source, pinned (Apache-2.0)
tools/asr-probe/         CLI probe used to benchmark tinyasr on a WAV
scripts/                 fetch_models.py, import_wispr.py, make_icon.py, cdp.mjs
docs/                    screenshots/, video/
.github/workflows/     ci.yml (tests) and release.yml (tagged installer builds)
```

## Models

Default: `en-ru-uk.tzf` (38 MB uncompressed), `silero_vad.onnx` (2.2 MB), `tinylid.bin` (4.4 MB),
`tinypar.tpar` (0.8 MB). Other language packs (`fr-de`, `en-es-it-pt`, `zh`, `ja`, ...) can be dropped
into `%APPDATA%\cc.crenel.murmur\models\` and wired in `engine.rs` (one model per session; `tinylid`
covers 78 languages for detection).

Measured on the development laptop (8 threads, 4 used): models load in ~0.3 s, 14.5 s of audio
transcribes at ~1.7–2.4× realtime with streaming re-decodes, `finish()` takes ~130–275 ms, and
key-release to inserted text measured 150 ms end to end through the app.

## Development

```bash
npm install
python scripts/fetch_models.py
cargo test --manifest-path src-tauri/Cargo.toml   # 29 unit tests
node --check ui/app.js && node --check ui/overlay.js
npm run build                                     # release + NSIS installer
```

CI runs `cargo test` and the JavaScript syntax checks on `windows-latest` for every branch push and
pull request. Tests cover formatting rules, spoken self-correction resolution, Unicode-safe replacement, the
auto-learn filters and store promotion, clipboard restore decisions, hotkey chord matching, settings
and app matching, and DPAPI key round-trips.

Debug builds register a few test helpers that are left out of release builds:

- `dev_overlay_preview(mode)` shows the pill with canned states (listening, done, error).
- `dev_run_wav(path)` pushes a WAV through the real session pipeline without the microphone.
- `dev_overlay_hide()` hides the pill.

To regenerate the app icon (in-app white and black waveform mark) run `python scripts/make_icon.py`.
It rewrites `app-icon.png` and every PNG and ICO under `src-tauri/icons/`.

### Releasing

Releases are built by [.github/workflows/release.yml](.github/workflows/release.yml) when a `v*` tag is pushed:

1. Bump the version in `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `ui/app.js` and `ui/index.html`, and commit.
2. Tag and push:

```bash
git tag v0.1.20
git push origin v0.1.20
```

The workflow fetches the models, builds the NSIS installer on `windows-latest`, writes `SHA256SUMS.txt`, signs the installer for in-app updates, writes `latest.json`, and publishes a GitHub Release with the installer, its `.sig` file, the update manifest and checksums. Promo video files are hosted on their own `promo-v1` release, so app releases stay small.

In-app updates use Tauri's updater with endpoint `https://github.com/Fl3xxRichie/murmur/releases/latest/download/latest.json` and a public key stored under `plugins.updater` in `tauri.conf.json`. The matching private key is not in the repository: it lives in the maintainer's `~/.tauri/murmur-updater.key` (plus its password file) and is stored as the repository secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Local release builds need the same variables set, for example:

```powershell
$env:TAURI_SIGNING_PRIVATE_KEY = "$env:USERPROFILE\.tauri\murmur-updater.key"
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = Get-Content "$env:USERPROFILE\.tauri\murmur-updater.password" -Raw
npm run build
```

Losing that key means existing installs cannot verify future updates, so back it up. Rotating it requires a new manual install of a build carrying the new public key.

## Importing your Wispr Flow dictionary

```bash
python scripts/import_wispr.py     # reads %APPDATA%\Wispr Flow\flow.sqlite -> Murmur dictionary
```

Copies every live Wispr Flow dictionary entry (phrase plus replacement) into Murmur, skipping
duplicates. The script reads a copy of the Wispr database, so it works whether or not Wispr Flow is
running.

## Troubleshooting

- **The hotkey does nothing in one app.** A normal-privilege keyboard hook cannot see input while an
  administrator-elevated window has focus. Run Murmur elevated if you dictate there.
- **Ctrl + Win starts Wispr Flow instead of Murmur.** Murmur defaults to Ctrl + Shift. Pick a
  different combination in Settings if you use both.
- **The hotkey stops responding after a lock screen or UAC prompt.** In 0.1.16 and later the hook
  resyncs modifier state every 500 ms, drops a dictation whose chord was already released, and
  refreshes the keyboard hook every 30 seconds, so it should recover within a few seconds. If it still
  does not respond, quit Murmur from the tray and launch it again, or run Murmur elevated when the
  focused window is elevated.
- **AI cleanup is slow.** Murmur waits at most 6 seconds, then inserts the local transcript unchanged.
- **The pinned taskbar icon shows an old icon after an update.** Unpin and re-pin it, or restart
  Explorer, to refresh the Windows icon cache.

## Known limits

- The hotkey is a low-level keyboard hook in a normal-privilege process: it cannot see input while an
  administrator-elevated window has focus (run Murmur elevated if you dictate there).
- One language per session by design; auto-detect picks from en/ru/uk using the first ~1 s of speech.
- No meeting notetaker, calendar, screen context or cloud sync.
- Windows only (Win32 hook, SendInput, cpal/WASAPI). The engine is portable; the shell is not.
- Model files must be fetched separately (`scripts/fetch_models.py`); they are not stored in git.

## Credits

- [tinyasr](https://github.com/dkaraush/tinyasr) by dkaraush (Apache-2.0); models trained on YODAS v3
  (CC BY 3.0), Silero VAD (MIT).
- Tauri v2, cpal, rusqlite, arboard, hound, ureq, windows-rs.
- UI fonts: Space Grotesk and JetBrains Mono (SIL Open Font License 1.1), bundled under `ui/fonts/`.

## License

MIT. See [LICENSE](LICENSE). Vendored tinyasr keeps its own Apache-2.0 LICENSE.
