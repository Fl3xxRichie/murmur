/* Murmur hub – vanilla JS over the Tauri global API */
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);

let settings = null;
let engine = null;
let stats = null;
let history = [];
let dictionary = [];
let snippets = [];
let currentAudio = null;
let currentAudioBtn = null;
let searchTimer = null;

// The webview can finish loading before Tauri's setup() has managed AppState; retry briefly.
async function call(cmd, args) {
  let lastErr;
  for (let i = 0; i < 80; i++) {
    try {
      return await invoke(cmd, args);
    } catch (e) {
      lastErr = e;
      if (!String(e).includes("state not managed")) throw e;
      await new Promise((r) => setTimeout(r, 150));
    }
  }
  throw lastErr;
}

// ------------------------------- svg icons -------------------------------
// Static inline SVG only — all transcript/user text is inserted with textContent.
const ICONS = {
  play: '<svg viewBox="0 0 24 24"><path d="M8 5.5v13l11-6.5-11-6.5z"/></svg>',
  stop: '<svg viewBox="0 0 24 24"><rect x="7" y="7" width="10" height="10" rx="1.5"/></svg>',
  edit: '<svg viewBox="0 0 24 24"><path d="M4 20h4L18.5 9.5a2.1 2.1 0 0 0-3-3L5 17v3z"/><path d="M13.5 6.5l3 3"/></svg>',
  copy: '<svg viewBox="0 0 24 24"><rect x="9" y="9" width="11" height="11" rx="2.5"/><path d="M5 15V6.5A2.5 2.5 0 0 1 7.5 4H15"/></svg>',
  trash: '<svg viewBox="0 0 24 24"><path d="M4.5 7h15M9.5 7V4.8h5V7M7 7l.8 12h8.4L17 7"/></svg>',
};

function el(tag, cls, text) {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text !== undefined) n.textContent = text;
  return n;
}

function toast(msg) {
  const t = $("toast");
  t.textContent = msg;
  t.classList.add("show");
  clearTimeout(toast._t);
  toast._t = setTimeout(() => t.classList.remove("show"), 1400);
}

function fmtTime(ts) {
  return new Date(ts).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
}

function fmtDay(ts) {
  const d = new Date(ts);
  const now = new Date();
  const sameDay = (a, b) =>
    a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
  if (sameDay(d, now)) return "Today";
  const y = new Date(now);
  y.setDate(now.getDate() - 1);
  if (sameDay(d, y)) return "Yesterday";
  return d.toLocaleDateString(undefined, { month: "long", day: "numeric", year: "numeric" });
}

