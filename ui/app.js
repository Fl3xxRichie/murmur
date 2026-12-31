/* Murmur hub - vanilla JS over the Tauri global API */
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
// Static inline SVG only. All transcript/user text is inserted with textContent.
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
  document.querySelectorAll(".about-hotkey").forEach((n) => { n.innerHTML = hotkeyMarkup(); });
  if (settings) {
    $("aboutLine").textContent =
      "Murmur 0.1.19 · tinyasr (Apache-2.0) · offline" +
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
    card.appendChild(el("div", "stat-label", c.label));
    const v = el("div", "stat-value", c.value);
    if (c.unit) {
      const u = el("span", "unit", c.unit);
      v.appendChild(u);
    }
    card.appendChild(v);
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
      sub.textContent = kind === "dict" ? "Recognition only (no replacement)" : "No expansion set";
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
const APPS = {
  whatsapp: { name: "WhatsApp", color: "#25d366", svg: '<svg viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3.5a8.5 8.5 0 0 0-7.4 12.7L3.5 20.5l4.4-1.1A8.5 8.5 0 1 0 12 3.5z"/><path d="M9 8.8c.2 2.2.9 3.7 2.2 5 1.2 1.2 2.8 1.8 4.6 2 .4 0 .8-.3.9-.7l.2-1-2.3-1-.8.8c-1-.5-1.8-1.3-2.3-2.3l.8-.8-1-2.3-1 .2c-.5.1-.8.5-.8.9z"/></svg>' },
  telegram: { name: "Telegram", color: "#2aabee", svg: '<svg viewBox="0 0 24 24" fill="#fff"><path d="M20.6 4.3 3.6 10.9c-.8.3-.8 1.4 0 1.7l4 1.3 1.5 4.7c.2.7 1.1.9 1.6.4l2.2-2.2 4.1 3c.6.4 1.4.1 1.6-.6l3-13.5c.2-.9-.7-1.6-1-1.4zM9.6 13.6l8.1-5.6-6.6 6.8-.3 3-1.2-4.2z"/></svg>' },
  discord: { name: "Discord", color: "#5865f2", svg: '<svg viewBox="0 0 24 24" fill="#fff"><path d="M8.6 5.6a13 13 0 0 1 6.8 0c1.7.3 3.2.9 4 1.4 1 1.7 1.7 4 2 6.6-.9 1.6-2.3 3-4 3.8l-.9-1.6c.5-.2 1-.5 1.4-.9-2 1.1-4.5 1.1-6.5 0 .4.4.9.7 1.4.9l-.9 1.6c-1.7-.8-3.1-2.2-4-3.8.3-2.6 1-4.9 2-6.6.8-.5 2.3-1.1 4-1.4zM9.5 12.6a1 1 0 1 0 0-2 1 1 0 0 0 0 2zm5 0a1 1 0 1 0 0-2 1 1 0 0 0 0 2z"/></svg>' },
  instagram: { name: "Instagram", color: "#c13584", svg: '<svg viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.9" stroke-linecap="round"><rect x="4" y="4" width="16" height="16" rx="4.5"/><circle cx="12" cy="12" r="3.6"/><circle cx="16.6" cy="7.4" r="0.6" fill="#fff"/></svg>' },
  messenger: { name: "Messenger", color: "#0084ff", svg: '<svg viewBox="0 0 24 24" fill="#fff"><path d="M12 4c-4.6 0-8 3.2-8 7.2 0 2.3 1.2 4.3 3 5.7v2.9l2.7-1.5c.7.2 1.5.3 2.3.3 4.6 0 8-3.2 8-7.2S16.6 4 12 4zm-2.4 8.6-2.2-1.4 4.6-3.4-1 4z"/></svg>' },
  slack: { name: "Slack", color: "#4a154b", svg: '<svg viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="2.1" stroke-linecap="round"><path d="M9 5v14M15 5v14M5 9h14M5 15h14"/></svg>' },
  teams: { name: "Teams", color: "#5059c9", svg: '<svg viewBox="0 0 24 24" fill="#fff"><path d="M4 6h9v3.2H9.6V18H7.4V9.2H4z"/><circle cx="16.5" cy="8" r="2.2"/><path d="M12.8 11.2h7.2v4.4c0 1.6-1.2 2.6-2.7 2.6-1.4 0-2.4-.7-2.7-1.9h-1.8z"/></svg>' },
  gmail: { name: "Gmail", color: "#ea4335", svg: '<svg viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="6" width="17" height="12" rx="2.5"/><path d="M4.5 7.5 12 13l7.5-5.5"/></svg>' },
  outlook: { name: "Outlook", color: "#0f6cbd", svg: '<svg viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.9" stroke-linejoin="round"><rect x="4" y="6" width="16" height="12" rx="2.5"/><path d="M8 9.5 12 13l4-3.5"/></svg>' },
  x: { name: "X", color: "#111827", svg: '<svg viewBox="0 0 24 24" fill="#fff"><path d="M5 5h3.6l4 5.5L17 5h2l-5.4 6.4L19.5 19h-3.6l-4.2-5.8L6.8 19H4.8l5.7-6.8z"/></svg>' },
  linkedin: { name: "LinkedIn", color: "#0a66c2", svg: '<svg viewBox="0 0 24 24" fill="#fff"><path d="M6.5 9.5h2.6V18H6.5zM7.8 5.6a1.5 1.5 0 1 1 0 3 1.5 1.5 0 0 1 0-3zM11 9.5h2.5v1.2c.5-.8 1.4-1.4 2.6-1.4 2 0 3 1.3 3 3.6V18h-2.6v-4.6c0-1.1-.4-1.8-1.4-1.8-1 0-1.6.7-1.6 1.8V18H11z"/></svg>' },
  notion: { name: "Notion", color: "#37352f", svg: '<svg viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.9" stroke-linejoin="round"><rect x="4.5" y="4.5" width="15" height="15" rx="2.4"/><path d="M9 16V8l6 8V8"/></svg>' },
  chatgpt: { name: "ChatGPT", color: "#10a37f", svg: '<svg viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.7" stroke-linejoin="round"><path d="M12 4.5 18.5 8.2v7.6L12 19.5 5.5 15.8V8.2z"/><path d="M12 4.5v15M5.5 8.2l13 7.6M18.5 8.2 5.5 15.8"/></svg>' },
  claude: { name: "Claude", color: "#d97757", svg: '<svg viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.9" stroke-linecap="round"><path d="M12 4v16M4 12h16M6.3 6.3l11.4 11.4M17.7 6.3 6.3 17.7"/></svg>' },
  gemini: { name: "Gemini", color: "#4285f4", svg: '<svg viewBox="0 0 24 24" fill="#fff"><path d="M12 3c.8 4.8 3.2 7.2 9 9-5.8 1.8-8.2 4.2-9 9-.8-4.8-3.2-7.2-9-9 5.8-1.8 8.2-4.2 9-9z"/></svg>' },
};
const SG_IDS = ["personal", "work", "email", "other"];
const SG_LABEL = { global: "Everything else", personal: "Personal messages", work: "Work messages", email: "Email", other: "Other" };
const SG_DESC = {
  global: "Applies to every app that has no group of its own.",
  personal: "This style applies in personal messengers.",
  work: "This style applies in work apps.",
  email: "This style applies in email apps.",
  other: "This style applies in the apps you add here.",
};
let sgActive = "global";
let sgPickerOpen = false;

function sgEnsureGroups() {
  if (!Array.isArray(settings.style_groups) || !settings.style_groups.length) {
    settings.style_groups = [
      { id: "personal", apps: [], style: "casual" },
      { id: "work", apps: [], style: "formal" },
      { id: "email", apps: [], style: "formal" },
      { id: "other", apps: [], style: "formal" },
    ];
  }
  for (const id of SG_IDS) {
    if (!settings.style_groups.some((g) => g.id === id)) {
      settings.style_groups.push({ id, apps: [], style: "formal" });
    }
  }
}
function sgGroup() {
  sgEnsureGroups();
  return settings.style_groups.find((g) => g.id === sgActive) || null;
}
function sgOwnerOf(id) {
  sgEnsureGroups();
  return settings.style_groups.find((x) => (x.apps || []).includes(id)) || null;
}
function activeStyleValue() {
  if (sgActive === "global") return settings.style;
  const g = sgGroup();
  return g ? g.style : settings.style;
}
function appTile(id, cls) {
  const meta = APPS[id];
  if (meta) {
    return `<span class="${cls} app-tile" style="background:${meta.color}">${meta.svg}</span>`;
  }
  return `<span class="${cls} app-tile app-tile-custom">${(id || "?").slice(0, 1).toUpperCase()}</span>`;
}
function renderSgApps() {
  const box = $("sgApps");
  if (sgActive === "global") {
    box.style.display = "none";
    box.innerHTML = "";
    return;
  }
  box.style.display = "flex";
  const g = sgGroup();
  box.innerHTML = "";
  (g.apps || []).forEach((id, idx) => {
    const chip = el("div", "sg-chip");
    chip.innerHTML = appTile(id, "sg-tile");
    chip.appendChild(el("span", "sg-chip-name", APPS[id] ? APPS[id].name : id));
    const x = el("button", "sg-chip-x", "\u00d7");
    x.title = "Remove from this group";
    x.addEventListener("click", async () => {
      g.apps.splice(idx, 1);
      renderStyle();
      await persist();
    });
    chip.appendChild(x);
    box.appendChild(chip);
  });
  const add = el("button", "sg-add", "+");
  add.id = "btnSgAdd";
  add.title = "Add an app to this group";
  add.addEventListener("click", () => {
    sgPickerOpen = !sgPickerOpen;
    renderStyle();
  });
  box.appendChild(add);
  if (sgPickerOpen) {
    const picker = el("div", "sg-picker");
    Object.keys(APPS)
      .filter((id) => !sgOwnerOf(id))
      .forEach((id) => {
        const b = el("button", "sg-app-btn");
        b.innerHTML = appTile(id, "sg-tile") + `<span>${APPS[id].name}</span>`;
        b.addEventListener("click", async () => {
          g.apps.push(id);
          sgPickerOpen = false;
          renderStyle();
          await persist();
        });
        picker.appendChild(b);
      });
    const customRow = el("div", "sg-custom-row");
    const inp = el("input", "sg-custom-input");
    inp.type = "text";
    inp.placeholder = "Other app name or window title\u2026";
    inp.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        ok.click();
      }
    });
    const ok = el("button", "btn small", "Add");
    ok.addEventListener("click", async () => {
      const name = inp.value.trim();
      if (!name) return;
      const id = name.toLowerCase();
      const owner = sgOwnerOf(id);
      if (owner) {
        toast(
          owner.id === sgActive
            ? `${name} is already in this group`
            : `${name} is already in ${SG_LABEL[owner.id] || owner.id}`
        );
        return;
      }
      g.apps.push(id);
      sgPickerOpen = false;
      renderStyle();
      await persist();
    });
    customRow.appendChild(inp);
    customRow.appendChild(ok);
    picker.appendChild(customRow);
    box.appendChild(picker);
  }
}

