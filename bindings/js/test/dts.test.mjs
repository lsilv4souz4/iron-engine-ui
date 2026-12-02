// iron_engine_ui.d.ts must declare everything the wasm
// packages export. Run with `node --test bindings/js/test/` (no network, no
// build needed).
//
// The real exports come from two places:
//  - the Rust sources (`#[wasm_bindgen]` items of iron-web, iron-host-web and
//    iron-js), always available;
//  - the generated glue `pkg-web/iron_web.js` (built by tools/build-iron-web.sh),
//    when it exists, or the folder named by IRON_PKG_WEB. That glue is the
//    ground truth, so it also checks the source scan itself.
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..", "..", "..");
const dts = readFileSync(join(here, "..", "iron_engine_ui.d.ts"), "utf8");

/** Names the d.ts declares: functions, classes (with members), default export. */
function declared(text) {
  const functions = new Set();
  const classes = new Map();
  let hasDefault = false;
  const lines = text.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    let m = line.match(/^export default function\s*(\w*)/);
    if (m) {
      hasDefault = true;
      continue;
    }
    m = line.match(/^export function (\w+)/);
    if (m) {
      functions.add(m[1]);
      continue;
    }
    m = line.match(/^export (?:declare )?class (\w+)/);
    if (m) {
      const members = new Set();
      for (i++; i < lines.length && !/^}/.test(lines[i]); i++) {
        const member = lines[i].match(/^\s+(?:readonly )?(\w+)\s*\(/) || lines[i].match(/^\s+(\[Symbol\.\w+\])\s*\(/);
        if (member) members.add(member[1]);
      }
      classes.set(m[1], members);
    }
  }
  return { functions, classes, hasDefault };
}

/** `#[wasm_bindgen]` exports found in a Rust source text. */
function rustExports(text) {
  const functions = new Set();
  const classes = new Map();
  let pending = null;
  let impl = null;
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (impl && line === "}" && raw.length - raw.trimStart().length === impl.indent) {
      impl = null;
      continue;
    }
    if (/^#\[/.test(line) && /wasm_bindgen/.test(line) && !/wasm_bindgen_test/.test(line)) {
      const m = line.match(/js_name\s*=\s*(\w+)/);
      pending = { js: m ? m[1] : null };
      continue;
    }
    if (/^#\[/.test(line) || /^\/\/\//.test(line)) continue;
    let m = line.match(/^pub fn (\w+)/);
    if (m) {
      if (impl) {
        classes.get(impl.name).add(pending?.js ?? m[1]);
      } else if (pending) {
        functions.add(pending.js ?? m[1]);
      }
      pending = null;
      continue;
    }
    m = line.match(/^pub struct (\w+)/);
    if (m) {
      if (pending) classes.set(m[1], new Set(["free"]));
      pending = null;
      continue;
    }
    m = line.match(/^impl (\w+)\s*\{/);
    if (m && pending && classes.has(m[1])) {
      impl = { name: m[1], indent: raw.length - raw.trimStart().length };
    }
    pending = null;
  }
  return { functions, classes };
}

function merge(...all) {
  const functions = new Set();
  const classes = new Map();
  for (const one of all) {
    for (const f of one.functions) functions.add(f);
    for (const [name, members] of one.classes) {
      classes.set(name, new Set([...(classes.get(name) ?? []), ...members]));
    }
  }
  return { functions, classes };
}

const src = (...parts) => readFileSync(join(root, ...parts), "utf8");
const webSources = merge(
  rustExports(src("crates", "iron-web", "src", "lib.rs")),
  rustExports(src("crates", "iron-host-web", "src", "a11y.rs")),
  rustExports(src("crates", "iron-host-web", "src", "web.rs")),
);
const jsSources = rustExports(src("crates", "iron-js", "src", "lib.rs"));
const dec = declared(dts);

test("the source scan finds the known exports (guards the scanner itself)", () => {
  for (const f of ["mountScreen", "iron_a11y_enable", "iron_a11y_json", "iron_probe_json"]) {
    assert.ok(webSources.functions.has(f), `scanner missed ${f}`);
  }
  assert.ok(webSources.classes.get("MountedScreen")?.has("setText"));
  assert.ok(webSources.classes.get("MountedScreen")?.has("unmount"));
  for (const f of ["validateScreen", "themeColors", "themePresets", "declarativeSchemaVersion"]) {
    assert.ok(jsSources.functions.has(f), `scanner missed ${f}`);
  }
});

test("the d.ts declares every function the iron-web package exports", () => {
  for (const f of webSources.functions) {
    assert.ok(dec.functions.has(f), `iron_engine_ui.d.ts does not declare ${f}()`);
  }
});

test("the d.ts declares every function the iron-js package exports", () => {
  for (const f of jsSources.functions) {
    assert.ok(dec.functions.has(f), `iron_engine_ui.d.ts does not declare ${f}()`);
  }
});

test("the d.ts declares the classes with every method plus free and dispose", () => {
  for (const [name, members] of webSources.classes) {
    const declaredMembers = dec.classes.get(name);
    assert.ok(declaredMembers, `iron_engine_ui.d.ts does not declare class ${name}`);
    for (const member of [...members, "free", "[Symbol.dispose]"]) {
      assert.ok(declaredMembers.has(member), `class ${name} lacks ${member}()`);
    }
  }
});

test("the d.ts declares the wasm-bindgen glue: default init and initSync", () => {
  assert.ok(dec.hasDefault, "no `export default function` (init)");
  assert.ok(dec.functions.has("initSync"), "initSync is not declared");
});

test("nothing is declared that no package exports", () => {
  const known = new Set([
    ...webSources.functions,
    ...jsSources.functions,
    "initSync",
  ]);
  for (const f of dec.functions) {
    assert.ok(known.has(f), `${f}() is declared but no Rust source exports it`);
  }
});

test("the generated glue (pkg-web/iron_web.js), when present, matches the d.ts", (t) => {
  const dir = process.env.IRON_PKG_WEB ?? join(here, "..", "pkg-web");
  const file = join(dir, "iron_web.js");
  if (!existsSync(file)) {
    t.skip(`${file} not built (tools/build-iron-web.sh); source scan used instead`);
    return;
  }
  const glue = readFileSync(file, "utf8");
  const realFunctions = [...glue.matchAll(/^export function (\w+)/gm)].map((m) => m[1]);
  const realClasses = [...glue.matchAll(/^export class (\w+)/gm)].map((m) => m[1]);
  assert.ok(realFunctions.length > 0, "glue has no exported function");
  for (const f of realFunctions) {
    assert.ok(dec.functions.has(f), `glue exports ${f}() but the d.ts does not declare it`);
  }
  for (const c of realClasses) {
    const members = dec.classes.get(c);
    assert.ok(members, `glue exports class ${c} but the d.ts does not declare it`);
    const body = glue.slice(glue.indexOf(`export class ${c}`));
    const methods = [...body.slice(0, body.indexOf("\n}\n")).matchAll(/^    ([A-Za-z]\w*)\(/gm)].map((m) => m[1]);
    for (const method of methods) {
      assert.ok(members.has(method), `class ${c}: glue has ${method}() but the d.ts does not`);
    }
  }
  assert.match(glue, /export \{[^}]*initSync[^}]*as default[^}]*\}/, "glue no longer exports initSync/default");
  assert.ok(dec.hasDefault && dec.functions.has("initSync"));
});