function fmtDuration(ms) {
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ${s % 60}s`;
  return `${Math.floor(m / 60)}h ${m % 60}m`;
}

const HOTKEY_LABELS = {
  "ctrl+shift": "Ctrl + Shift",
  "ctrl+win": "Ctrl + Win",
  "ctrl+alt": "Ctrl + Alt",
  "alt+shift": "Alt + Shift",
};
const DEFAULT_HOTKEY = "ctrl+shift";

function hotkeyKeys() {
  return (settings.hotkey || DEFAULT_HOTKEY).split("+").map((k) => {
    if (k === "ctrl") return "Ctrl";
    if (k === "win") return "Win";
    if (k === "shift") return "Shift";
    if (k === "alt") return "Alt";
    return k;
  });
}

function hotkeyMarkup() {
  return hotkeyKeys().map((k) => `<kbd>${k}</kbd>`).join('<span class="plus">+</span>');
}

// ------------------------------- navigation -------------------------------
document.querySelectorAll(".nav-item").forEach((btn) => {
  btn.addEventListener("click", () => showPage(btn.dataset.page));
});

function showPage(name) {
  document.querySelectorAll(".nav-item").forEach((b) => b.classList.toggle("active", b.dataset.page === name));
  document.querySelectorAll(".page").forEach((p) => p.classList.toggle("active", p.id === `page-${name}`));
  $("content").scrollTop = 0;
}

// ------------------------------- engine -------------------------------
function renderEngine() {
  const dot = $("engineDot");
  const label = $("engineLabel");
  const card = $("engineCard");
  dot.className = "dot";
  if (engine && engine.ready) {
    dot.classList.add("ok");
    label.textContent = "Local engine · ready";
    card.title = `Models: ${(engine.langs || []).join(", ")}`;
  } else if (engine && engine.error) {
    dot.classList.add("err");
    label.textContent = "Engine error";
    card.title = engine.error;
  } else {
    dot.classList.add("loading");
    label.textContent = "Loading engine…";
  }
  $("hotkeyHint").innerHTML = hotkeyMarkup();
  if (settings) {
    $("aboutLine").textContent =
      "Murmur 0.1.8 · tinyasr (Apache-2.0) · offline" +
      (engine && engine.langs && engine.langs.length ? ` · models: ${engine.langs.join(", ")}` : "");
  }
}

// ------------------------------- stats + feed -------------------------------
function renderStats() {
  const row = $("statsRow");
  row.innerHTML = "";
  if (!stats) return;
  const cards = [
    { label: "Words dictated", value: stats.total_words.toLocaleString(), hint: `${stats.total_dictations.toLocaleString()} dictations` },
    { label: "Today", value: stats.words_today.toLocaleString(), hint: `${stats.dictations_today} dictations today` },
    { label: "Avg. response", value: `${stats.avg_ms}`, unit: "ms", hint: "release → inserted" },
    { label: "Speech", value: fmtDuration(stats.total_duration_ms), hint: "total recorded" },
  ];
  for (const c of cards) {
    const card = el("div", "stat");
    const v = el("div", "stat-value", c.value);
    if (c.unit) {
      const u = el("span", "unit", c.unit);
      v.appendChild(u);
    }
    card.appendChild(v);
    card.appendChild(el("div", "stat-label", c.label));
    card.appendChild(el("div", "stat-hint", c.hint));
    row.appendChild(card);
  }
}

function actionBtn(icon, title, handler, cls) {
  const b = el("button", "icon-btn" + (cls ? " " + cls : ""));
  b.innerHTML = ICONS[icon];
  b.title = title;
  b.addEventListener("click", handler);
  return b;
}

function renderFeed() {
  const feed = $("feed");
  feed.innerHTML = "";
  if (!history.length) {
    const e = el("div", "empty");
    const strong = el("strong", null, $("searchInput").value.trim() ? "No matches" : "No dictations yet");
    e.appendChild(strong);
    e.appendChild(
      document.createTextNode(
        $("searchInput").value.trim()
          ? "Try another word or clear the search."
          : `Hold ${HOTKEY_LABELS[settings ? settings.hotkey : DEFAULT_HOTKEY] || "Ctrl + Shift"} and start talking. Transcripts appear here, on this device.`
      )
    );
    feed.appendChild(e);
    return;
  }
  let lastDay = null;
  for (const h of history) {
    const day = fmtDay(h.ts);
    if (day !== lastDay) {
      feed.appendChild(el("div", "day-label", day));
      lastDay = day;
    }
    const card = el("article", "dict");
    const shown = h.edited && h.edited.trim() ? h.edited : h.text || h.raw || "";
    card.appendChild(el("div", "dict-text", shown));

    const meta = el("div", "dict-meta");
    meta.appendChild(el("span", "chip", h.app || "unknown"));
    meta.appendChild(el("span", null, fmtTime(h.ts)));
    meta.appendChild(el("span", "meta-dot", "·"));
    meta.appendChild(el("span", null, `${h.ms} ms`));
    meta.appendChild(el("span", "meta-dot", "·"));
    meta.appendChild(el("span", null, `${h.words} words`));
    if (h.lang) {
      meta.appendChild(el("span", "meta-dot", "·"));
      meta.appendChild(el("span", null, h.lang.toUpperCase()));
    }

    if (h.edited && h.edited.trim()) {
      meta.appendChild(el("span", "edited-tag", "edited"));
    }

    const actions = el("div", "dict-actions");
    if (h.audio) {
      actions.appendChild(actionBtn("play", "Play audio", () => playAudio(h, actions.firstChild)));
    }
    actions.appendChild(actionBtn("edit", "Edit transcript", () => startEdit(card, h)));
    actions.appendChild(
      actionBtn("copy", "Copy transcript", async () => {
        const text = h.edited && h.edited.trim() ? h.edited : h.text || h.raw || "";
        await call("copy_text", { text });
        toast("Copied to clipboard");
      })
    );
    actions.appendChild(
      actionBtn("trash", "Delete", async () => {
        await call("delete_history", { id: h.id });
        if (currentAudio) {
          currentAudio.pause();
          currentAudio = null;
        }
        await refreshHistory();
      }, "danger")
    );
    meta.appendChild(actions);
    card.appendChild(meta);
    feed.appendChild(card);
  }
}

function startEdit(card, h) {
  if (card.querySelector(".edit-box")) return;
  const current = h.edited && h.edited.trim() ? h.edited : h.text || h.raw || "";
  const textDiv = card.querySelector(".dict-text");
  const meta = card.querySelector(".dict-meta");
  textDiv.style.display = "none";

  const box = el("div", "edit-box");
  const ta = el("textarea", "edit-area");
  ta.value = current;
  ta.rows = Math.max(2, Math.min(10, Math.ceil(current.length / 70)));
  const row = el("div", "edit-row");
  const save = el("button", "btn primary small", "Save");
  const cancel = el("button", "btn small", "Cancel");
  const label = el("label", "edit-learn");
  const cb = el("input");
  cb.type = "checkbox";
  cb.checked = true;
  label.appendChild(cb);
  label.appendChild(document.createTextNode(" Learn corrections into Dictionary"));
  row.appendChild(save);
  row.appendChild(cancel);
  row.appendChild(el("span", "flexsp"));
  row.appendChild(label);
  box.appendChild(ta);
  box.appendChild(row);
  card.insertBefore(box, meta);
  ta.focus();
  ta.setSelectionRange(ta.value.length, ta.value.length);

  cancel.addEventListener("click", () => {
    box.remove();
    textDiv.style.display = "";
  });
  save.addEventListener("click", async () => {
    try {
      const res = await call("edit_history", { id: h.id, text: ta.value, learn: cb.checked });
      await refreshHistory();
      if (res && res.added && res.added.length) {
        toast(`Saved · learned ${res.added.length}: ${res.added.slice(0, 3).join(", ")}`);
      } else {
        toast("Transcript saved");
      }
      dictionary = await call("list_dictionary");
      renderDictionary();
    } catch (e) {
      toast("Edit failed: " + e);
    }
  });
}

async function playAudio(h, btn) {
  if (currentAudio && currentAudioBtn === btn) {
    currentAudio.pause();
    currentAudio = null;
    btn.classList.remove("playing");
    btn.innerHTML = ICONS.play;
    currentAudioBtn = null;
    return;
  }
  if (currentAudio) {
    currentAudio.pause();
    if (currentAudioBtn) {
      currentAudioBtn.classList.remove("playing");
      currentAudioBtn.innerHTML = ICONS.play;
    }
  }
  const b64 = await call("get_audio", { id: h.id });
  if (!b64) {
    toast("Audio not found");
    return;
  }
  const audio = new Audio("data:audio/wav;base64," + b64);
  currentAudio = audio;
  currentAudioBtn = btn;
  btn.classList.add("playing");
  btn.innerHTML = ICONS.stop;
  audio.onended = () => {
    btn.classList.remove("playing");
    btn.innerHTML = ICONS.play;
    if (currentAudio === audio) {
      currentAudio = null;
      currentAudioBtn = null;
    }
  };
  audio.play().catch(() => toast("Could not play audio"));
}

async function refreshHistory() {
  const q = $("searchInput").value.trim();
  const [h, s] = await Promise.all([
    call("list_history", { query: q || null }),
    call("get_stats"),
  ]);
  history = h;
  stats = s;
  renderStats();
  renderFeed();
}

// ------------------------------- dictionary / snippets -------------------------------
function renderList(containerId, items, kind) {
  const box = $(containerId);
  box.innerHTML = "";
  if (!items.length) {
    const e = el("div", "empty");
    e.appendChild(el("strong", null, kind === "dict" ? "No dictionary words yet" : "No snippets yet"));
    e.appendChild(
      document.createTextNode(
        kind === "dict"
          ? "Add names, products and jargon above. They bias the recognizer so the speech model hears them right."
          : "Add a spoken trigger and what it should expand to. “my email” → your address, “my signature” → your block."
      )
    );
    box.appendChild(e);
    return;
  }
  for (const item of items) {
    const row = el("div", "row" + (item.enabled ? "" : " disabled"));
    const main = el("div", "row-main");
    main.appendChild(el("div", "row-title", kind === "dict" ? item.phrase : item.trigger));
    const sub = el("div", "row-sub");
    const text = kind === "dict" ? item.replacement : item.expansion;
    if (text) {
      sub.appendChild(el("span", "arrow", "→"));
      sub.appendChild(document.createTextNode(text));
    } else {
      sub.textContent = kind === "dict" ? "Recognition only — no replacement" : "No expansion set";
    }
    main.appendChild(sub);
    row.appendChild(main);

    const sw = el("label", "switch");
    const cb = el("input");
    cb.type = "checkbox";
    cb.checked = !!item.enabled;
    cb.addEventListener("change", async () => {
      if (kind === "dict") {
        dictionary = await call("update_dictionary", {
          id: item.id,
          phrase: item.phrase,
          replacement: item.replacement,
          enabled: cb.checked,
        });
      } else {
        snippets = await call("update_snippet", {
          id: item.id,
          trigger: item.trigger,
          expansion: item.expansion,
          enabled: cb.checked,
        });
      }
      renderList(containerId, kind === "dict" ? dictionary : snippets, kind);
    });
    sw.appendChild(cb);
    sw.appendChild(el("span", "track"));
    row.appendChild(sw);

    row.appendChild(
      actionBtn("trash", "Delete", async () => {
        if (kind === "dict") {
          dictionary = await call("delete_dictionary", { id: item.id });
        } else {
          snippets = await call("delete_snippet", { id: item.id });
        }
        renderList(containerId, kind === "dict" ? dictionary : snippets, kind);
      }, "danger")
    );
    box.appendChild(row);
  }
}

function renderDictionary() {
  renderList("dictList", dictionary, "dict");
}
function renderSnippets() {
  renderList("snipList", snippets, "snippet");
}

$("dictForm").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const phrase = $("dictPhrase").value.trim();
  if (!phrase) return;
  try {
    dictionary = await call("add_dictionary", { phrase, replacement: $("dictReplacement").value.trim() });
    $("dictPhrase").value = "";
    $("dictReplacement").value = "";
    renderDictionary();
    $("dictPhrase").focus();
  } catch (e) {
    toast(String(e));
  }
});

$("snipForm").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const trigger = $("snipTrigger").value.trim();
  if (!trigger) return;
  try {
    snippets = await call("add_snippet", { trigger, expansion: $("snipExpansion").value.trim() });
    $("snipTrigger").value = "";
    $("snipExpansion").value = "";
    renderSnippets();
    $("snipTrigger").focus();
  } catch (e) {
    toast(String(e));
  }
});

// ------------------------------- style page -------------------------------
function renderStyle() {
  document.querySelectorAll(".style-card").forEach((c) => {
    c.classList.toggle("selected", c.dataset.style === settings.style);
  });
  $("setCleanupEnabled").checked = !!settings.cleanup_enabled;
  $("cleanupFields").classList.toggle("disabled", !settings.cleanup_enabled);
  $("setCleanupBase").value = settings.cleanup_base_url || "";
  $("setCleanupKey").value = settings.cleanup_api_key || "";
  $("setCleanupModel").value = settings.cleanup_model || "";
  $("setCleanupPrompt").value = settings.cleanup_prompt || "";
  $("setCleanupReasoning").value = settings.cleanup_reasoning_effort || "";
}

document.querySelectorAll(".style-card").forEach((c) => {
  c.addEventListener("click", async () => {
    settings.style = c.dataset.style;
    renderStyle();
    await persist();
    toast(`Style set to ${c.querySelector(".style-name").textContent}`);
  });
});

function bindCleanupField(id, key) {
  $(id).addEventListener("change", async () => {
    settings[key] = $(id).value;
    await persist();
  });
}
bindCleanupField("setCleanupBase", "cleanup_base_url");
bindCleanupField("setCleanupKey", "cleanup_api_key");
bindCleanupField("setCleanupModel", "cleanup_model");
bindCleanupField("setCleanupPrompt", "cleanup_prompt");
bindCleanupField("setCleanupReasoning", "cleanup_reasoning_effort");
$("setCleanupEnabled").addEventListener("change", async () => {
  settings.cleanup_enabled = $("setCleanupEnabled").checked;
  renderStyle();
  await persist();
});

// ------------------------------- settings page -------------------------------
function renderSettings() {
  $("setHotkey").value = settings.hotkey;
  $("setLanguage").value = settings.language;
  $("setContext").checked = !!settings.context_aware;
  $("setRestore").checked = !!settings.restore_clipboard;
  $("setSaveAudio").checked = !!settings.save_audio;
  $("setSounds").checked = !!settings.sounds;
  $("setLowCpu").checked = !!settings.low_cpu;
  $("setVoiceCommands").checked = !!settings.voice_commands;
  $("setAutostart").checked = !!settings.autostart;
  $("setAutoLearn").checked = settings.auto_learn !== false;
  document.querySelectorAll("#setInsert button").forEach((b) => {
    b.classList.toggle("active", b.dataset.value === settings.insert_method);
  });
  document.querySelectorAll("#setOverlaySize button").forEach((b) => {
    b.classList.toggle("active", b.dataset.value === (settings.overlay_size || "small"));
  });
  if (engine && engine.model_dir) {
    $("dataDirSub").textContent = `History, settings and recorded audio live in the app data folder. Models: ${engine.model_dir}`;
  }
  renderAppStyles();
}

// --------------------------- per-app styles ---------------------------
function renderAppStyles() {
  const list = $("appStyleList");
  if (!list) return;
  list.innerHTML = "";
  const rules = settings.app_styles || [];
  if (!rules.length) {
    list.appendChild(el("div", "empty-hint", "No per-app styles yet — everything uses the style above."));
  }
  rules.forEach((rule, idx) => {
    const row = el("div", "app-style-row");
    const inp = el("input", "app-style-app");
    inp.type = "text";
    inp.spellcheck = false;
    inp.placeholder = "App or window title, e.g. Telegram, Gmail, Slack";
    inp.value = rule.app || "";
    inp.addEventListener("change", async () => {
      settings.app_styles[idx].app = inp.value.trim();
      await persist();
    });
    const sel = el("select", "select app-style-select");
    for (const [v, label] of [["formal", "Formal"], ["casual", "Casual"], ["very_casual", "Very casual"]]) {
      const o = el("option");
      o.value = v;
      o.textContent = label;
      sel.appendChild(o);
    }
    sel.value = rule.style || "formal";
    sel.addEventListener("change", async () => {
      settings.app_styles[idx].style = sel.value;
      await persist();
    });
    const del = el("button", "icon-btn danger");
    del.title = "Remove rule";
    del.innerHTML = ICONS.trash;
    del.addEventListener("click", async () => {
      settings.app_styles.splice(idx, 1);
      renderAppStyles();
      await persist();
    });
    row.appendChild(inp);
    row.appendChild(sel);
    row.appendChild(del);
    list.appendChild(row);
  });
}

$("btnAddAppStyle").addEventListener("click", async () => {
  settings.app_styles = settings.app_styles || [];
  settings.app_styles.push({ app: "", style: "formal" });
  renderAppStyles();
  await persist();
});

$("setHotkey").addEventListener("change", async () => {
  settings.hotkey = $("setHotkey").value;
  await persist();
  renderEngine();
  toast("Hotkey updated");
});
$("setLanguage").addEventListener("change", async () => {
  settings.language = $("setLanguage").value;
  await persist();
});
document.querySelectorAll("#setInsert button").forEach((b) => {
  b.addEventListener("click", async () => {
    settings.insert_method = b.dataset.value;
    renderSettings();
    await persist();
  });
});
document.querySelectorAll("#setOverlaySize button").forEach((b) => {
  b.addEventListener("click", async () => {
    settings.overlay_size = b.dataset.value;
    renderSettings();
    await persist();
  });
});

function bindToggle(id, key) {
  $(id).addEventListener("change", async () => {
    settings[key] = $(id).checked;
    await persist();
  });
}
bindToggle("setContext", "context_aware");
bindToggle("setRestore", "restore_clipboard");
bindToggle("setSaveAudio", "save_audio");
bindToggle("setSounds", "sounds");
bindToggle("setLowCpu", "low_cpu");
bindToggle("setVoiceCommands", "voice_commands");
bindToggle("setAutostart", "autostart");
bindToggle("setAutoLearn", "auto_learn");

$("btnOpenData").addEventListener("click", () => call("open_data_dir"));
$("btnClearHistory").addEventListener("click", async () => {
  if (!confirm("Delete every transcript and recording? This cannot be undone.")) return;
  await call("clear_history");
  await refreshHistory();
  toast("History cleared");
});

// ------------------------------- misc -------------------------------
$("searchInput").addEventListener("input", () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(refreshHistory, 160);
});

async function persist() {
  try {
    settings = await call("save_settings", { newSettings: settings });
  } catch (e) {
    toast(`Could not save: ${e}`);
  }
}

// ------------------------------- boot -------------------------------
async function init() {
  settings = await call("get_settings");
  engine = await call("get_engine_status");
  renderEngine();
  renderSettings();
  renderStyle();
  renderDictionary();
  renderSnippets();
  await refreshHistory();
  await Promise.all([
    call("list_dictionary").then((d) => { dictionary = d; renderDictionary(); }),
    call("list_snippets").then((s) => { snippets = s; renderSnippets(); }),
  ]);

  await listen("history-changed", () => { refreshHistory(); });
  await listen("engine-ready", (e) => { engine = e.payload; renderEngine(); renderSettings(); });
  await listen("engine-error", (e) => { engine = { ready: false, error: e.payload, langs: [], model_dir: engine ? engine.model_dir : "" }; renderEngine(); toast("Engine error — see Settings"); });

  if (!engine || (!engine.ready && !engine.error)) {
    const poll = setInterval(async () => {
      try {
        const e = await invoke("get_engine_status");
        if (e.ready || e.error) {
          engine = e;
          renderEngine();
          renderSettings();
          clearInterval(poll);
        }
      } catch (_) {}
    }, 700);
  }
}

init().catch((e) => {
  console.error(e);
  document.body.appendChild(el("div", "empty", "Failed to start: " + e));
});
