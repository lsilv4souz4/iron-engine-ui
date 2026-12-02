// The Node package, through its public API (`npm test`, or
// `node --test` in bindings/node). Runs the real .wasm in pkg/.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { raw, schemaVersion, themeColors, themePresets, validateScreen } from "../index.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..", "..", "..");

test("a valid JSON screen is summarized", () => {
  const screen = JSON.stringify({
    version: 1,
    title: "Cadastro",
    state: { nome: "Ana", ativo: false, volume: 40 },
    pages: [
      { id: "home", root: { type: "text", text: "Olá, {nome}!" } },
      { id: "fim", root: { type: "column", children: [] } },
    ],
  });
  const result = validateScreen(screen);
  assert.equal(result.ok, true);
  assert.equal(result.title, "Cadastro");
  assert.deepEqual(result.pages, ["home", "fim"]);
  assert.deepEqual(result.state, { nome: "text", ativo: "bool", volume: "number" });
});

test("the gallery's own screen and a TOML screen are valid", () => {
  const gallery = readFileSync(
    join(root, "examples", "iron-gallery", "src", "demos", "integration", "interop_screen.json"),
    "utf8",
  );
  assert.equal(validateScreen(gallery, "json").ok, true);
  const toml = 'version = 1\ntitle = "Olá"\n[[pages]]\nid = "home"\n[pages.root]\ntype = "text"\ntext = "a"\n';
  const result = validateScreen(toml, "toml");
  assert.equal(result.ok, true);
  assert.deepEqual(result.pages, ["home"]);
});

test("syntax and schema errors carry a path and a message", () => {
  const syntax = validateScreen('{"version": 1,');
  assert.equal(syntax.ok, false);
  assert.equal(syntax.errors[0].path, "$");
  assert.match(syntax.errors[0].message, /^line \d+/);
  const schema = validateScreen('{"version":1,"root":{"type":"no_such_widget"}}');
  assert.equal(schema.ok, false);
  assert.ok(schema.errors.length > 0);
  assert.equal(validateScreen("{}", "yaml").ok, false);
  assert.throws(() => validateScreen(42), TypeError);
});

test("theme colors follow the seed, the variant and dark", () => {
  const light = themeColors("#6750A4");
  const dark = themeColors("#6750A4", { variant: "vibrant", dark: true });
  for (const key of ["primary", "on_primary", "surface", "on_surface", "error", "outline"]) {
    assert.match(light[key], /^#[0-9A-F]{6}$/, key);
  }
  assert.notEqual(light.surface, dark.surface);
  assert.throws(() => themeColors("roxo"), /roxo/);
  assert.throws(() => themeColors("#6750A4", { variant: "no_such" }), /no_such/);
});

test("presets, the schema version and the raw exports", () => {
  const presets = themePresets();
  assert.ok(presets.length >= 30, `${presets.length} presets`);
  for (const p of presets) assert.match(p.seed, /^#[0-9A-F]{6}$/i);
  assert.equal(schemaVersion, 1);
  assert.equal(typeof raw.validateScreen("{}", "json"), "string");
});

test("layout fields are validated, with the path of a bad one", () => {
  // Every component accepts the layout fields.
  const screen = JSON.stringify({
    version: 1,
    root: {
      type: "row", width: "50%", grow: 1, justify_content: "space_between",
      padding: { start: 16, vertical: 8 },
      children: [
        { type: "text", text: "a", align_self: "center", margin: { end: 4 } },
        { type: "column", position: "absolute", inset: { top: 0, end: 0 }, aspect_ratio: 1, display: "none" },
      ],
    },
  });
  assert.equal(validateScreen(screen).ok, true);
  const bad = validateScreen('{"version":1,"root":{"type":"row","padding":{"diagonal":4}}}');
  assert.equal(bad.ok, false);
  assert.equal(bad.errors[0].path, "root.padding.diagonal");
});