function renderStyle() {
  sgEnsureGroups();
  if (sgActive !== "global" && !SG_IDS.includes(sgActive)) sgActive = "global";
  document.querySelectorAll(".sg-tab").forEach((t) => {
    t.classList.toggle("active", t.dataset.group === sgActive);
  });
  $("sgDesc").textContent = SG_DESC[sgActive] || SG_DESC.global;
  document.querySelectorAll(".style-card").forEach((c) => {
    c.classList.toggle("selected", c.dataset.style === activeStyleValue());
  });
  renderSgApps();
  $("setCleanupEnabled").checked = !!settings.cleanup_enabled;
  $("cleanupFields").classList.toggle("disabled", !settings.cleanup_enabled);
  $("setCleanupBase").value = settings.cleanup_base_url || "";
  $("setCleanupKey").value = settings.cleanup_api_key || "";
  $("setCleanupModel").value = settings.cleanup_model || "";
  $("setCleanupPrompt").value = settings.cleanup_prompt || "";
  $("setCleanupReasoning").value = settings.cleanup_reasoning_effort || "";
}

document.querySelectorAll(".sg-tab").forEach((t) => {
  t.addEventListener("click", () => {
    sgActive = t.dataset.group;
    sgPickerOpen = false;
    renderStyle();
  });
});

