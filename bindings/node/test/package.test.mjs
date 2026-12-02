// Package-level checks that need no built `pkg/` (so they also run
// before `npm run build`).
import { test } from "node:test";
import assert from "node:assert/strict";
import { copyFileSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const pkgRoot = join(here, "..");

test("importing without pkg/ explains how to build it (F17)", async () => {
  const dir = mkdtempSync(join(tmpdir(), "iron-node-nopkg-"));
  try {
    copyFileSync(join(pkgRoot, "index.mjs"), join(dir, "index.mjs"));
    await assert.rejects(
      import(pathToFileURL(join(dir, "index.mjs")).href),
      (error) => {
        assert.match(error.message, /npm run build/);
        assert.match(error.message, /pkg/);
        return true;
      },
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("both READMEs state the real number of tests (F15)", () => {
  const files = readdirSync(here).filter((name) => name.endsWith(".test.mjs"));
  let count = 0;
  for (const name of files) {
    count += (readFileSync(join(here, name), "utf8").match(/^test\(/gm) ?? []).length;
  }
  assert.ok(count > 0);
  const en = readFileSync(join(pkgRoot, "README.md"), "utf8").match(/The (\d+) tests/);
  const pt = readFileSync(join(pkgRoot, "README.pt-BR.md"), "utf8").match(/Os (\d+) testes/);
  assert.equal(Number(en?.[1]), count, "README.md test count");
  assert.equal(Number(pt?.[1]), count, "README.pt-BR.md test count");
});
