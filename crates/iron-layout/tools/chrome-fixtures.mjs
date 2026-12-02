// Lays out HTML test fixtures in Chrome and saves what Chrome computed.
//
//   node crates/iron-layout/tools/chrome-fixtures.mjs <fixtures folder> <out folder>
//
// The fixtures are the MIT-licensed grid fixtures of Taffy
// (test_fixtures/grid/*.html), with Taffy's gentest helper
// (scripts/gentest/test_helper.js and test_base_style.css) in
// <fixtures folder>/../../scripts/gentest/, where the fixtures load them
// from. For each fixture, `getTestData()` returns the parsed inline styles
// and the layout Chrome computed, in border-box/content-box and LTR/RTL;
// this script writes it to <out folder>/<name>.json. tools/port-chrome-tests.mjs
// turns those files into Rust tests.

import { spawn } from "node:child_process";
import { mkdtempSync, readdirSync, writeFileSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const [fixtures, out] = process.argv.slice(2);
if (!fixtures || !out) {
  console.error("usage: node chrome-fixtures.mjs <fixtures folder> <out folder>");
  process.exit(2);
}
mkdirSync(out, { recursive: true });

const CHROME = process.env.CHROME ?? "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe";
const PORT = 9341;
const profile = mkdtempSync(join(tmpdir(), "iron-layout-chrome-"));
const chrome = spawn(CHROME, [
  "--headless=new",
  `--remote-debugging-port=${PORT}`,
  `--user-data-dir=${profile}`,
  "--allow-file-access-from-files",
  "--no-first-run",
  "--no-default-browser-check",
  "--hide-scrollbars=false",
  "about:blank",
]);

async function target() {
  for (let i = 0; i < 100; i++) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
      const page = list.find((t) => t.type === "page");
      if (page) return page.webSocketDebuggerUrl;
    } catch {}
    await new Promise((r) => setTimeout(r, 200));
  }
  throw new Error("Chrome did not open its DevTools port");
}

const socket = new WebSocket(await target());
await new Promise((r) => socket.addEventListener("open", r, { once: true }));
let next = 0;
const pending = new Map();
const events = [];
socket.addEventListener("message", (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) {
    pending.get(msg.id)(msg);
    pending.delete(msg.id);
  } else if (msg.method) {
    events.push(msg);
  }
});
function call(method, params = {}) {
  const id = ++next;
  socket.send(JSON.stringify({ id, method, params }));
  return new Promise((r) => pending.set(id, r));
}
async function loaded() {
  for (let i = 0; i < 200; i++) {
    const r = await call("Runtime.evaluate", {
      expression: "document.readyState === 'complete' && typeof getTestData === 'function'",
      returnByValue: true,
    });
    if (r.result?.result?.value === true) return;
    await new Promise((r) => setTimeout(r, 25));
  }
  throw new Error("the fixture did not load");
}

await call("Page.enable");
const files = readdirSync(fixtures).filter((f) => f.endsWith(".html")).sort();
let done = 0;
for (const file of files) {
  const url = pathToFileURL(resolve(fixtures, file)).href;
  await call("Page.navigate", { url });
  await loaded();
  const r = await call("Runtime.evaluate", { expression: "getTestData()", returnByValue: true });
  const value = r.result?.result?.value;
  if (typeof value !== "string") {
    console.error(`${file}: ${JSON.stringify(r.result?.exceptionDetails ?? r).slice(0, 300)}`);
    continue;
  }
  writeFileSync(join(out, file.replace(/\.html$/, ".json")), value);
  done += 1;
}
console.log(`${done} of ${files.length} fixtures laid out by Chrome`);
socket.close();
chrome.kill();