document.querySelectorAll(".style-card").forEach((c) => {
  c.addEventListener("click", async () => {
    const style = c.dataset.style;
    const name = c.querySelector(".style-name").textContent;
    if (sgActive === "global") {
      settings.style = style;
      toast(`Style set to ${name}`);
    } else {
      sgGroup().style = style;
      toast(`${SG_LABEL[sgActive]} \u2192 ${name}`);
    }
    renderStyle();
    await persist();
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
  $("setResolveCorrections").checked = settings.resolve_corrections !== false;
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
}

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
bindToggle("setResolveCorrections", "resolve_corrections");
bindToggle("setAutostart", "autostart");
bindToggle("setAutoLearn", "auto_learn");

$("btnOpenData").addEventListener("click", () => call("open_data_dir"));
$("btnClearHistory").addEventListener("click", async () => {
  if (!confirm("Delete every transcript and recording? This cannot be undone.")) return;
  await call("clear_history");
  await refreshHistory();
  toast("History cleared");
});

// ------------------------------- updates -------------------------------
let updateBusy = false;
let updateTarget = "";
function setUpdateStatus(text, kind) {
  const s = $("updateStatus");
  s.textContent = text;
  s.classList.toggle("ok", kind === "ok");
  s.classList.toggle("err", kind === "err");
}
function setUpdateButtons() {
  $("btnCheckUpdate").disabled = updateBusy;
  $("btnInstallUpdate").disabled = updateBusy;
}
async function setUpdateVersionLabel() {
  try {
    const v = await window.__TAURI__.app.getVersion();
    if (v) {
      $("updateTitle").textContent = `Murmur ${v}`;
      const av = $("aboutVersion");
      if (av) av.textContent = `v${v} · MIT`;
    }
  } catch (_) {}
}
async function checkForUpdates() {
  if (updateBusy) return;
  updateBusy = true;
  setUpdateButtons();
  $("btnInstallUpdate").style.display = "none";
  $("updateNotes").style.display = "none";
  setUpdateStatus("Checking for updates\u2026");
  try {
    const r = await call("check_update");
    if (r.current) $("updateTitle").textContent = `Murmur ${r.current}`;
    if (r.available) {
      updateTarget = r.version || "";
      setUpdateStatus(`Version ${r.version} is available. It installs over ${r.current} and restarts Murmur.`, "ok");
      if (r.notes) {
        $("updateNotes").textContent = r.notes;
        $("updateNotes").style.display = "block";
      }
      $("btnInstallUpdate").style.display = "";
      toast(`Update ${r.version} available`);
    } else {
      setUpdateStatus(`You are up to date on Murmur ${r.current}.`, "ok");
    }
  } catch (e) {
    setUpdateStatus(`Update check failed: ${e}`, "err");
  } finally {
    updateBusy = false;
    setUpdateButtons();
  }
}
async function installUpdate() {
  if (updateBusy) return;
  updateBusy = true;
  setUpdateButtons();
  setUpdateStatus("Starting the download\u2026");
  try {
    await call("install_update");
    setUpdateStatus("Installing the update. Murmur will restart when it finishes.");
  } catch (e) {
    updateBusy = false;
    setUpdateButtons();
    setUpdateStatus(`Update failed: ${e}`, "err");
    toast("Update failed");
  }
}
function onUpdateProgress(e) {
  const p = (e && e.payload) || {};
  const mb = (n) => (Number(n || 0) / 1048576).toFixed(1);
  if (p.phase === "downloading") {
    const total = p.total ? ` of ${mb(p.total)} MB` : "";
    setUpdateStatus(`Downloading Murmur ${updateTarget}: ${mb(p.downloaded)} MB${total}\u2026`);
  } else if (p.phase === "installing") {
    setUpdateStatus("Download finished. Installing the update\u2026");
  }
}
$("btnCheckUpdate").addEventListener("click", checkForUpdates);
$("btnInstallUpdate").addEventListener("click", installUpdate);
// ------------------------------- about -------------------------------
function openProjectLink(link) {
  call("open_link", { link }).catch((e) => toast(String(e)));
}
$("btnAboutGitHub").addEventListener("click", () => openProjectLink("github"));
$("btnAboutIssues").addEventListener("click", () => openProjectLink("issues"));
$("btnAboutLicense").addEventListener("click", () => openProjectLink("license"));
$("btnAboutReleases").addEventListener("click", () => openProjectLink("releases"));
$("btnAboutData").addEventListener("click", () => call("open_data_dir"));
$("btnAboutUpdates").addEventListener("click", () => {
  showPage("settings");
  const status = $("updateStatus");
  if (status) status.scrollIntoView({ block: "center" });
  checkForUpdates();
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
  await listen("engine-error", (e) => { engine = { ready: false, error: e.payload, langs: [], model_dir: engine ? engine.model_dir : "" }; renderEngine(); toast("Engine error. See Settings"); });
  await listen("update-progress", onUpdateProgress);
  await setUpdateVersionLabel();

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
