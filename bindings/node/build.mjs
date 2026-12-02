// Builds pkg/ from the iron-js crate: the .wasm (cargo, wasm32) and its
// Node glue (wasm-bindgen --target nodejs). Needs the wasm32 target and
// wasm-bindgen-cli 0.2.129, the version in Cargo.lock:
//   rustup target add wasm32-unknown-unknown
//   cargo install wasm-bindgen-cli --version =0.2.129 --locked
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..", "..");
const target = process.env.CARGO_TARGET_DIR ?? join(root, "target");
const run = (cmd, args) => execFileSync(cmd, args, { cwd: root, stdio: "inherit" });

run("cargo", ["build", "-p", "iron-js", "--lib", "--target", "wasm32-unknown-unknown", "--release", "--locked"]);
run("wasm-bindgen", [
  join(target, "wasm32-unknown-unknown", "release", "iron_js.wasm"),
  "--out-dir", join(here, "pkg"),
  "--target", "nodejs",
  "--out-name", "iron_js",
]);
// The glue is CommonJS while this package is an ES module.
writeFileSync(join(here, "pkg", "package.json"), '{ "type": "commonjs" }\n');
console.log("pkg/ ready");
