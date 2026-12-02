// Iron Engine UI for Node: the functions of the iron-js crate,
// compiled to WebAssembly. No native addon: the same .wasm as the browser
// package (bindings/js). The raw functions return JSON text; these return
// the parsed values, typed in index.d.ts.
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
let raw;
try {
  raw = require("./pkg/iron_js.js");
} catch (error) {
  // `pkg/` is generated and not versioned: a fresh checkout does not have it.
  if (error?.code === "MODULE_NOT_FOUND" && String(error.message).includes("iron_js")) {
    throw new Error(
      "iron-engine-ui: the WebAssembly build in pkg/ is missing. Run `npm run build` " +
        "in bindings/node first (needs the wasm32 target and wasm-bindgen-cli, see README.md).",
      { cause: error },
    );
  }
  throw error;
}

/** Schema version of declarative screens (the `version` key). */
export const schemaVersion = raw.declarativeSchemaVersion();

/**
 * Validates a declarative screen.
 * @param {string} text the screen document
 * @param {"json" | "toml"} [format="json"]
 */
export function validateScreen(text, format = "json") {
  if (typeof text !== "string") throw new TypeError("validateScreen: text must be a string");
  return JSON.parse(raw.validateScreen(text, String(format)));
}

/**
 * Main color roles of the Material 3 scheme built from `seed`.
 * Throws an Error for an invalid seed or variant.
 * @param {string} seed `#RRGGBB`
 * @param {{ variant?: string, dark?: boolean }} [options]
 */
export function themeColors(seed, { variant = "", dark = false } = {}) {
  const answer = JSON.parse(raw.themeColors(String(seed), String(variant), Boolean(dark)));
  // A scheme has an `error` color role too: a failure is the object
  // without `primary`, whose `error` is the message.
  if (!("primary" in answer)) throw new Error(answer.error);
  return answer;
}

/** The named theme presets: `[{ id, name, seed }]`. */
export function themePresets() {
  return JSON.parse(raw.themePresets());
}

/** The functions as wasm-bindgen exports them, returning JSON text. */
export { raw };
