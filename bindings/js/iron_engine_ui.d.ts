// TypeScript declarations for the declarative exports of iron-host-web
// (feature `declarative`). See README.md in this folder.

/** Event delivered by `mountScreen` (iron-web), as JSON text to read with `JSON.parse`. */
export interface ScreenEvent {
  kind: "click" | "change" | "submit" | "navigate";
  /** Node id (or the state key for `change`, the page id for `navigate`). */
  source: string;
  /** Name of the action declared in the screen (`on_click`...), empty when there is none. */
  action: string;
  /** Current value as text (`true`/`false`, number, text); empty for clicks. */
  value: string;
}

/**
 * Session returned by `mountScreen` (package `pkg-web`, crate `iron-web`).
 * Writes, `navigate`, `activate` and `replaceScreen` throw (a string) after
 * `unmount()`. Release the object with `free()` (or `using` where
 * `Symbol.dispose` exists) when the page no longer needs it.
 */
export class MountedScreen {
  private constructor();
  /** Releases the wasm-side object. */
  free(): void;
  [Symbol.dispose](): void;
  setText(key: string, value: string): void;
  setBool(key: string, value: boolean): void;
  setNumber(key: string, value: number): void;
  getText(key: string): string;
  getBool(key: string): boolean;
  getNumber(key: string): number;
  navigate(page: string): void;
  activate(nodeId: string): void;
  currentPage(): string;
  /** Replaces the screen description keeping the state that still exists; returns the report as JSON. */
  replaceScreen(json: string): string;
  /** Stops the event handler and asks the host to exit; the page keeps the canvas. */
  unmount(): void;
}

/** Result of `validateScreen`: success with a summary, or the list of errors. */
export type ScreenValidation =
  | {
      ok: true;
      /** Screen title (empty when absent). */
      title: string;
      /** Page ids, in declared order. */
      pages: string[];
      /** Declared state: key -> type. */
      state: Record<string, "bool" | "number" | "text">;
    }
  | {
      ok: false;
      /** Syntax errors use the path `$` and the message `line N: ...`. */
      errors: ScreenError[];
    };

/** A validation error with the path of the value (`pages[0].root.children[1].bind`). */
export interface ScreenError {
  path: string;
  message: string;
}

/** Main colors of a scheme, as uppercase `#RRGGBB`. */
export interface ThemeColors {
  primary: string;
  on_primary: string;
  primary_container: string;
  secondary: string;
  tertiary: string;
  surface: string;
  on_surface: string;
  background: string;
  error: string;
  outline: string;
}

/** Theme preset (`themePresets`). */
export interface ThemePreset {
  id: string;
  /** Display name (English). */
  name: string;
  /** Seed color as `#RRGGBB`. */
  seed: string;
}

/** Formats accepted by `validateScreen`. */
export type ScreenFormat = "json" | "toml";

/** Scheme variants accepted by `themeColors` (`""` uses the default). */
export type ThemeVariant =
  | "tonal_spot"
  | "neutral"
  | "vibrant"
  | "expressive"
  | "fidelity"
  | "content"
  | "rainbow"
  | "fruit_salad"
  | "monochrome";

// ---------------------------------------------------------------------------
// Screen document format (schema version 1).
// ---------------------------------------------------------------------------

/** A complete screen document. */
export interface Screen {
  /** Must be `1` when present; the schema accepts a screen without it. */
  version?: 1;
  title?: string;
  theme?: ScreenTheme;
  /** Named state; keys use ASCII letters, digits and `_`. */
  state?: Record<string, boolean | number | string>;
  /** Id of the start page. */
  start?: string;
  /** Pages; use `pages` or `root` (a single page with id `main`). */
  pages?: ScreenPage[];
  root?: Node;
}

export interface ScreenTheme {
  preset?: ThemePresetId;
  /** `#RRGGBB`. */
  seed?: string;
  variant?: ThemeVariant;
  dark?: boolean;
  contrast?: "standard" | "medium" | "high";
}

/** Preset ids accepted by `theme.preset` (see `themePresets()`). */
export type ThemePresetId = string;

export interface ScreenPage {
  id: string;
  title?: string;
  root: Node;
}

/** A tree node: a component with its `type`. */
export type Node =
  | ColumnNode
  | RowNode
  | ScrollNode
  | CardNode
  | TextNode
  | HeadingNode
  | ButtonNode
  | TextFieldNode
  | SwitchNode
  | CheckboxNode
  | SliderNode
  | DividerNode;

/** A length: dp as a number, or CSS text such as `"50%"`, `"auto"`, `"12dp"`. */
export type Length = number | string;

/**
 * Values per side: one length for all sides, or per side. `start`
 * and `end` are the logical sides (left and right in LTR, swapped in RTL) and
 * win over the physical ones.
 */
export type Sides =
  | Length
  | {
      all?: Length;
      horizontal?: Length;
      vertical?: Length;
      top?: Length;
      right?: Length;
      bottom?: Length;
      left?: Length;
      start?: Length;
      end?: Length;
    };

/** Alignment of items on the cross axis. */
export type AlignItems =
  | "start"
  | "flex_start"
  | "center"
  | "end"
  | "flex_end"
  | "stretch"
  | "baseline";

/** Alignment of one item (`auto` follows the parent). */
export type AlignSelf = "auto" | AlignItems;

/** Distribution along the main axis. */
export type JustifyContent =
  | "start"
  | "flex_start"
  | "center"
  | "end"
  | "flex_end"
  | "space_between"
  | "space_around"
  | "space_evenly";

