// Tiny CDP driver for the Murmur WebView (Node 22+ global WebSocket).
// usage: node scripts/cdp.mjs <port> <title-substring> shot <out.png> [width] [height] [scale]
//        node scripts/cdp.mjs <port> <title-substring> eval "<expression>"
import fs from "node:fs";

const [, , port, match, cmd, ...args] = process.argv;
if (!port || !match || !cmd) {
  console.error("usage: node cdp.mjs <port> <title-substring> shot|eval ...");
  process.exit(2);
}
const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const page = list.find((p) => p.type === "page" && p.title === match) || list.find((p) => p.type === "page" && p.title.includes(match));
if (!page) {
  console.error("no page matching", match, "have:", list.map((p) => p.title));
  process.exit(1);
}
const ws = new WebSocket(page.webSocketDebuggerUrl);
let id = 0;
const pending = new Map();
ws.addEventListener("message", (ev) => {
  const msg = JSON.parse(ev.data);
  if (msg.id && pending.has(msg.id)) {
    pending.get(msg.id)(msg);
    pending.delete(msg.id);
  }
});
await new Promise((res, rej) => {
  ws.addEventListener("open", res);
  ws.addEventListener("error", rej);
});
function send(method, params = {}) {
  const myId = ++id;
  return new Promise((res) => {
    pending.set(myId, res);
    ws.send(JSON.stringify({ id: myId, method, params }));
  });
}

if (cmd === "shot") {
  const out = args[0] || "shot.png";
  const width = Number(args[1] || 1150);
  const height = Number(args[2] || 780);
  const scale = Number(args[3] || 1.25);
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false });
  await new Promise((r) => setTimeout(r, 250));
  const shot = await send("Page.captureScreenshot", { format: "png", fromSurface: true });
  if (shot.result && shot.result.data) {
    fs.writeFileSync(out, Buffer.from(shot.result.data, "base64"));
    console.log("wrote", out);
  } else {
    console.log("screenshot failed", JSON.stringify(shot).slice(0, 400));
  }
  await send("Emulation.clearDeviceMetricsOverride");
} else if (cmd === "eval") {
  const expr = args.join(" ");
  const r = await send("Runtime.evaluate", { expression: expr, returnByValue: true, awaitPromise: true });
  if (r.result && r.result.exceptionDetails) {
    console.log("EXCEPTION", JSON.stringify(r.result.exceptionDetails).slice(0, 800));
  } else {
    console.log(JSON.stringify(r.result && r.result.result ? r.result.result.value : r, null, 1).slice(0, 8000));
  }
} else {
  console.error("unknown command", cmd);
  process.exit(2);
}
ws.close();
