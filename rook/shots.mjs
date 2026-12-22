#!/usr/bin/env node
// Pictures of the built Rook frontend and of the handoff's first frame, at the
// design's window sizes, to compare them. Run it only as
//   tests/walled node rook/shots.mjs
// (npm ci in rook/app first). It opens no window: Chromium runs headless inside
// the wall, with no network or display, and the pictures land in
// rook/app/node_modules/.rook-shots, one of the wall's writable folders.
import { spawn, spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

if (process.env.ZANMARCHY_WALLED !== "1" || existsSync("/dev/dri") || existsSync("/run/dbus/system_bus_socket")) {
  console.error("rook/shots.mjs: run it as tests/walled node rook/shots.mjs; nothing was started");
  process.exit(2);
}

const rook = dirname(fileURLToPath(import.meta.url));
const app = join(rook, "app");
const out = join(app, "node_modules/.rook-shots");
const dist = join(out, "dist");
mkdirSync(out, { recursive: true });

const build = spawnSync(join(app, "node_modules/.bin/vite"), ["build", "--outDir", dist, "--emptyOutDir"], {
  cwd: app,
  stdio: "inherit",
});
if (build.status !== 0) process.exit(1);

// The app is served with the policy it ships with, so anything the policy
// would block in the real window is missing here too.
const { app: config } = JSON.parse(readFileSync(join(app, "src-tauri/tauri.conf.json"), "utf8"));
// Stands in for Tauri: answers app_version, or fails like a dead backend.
const bridge = `window.__TAURI_INTERNALS__ = { invoke: async (command) => {
  if (command === "app_version" && !location.search.includes("down")) return "0.1.0";
  throw "no backend";
} };`;
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".ttf": "font/ttf" };

const server = createServer((request, response) => {
  const path = normalize(new URL(request.url, "http://localhost").pathname);
  const isDesign = path.startsWith("/design/");
  if (!isDesign) response.setHeader("Content-Security-Policy", config.security.csp);
  try {
    let body;
    if (path === "/bridge.js") body = bridge;
    else body = readFileSync(isDesign ? join(rook, path) : join(dist, path === "/" ? "index.html" : path));
    if (path === "/") body = String(body).replace("<head>", '<head><script src="/bridge.js"></script>');
    response.setHeader("Content-Type", types[path === "/" ? ".html" : extname(path)] ?? "application/octet-stream");
    response.end(body);
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
const origin = `http://127.0.0.1:${server.address().port}`;

const profile = mkdtempSync("/tmp/rook-shots-");
const browser = spawn(
  "chromium",
  ["--headless=new", "--disable-gpu", "--no-first-run", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"],
  { stdio: "ignore" },
);
const ended = new Promise((resolve) => browser.once("exit", resolve));
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Chromium's debugging port, which it writes to its profile once it is up. */
async function debuggingPort() {
  const file = join(profile, "DevToolsActivePort");
  for (let tries = 0; tries < 100; tries++) {
    if (browser.exitCode !== null) throw new Error(`chromium stopped with ${browser.exitCode}`);
    if (existsSync(file)) {
      const port = readFileSync(file, "utf8").split("\n")[0];
      if (port) return port;
    }
    await pause(100);
  }
  throw new Error("chromium did not start in 10 s");
}

const targets = await (await fetch(`http://127.0.0.1:${await debuggingPort()}/json`)).json();
const socket = new WebSocket(targets.find((target) => target.type === "page").webSocketDebuggerUrl);
await new Promise((open, fail) => {
  socket.addEventListener("open", open, { once: true });
  socket.addEventListener("error", () => fail(new Error("no connection to chromium")), { once: true });
});
const waiting = new Map();
const complaints = [];
socket.addEventListener("message", ({ data }) => {
  const message = JSON.parse(data);
  if (message.id) {
    const { resolve, reject } = waiting.get(message.id);
    waiting.delete(message.id);
    if (message.error) reject(new Error(message.error.message));
    else resolve(message.result);
  } else if (message.method === "Log.entryAdded") complaints.push(message.params.entry.text);
  else if (message.method === "Runtime.exceptionThrown") complaints.push(message.params.exceptionDetails.text);
});
// Nothing answers once Chromium is gone, so a pending call fails instead of hanging.
socket.addEventListener("close", () => {
  for (const { reject } of waiting.values()) reject(new Error("chromium closed the connection"));
  waiting.clear();
});
let calls = 0;
const call = (method, params = {}) =>
  new Promise((resolve, reject) => {
    if (socket.readyState !== WebSocket.OPEN) return reject(new Error("no connection to chromium"));
    waiting.set(++calls, { resolve, reject });
    socket.send(JSON.stringify({ id: calls, method, params }));
  });
const evaluate = async (expression) =>
  (await call("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true })).result.value;

await call("Page.enable");
await call("Log.enable");
await call("Runtime.enable");

/** Opens a page at a window size, presses Tab `tabs` times and saves a picture. */
async function shot(name, path, width, height, tabs = 0) {
  complaints.length = 0;
  await call("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
  // Through about:blank, so a change of #frame alone still loads the page.
  await call("Page.navigate", { url: "about:blank" });
  await call("Page.navigate", { url: origin + path });
  await pause(800);
  await evaluate("document.fonts.ready.then(() => true)");
  for (let pressed = 0; pressed < tabs; pressed++) {
    for (const type of ["keyDown", "keyUp"]) {
      await call("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
    }
  }
  const { data } = await call("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
  const facts = await evaluate(`({
    size: innerWidth + "x" + innerHeight,
    geist: [...document.fonts].some((font) => font.family === "Geist" && font.status === "loaded"),
    overflows: document.documentElement.scrollWidth > innerWidth,
    focus: document.activeElement?.textContent?.trim().slice(0, 30) || document.activeElement?.tagName,
  })`);
  console.log(name, JSON.stringify({ ...facts, complaints }));
}

try {
  for (const [width, height] of [[1440, 900], [1280, 800], [1000, 700], [960, 700]]) {
    await shot(`app-${width}`, "/", width, height);
    await shot(`design-${width}`, "/design/Rook.html#v1", width, height);
  }
  await shot("app-1440-focus-sidebar", "/", 1440, 900, 1);
  await shot("app-1440-focus-composer", "/", 1440, 900, 2);
  await shot("app-1440-backend-down", "/?down", 1440, 900);
  console.log(`pictures are in ${out}`);
} finally {
  // Asks Chromium to close itself; nothing is signalled. It may close the
  // connection before it answers, so wait for its exit, not for a reply.
  call("Browser.close").catch(() => {});
  await ended;
  server.close();
}