/** Placement of wrapped lines. */
export type AlignContent = JustifyContent | "stretch";

/**
 * Layout fields every component accepts. A container (`column`,
 * `row`) applies them to its own box; any other component sits in a box that
 * carries them. All optional (schema version 1).
 */
export interface LayoutFields {
  width?: Length;
  height?: Length;
  min_width?: Length;
  min_height?: Length;
  max_width?: Length;
  max_height?: Length;
  /** Share of the free space (`flex-grow`), 0 or more. */
  grow?: number;
  /** Share of the overflow given back (`flex-shrink`), 0 or more. */
  shrink?: number;
  /** Main size before growing or shrinking (`flex-basis`). */
  basis?: Length;
  align_items?: AlignItems;
  align_self?: AlignSelf;
  justify_content?: JustifyContent;
  align_content?: AlignContent;
  wrap?: "nowrap" | "wrap" | "wrap_reverse";
  margin?: Sides;
  padding?: Sides;
  /** Border widths, laid out like padding. */
  border?: Sides;
  position?: "relative" | "absolute";
  /** Offsets of a positioned component. */
  inset?: Sides;
  /** Width divided by height, above 0. */
  aspect_ratio?: number;
  /** `none` takes the component out of the layout. */
  display?: "flex" | "none";
  row_gap?: Length;
  column_gap?: Length;
  direction?: "ltr" | "rtl" | "inherit";
}

interface NodeBase extends LayoutFields {
  /** Stable id for events and activation. */
  id?: string;
}

export interface ColumnNode extends NodeBase {
  type: "column";
  gap?: number;
  children?: Node[];
}

export interface RowNode extends NodeBase {
  type: "row";
  gap?: number;
  children?: Node[];
}

export interface ScrollNode extends NodeBase {
  type: "scroll";
  children?: Node[];
}

export interface CardNode extends NodeBase {
  type: "card";
  variant?: string;
  children?: Node[];
}

export interface TextNode extends NodeBase {
  type: "text";
  /** Text with `{key}` to interpolate state. */
  text?: string;
  /** State key of type text. */
  bind?: string;
}

export interface HeadingNode extends NodeBase {
  type: "heading";
  text?: string;
  bind?: string;
}

export interface ButtonNode extends NodeBase {
  type: "button";
  label?: string;
  variant?: string;
  /** Action name, or `navigate:<page id>`. */
  on_click?: string;
  disabled?: boolean;
}

export interface TextFieldNode extends NodeBase {
  type: "text_field";
  label?: string;
  /** State key of type text. */
  bind?: string;
  on_change?: string;
  on_submit?: string;
  password?: boolean;
}

export interface SwitchNode extends NodeBase {
  type: "switch";
  label?: string;
  /** State key of type boolean. */
  bind?: string;
  on_change?: string;
}

export interface CheckboxNode extends NodeBase {
  type: "checkbox";
  label?: string;
  /** State key of type boolean. */
  bind?: string;
  on_change?: string;
}

export interface SliderNode extends NodeBase {
  type: "slider";
  label?: string;
  /** State key of type number. */
  bind?: string;
  min?: number;
  max?: number;
  steps?: number;
  on_change?: string;
}

export interface DividerNode extends NodeBase {
  type: "divider";
}

// ---------------------------------------------------------------------------
// Exports of the WebAssembly module.
// ---------------------------------------------------------------------------

/**
 * Validates a screen document. Returns JSON text of `ScreenValidation`:
 * run `JSON.parse` on the result.
 */
export function validateScreen(text: string, format: ScreenFormat | string): string;

/**
 * Main colors of the scheme derived from the seed (JSON of `ThemeColors`),
 * or `{"error": "..."}` when the seed or the variant is invalid. A valid
 * scheme also has an `error` color: a failure is the object without `primary`.
 */
export function themeColors(seed: string, variant: ThemeVariant | string, dark: boolean): string;

/** Theme presets (JSON of `ThemePreset[]`). */
export function themePresets(): string;

/** Screen schema version understood by the module (currently `1`). */
export function declarativeSchemaVersion(): number;

// ---------------------------------------------------------------------------
// Package `pkg-web` (crate `iron-web`, tools/build-iron-web.sh): the page API.
// bindings/js/test/dts.test.mjs checks these against the real exports.
// ---------------------------------------------------------------------------

/**
 * Loads `json`, draws it on `canvas` and reports events to `onEvent` (one
 * argument: a JSON text of `ScreenEvent`). Throws a string when the screen is
 * invalid. One screen per page: mounting again needs a page reload.
 */
export function mountScreen(
  canvas: HTMLCanvasElement,
  json: string,
  onEvent: (eventJson: string) => void,
): MountedScreen;

/** Turns the DOM accessibility mirror on from script. */
export function iron_a11y_enable(): void;

/** State of the accessibility mirror, as JSON text. */
export function iron_a11y_json(): string;

/**
 * Engine counters as JSON text (all only grow; two equal reads mean the page
 * did no engine work). `{"running":false}` before an app runs.
 */
export function iron_probe_json(): string;

/** What `init` / `initSync` accept as the module (wasm-bindgen `--target web`). */
export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;
export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Loads and starts the wasm module: call it (and await it) before any other
 * export of `pkg-web`. The functions above are not usable until it resolves.
 */
export default function init(
  module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>,
): Promise<unknown>;

/** Synchronous variant of `init` for an already compiled module or its bytes. */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): unknown;
