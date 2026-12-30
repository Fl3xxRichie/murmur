const { listen } = window.__TAURI__.event;
const { invoke } = window.__TAURI__.core;
const pill = document.getElementById("pill");
const sdot = document.getElementById("sdot");
const statusEl = document.getElementById("status");
const appChip = document.getElementById("appChip");
const langChip = document.getElementById("langChip");
const timerEl = document.getElementById("timer");
const escHint = document.getElementById("escHint");
const clip = document.getElementById("clip");
const textEl = document.getElementById("text");
const canvas = document.getElementById("wave");
const ctx = canvas.getContext("2d");

let state = "idle";
let startedAt = 0;
let timerHandle = null;
let targetLevel = 0;
let bars = [0, 0, 0, 0, 0];
let rafHandle = null;

const BAR_PATTERN = [0.55, 0.8, 1.0, 0.8, 0.55];
const dpr = window.devicePixelRatio || 1;
let W = 46, H = 30;
function setCanvasSize(w, h) {
  W = w; H = h;
  canvas.style.width = w + "px";
  canvas.style.height = h + "px";
  canvas.width = Math.round(w * dpr);
  canvas.height = Math.round(h * dpr);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
}
setCanvasSize(46, 30);

function drawWave(t) {
  const w = W, h = H;
  const sc = W / 46;
  ctx.clearRect(0, 0, w, h);
  const gap = 4.4 * sc, bw = 4.6 * sc;
  const total = bars.length * bw + (bars.length - 1) * gap;
  const x0 = (w - total) / 2;
  const grad = ctx.createLinearGradient(0, 2, 0, h - 2);
  grad.addColorStop(0, "#a99cff");
  grad.addColorStop(1, "#38e8c8");
  for (let i = 0; i < bars.length; i++) {
    const wobble = 0.9 + 0.1 * Math.sin(t / 180 + i * 1.7);
    const desired = Math.max(0.1, targetLevel * BAR_PATTERN[i] * wobble);
    bars[i] += (desired - bars[i]) * 0.22;
    const bh = Math.max(3, bars[i] * (h - 6));
    const x = x0 + i * (bw + gap);
    const y = (h - bh) / 2;
    ctx.fillStyle = grad;
    ctx.beginPath();
    ctx.roundRect(x, y, bw, bh, bw / 2);
    ctx.fill();
  }
}

function loop(t) {
  drawWave(t);
  rafHandle = requestAnimationFrame(loop);
}

function startTimer() {
  startedAt = Date.now();
  timerEl.textContent = "0:00";
  stopTimer();
  timerHandle = setInterval(() => {
    const s = Math.floor((Date.now() - startedAt) / 1000);
    timerEl.textContent = `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  }, 100);
}
function stopTimer() {
  if (timerHandle) clearInterval(timerHandle);
  timerHandle = null;
}

function setText(text, placeholder) {
  textEl.textContent = text || placeholder || "";
  textEl.classList.toggle("placeholder", !text);
  textEl.classList.toggle("caret", state === "listening" && !!text);
  requestAnimationFrame(() => { clip.scrollTop = clip.scrollHeight; });
}

function reset() {
  state = "idle";
  targetLevel = 0;
  pill.classList.remove("error", "done");
  sdot.className = "sdot";
  statusEl.textContent = "Ready";
  appChip.hidden = true;
  langChip.hidden = true;
  escHint.style.visibility = "hidden";
  timerEl.textContent = "";
  stopTimer();
  setText("", "");
}

function onState(p) {
  if (!p) return;
  if (p.size) {
    const large = p.size === "large";
    document.body.classList.toggle("large", large);
    setCanvasSize(large ? 62 : 46, large ? 40 : 30);
  }
  switch (p.state) {
    case "listening":
      state = "listening";
      pill.classList.remove("error", "done");
      sdot.className = "sdot";
      statusEl.textContent = "Listening";
      appChip.hidden = !p.app;
      appChip.textContent = p.app || "";
      langChip.hidden = !p.lang;
      langChip.textContent = p.lang || "";
      escHint.style.visibility = "visible";
      if (!timerHandle) startTimer();
      if (!textEl.dataset.hasText) setText("", "Speak now…");
      break;
    case "transcribing":
      state = "transcribing";
      sdot.className = "sdot busy";
      statusEl.textContent = "Finishing";
      stopTimer();
      escHint.style.visibility = "hidden";
      break;
    case "inserting":
      state = "inserting";
      sdot.className = "sdot busy";
      statusEl.textContent = "Inserting";
      if (p.text) { textEl.dataset.hasText = "1"; setText(p.text, ""); }
      break;
    case "done":
      state = "done";
      pill.classList.add("done");
      sdot.className = "sdot ok";
      statusEl.textContent = "Inserted";
      stopTimer();
      timerEl.textContent = p.ms != null ? `${p.ms} ms` : "";
      escHint.style.visibility = "hidden";
      if (p.text) { textEl.dataset.hasText = "1"; setText(p.text, ""); }
      textEl.classList.remove("caret");
      break;
    case "error":
      state = "error";
      pill.classList.add("error");
      sdot.className = "sdot err";
      statusEl.textContent = "Error";
      escHint.style.visibility = "hidden";
      stopTimer();
      timerEl.textContent = "";
      textEl.classList.remove("caret");
      textEl.classList.add("placeholder");
      textEl.textContent = p.message || "Something went wrong";
      break;
    case "cancelled":
    case "idle":
      reset();
      break;
  }
}

listen("overlay-state", (e) => onState(e.payload));
listen("overlay-text", (e) => {
  const t = (e.payload && e.payload.text) || "";
  if (t) {
    textEl.dataset.hasText = "1";
    setText(t, "");
  } else {
    delete textEl.dataset.hasText;
    setText("", "Speak now…");
  }
});
listen("overlay-level", (e) => {
  targetLevel = Math.min(1, Math.max(0, (e.payload && e.payload.level) || 0));
  // decay when no fresh level arrives
  clearTimeout(window.__lvlT);
  window.__lvlT = setTimeout(() => { targetLevel = 0; }, 260);
});

document.getElementById("closeBtn").addEventListener("click", () => {
  invoke("dismiss_overlay");
});

reset();
rafHandle = requestAnimationFrame(loop);
