// Types of index.mjs. The result shapes match the browser package
// (bindings/js/iron_engine_ui.d.ts, which also types the screen document).

/** Result of `validateScreen`: the summary, or the list of errors. */
export type ScreenValidation =
  | {
      ok: true;
      /** Title of the screen (empty when absent). */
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

/** One validation error with the path of the value (`pages[0].root.children[1].bind`). */
export interface ScreenError {
  path: string;
  message: string;
}

/** Formats `validateScreen` accepts. */
export type ScreenFormat = "json" | "toml";

/** Main color roles of a scheme, as uppercase `#RRGGBB`. */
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

/** Scheme variants `themeColors` accepts. */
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

/** A named theme preset (`themePresets`). */
export interface ThemePreset {
  id: string;
  /** Name in Brazilian Portuguese. */
  name: string;
  /** Seed color as `#RRGGBB`. */
  seed: string;
}

/** Schema version of declarative screens (the `version` key). */
export const schemaVersion: number;

/** Validates a declarative screen (`format` defaults to `"json"`). */
export function validateScreen(text: string, format?: ScreenFormat): ScreenValidation;

/** Main color roles of the scheme built from `seed`; throws on a bad seed or variant. */
export function themeColors(
  seed: string,
  options?: { variant?: ThemeVariant | ""; dark?: boolean },
): ThemeColors;

/** The named theme presets. */
export function themePresets(): ThemePreset[];

/** The wasm-bindgen exports, returning JSON text. */
export const raw: {
  declarativeSchemaVersion(): number;
  validateScreen(text: string, format: string): string;
  themeColors(seed: string, variant: string, dark: boolean): string;
  themePresets(): string;
};
