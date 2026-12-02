// Turns the JSON written by chrome-fixtures.mjs into Rust tests for
// iron-layout. Each fixture becomes four tests (border-box and content-box,
// LTR and RTL) comparing the layout before rounding with Chrome's, to
// within Chrome's own precision (1/64 px).
//
//   node crates/iron-layout/tools/port-chrome-tests.mjs <json folder> <prefix> [per-file]
//
// Writes crates/iron-layout/tests/chrome_<prefix>_<n>.rs. Fixtures that need
// a feature iron-layout does not have yet are marked
// `#[ignore = "...: <feature>"]`.

import fs from "node:fs";
import path from "node:path";

const [dir, prefix, perFileArg] = process.argv.slice(2);
if (!dir || !prefix) {
  console.error("usage: node port-chrome-tests.mjs <json folder> <prefix> [per-file]");
  process.exit(2);
}
const perFile = Number(perFileArg ?? 60);
const out = path.join(
  path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1")),
  "..",
  "tests",
);
// Stages already done: their needs no longer mark a test as ignored.
const DONE = new Set(["L7", "L7b"]);
// What iron-layout leaves out on purpose; a fixture that needs one is
// ignored as refused, not as "later".
const REFUSED = {
  "later: grid line limits": "grid lines above 1000 (MAX_TRACKS)",
  "later: scrollbar gutter": "scrollbar gutter (overlay scroll bars take no layout space)",
  "later: block layout": "block layout",
  "later: writing mode": "vertical writing modes",
};
// Fixtures Taffy disables upstream (`x` prefix) whose Chrome result we do not
// follow, each with the reason.
const DISPUTED = {
  xgrid_aspect_ratio_fill_child_min_width:
    "disputed (disabled upstream in Taffy): Chrome sizes the item 200x100 past its 100px grid area",
};

const f32 = (v) => {
  const n = Number(v);
  if (!Number.isFinite(n)) throw new Error(`number ${v}`);
  // Four decimals: far below the 0.05 px tolerance of the comparison.
  const r = Math.round(n * 1e4) / 1e4;
  return Number.isInteger(r) ? `${r}.0` : `${r}`;
};

function length(d, needs) {
  if (!d || d.unit === undefined) return "Length::Undefined";
  switch (d.unit) {
    case "px":
      return `Length::Points(${f32(d.value)})`;
    case "percent":
      return `Length::Percent(${f32(d.value * 100)})`;
    case "auto":
      return "Length::Auto";
    default:
      needs.add(`later: size ${d.unit}`);
      return "Length::Auto";
  }
}

// `width`, `height` and `flex-basis` keywords, or null.
const KEYWORDS = {
  "min-content": "MinContent",
  "max-content": "MaxContent",
  "fit-content": "FitContent",
  stretch: "Stretch",
};
function sizeKeyword(d) {
  const k = d && KEYWORDS[d.unit];
  return k ? `Some(SizeKeyword::${k})` : null;
}

// ---- CSS track lists ------------------------------------------------------

function tokenize(css) {
  const tokens = [];
  let i = 0;
  while (i < css.length) {
    const c = css[i];
    if (c === " ") {
      i++;
    } else if (c === "(" || c === ")" || c === ",") {
      tokens.push(c);
      i++;
    } else if (c === "[") {
      const end = css.indexOf("]", i);
      tokens.push({ names: css.slice(i + 1, end).trim().split(/\s+/) });
      i = end + 1;
    } else {
      let j = i;
      while (j < css.length && !" (),[".includes(css[j])) j++;
      tokens.push(css.slice(i, j));
      i = j;
    }
  }
  return tokens;
}

function breadth(token, needs, allowFr) {
  let m;
  if ((m = token.match(/^(-?[\d.]+)px$/))) return { kind: "points", v: Number(m[1]) };
  if ((m = token.match(/^(-?[\d.]+)%$/))) return { kind: "percent", v: Number(m[1]) };
  if ((m = token.match(/^([\d.]+)fr$/)) && allowFr) return { kind: "fr", v: Number(m[1]) };
  if (token === "auto") return { kind: "auto" };
  if (token === "min-content") return { kind: "min" };
  if (token === "max-content") return { kind: "max" };
  needs.add(`later: track ${token}`);
  return { kind: "auto" };
}

const minTrack = (b) =>
  ({
    points: `MinTrack::Points(${f32(b.v ?? 0)})`,
    percent: `MinTrack::Percent(${f32(b.v ?? 0)})`,
    auto: "MinTrack::Auto",
    min: "MinTrack::MinContent",
    max: "MinTrack::MaxContent",
    fr: "MinTrack::Auto",
  })[b.kind];
const maxTrack = (b) =>
  ({
    points: `MaxTrack::Points(${f32(b.v ?? 0)})`,
    percent: `MaxTrack::Percent(${f32(b.v ?? 0)})`,
    fr: `MaxTrack::Fr(${f32(b.v ?? 0)})`,
    auto: "MaxTrack::Auto",
    min: "MaxTrack::MinContent",
    max: "MaxTrack::MaxContent",
  })[b.kind];

// Parses one track size at tokens[i]; returns [rust, next index].
function trackSize(tokens, i, needs) {
  const t = tokens[i];
  if (t === "minmax") {
    // minmax ( a , b )
    const a = breadth(tokens[i + 2], needs, false);
    const b = breadth(tokens[i + 4], needs, true);
    return [`TrackSize::minmax(${minTrack(a)}, ${maxTrack(b)})`, i + 6];
  }
  if (t === "fit-content") {
    const a = breadth(tokens[i + 2], needs, false);
    const len = a.kind === "points" ? `Length::Points(${f32(a.v)})` : a.kind === "percent" ? `Length::Percent(${f32(a.v)})` : "Length::Auto";
    return [`TrackSize::fit_content(${len})`, i + 4];
  }
  const b = breadth(t, needs, true);
  if (b.kind === "fr") return [`TrackSize::fr(${f32(b.v)})`, i + 1];
  if (b.kind === "points") return [`TrackSize::points(${f32(b.v)})`, i + 1];
  if (b.kind === "percent") return [`TrackSize::percent(${f32(b.v)})`, i + 1];
  if (b.kind === "min") return ["TrackSize::min_content()", i + 1];
  if (b.kind === "max") return ["TrackSize::max_content()", i + 1];
  return ["TrackSize::auto()", i + 1];
}

function lineNames(list) {
  return `TrackListItem::Names(vec![${list.map((n) => `GridName::new(${JSON.stringify(n)})`).join(", ")}])`;
}

// A Rust vector of the items; long lists (tens of thousands of tracks in
// some fixtures) are written as runs, which rustc compiles without a deep
// expression.
function rustList(items) {
  if (items.length <= 32) return `vec![${items.join(", ")}]`;
  const runs = [];
  for (const it of items) {
    const last = runs[runs.length - 1];
    if (last && last.item === it) last.n++;
    else runs.push({ item: it, n: 1 });
  }
  const body = runs
    .map((r) => (r.n === 1 ? `list.push(${r.item});` : `list.extend(std::iter::repeat_n(${r.item}, ${r.n}));`))
    .join(" ");
  return `{ let mut list = Vec::new(); ${body} list }`;
}

function trackList(css, needs, names) {
  if (!css || css === "none") return "Vec::new()";
  const tokens = tokenize(css);
  const items = [];
  let i = 0;
  while (i < tokens.length) {
    const t = tokens[i];
    if (typeof t === "object") {
      t.names.forEach((n) => names.add(n));
      items.push(lineNames(t.names));
      i++;
      continue;
    }
    if (t === "repeat") {
      // repeat ( count , tracks... )
      const count = tokens[i + 2];
      const rep =
        count === "auto-fill"
          ? "Repetition::AutoFill"
          : count === "auto-fit"
            ? "Repetition::AutoFit"
            : `Repetition::Count(${Number(count)})`;
      let j = i + 4;
      const inner = [];
      while (tokens[j] !== ")" || inner.depth) {
        if (typeof tokens[j] === "object") {
          tokens[j].names.forEach((n) => names.add(n));
          inner.push(lineNames(tokens[j].names));
          j++;
          continue;
        }
        if (tokens[j] === ")") break;
        const [rust, next] = trackSize(tokens, j, needs);
        inner.push(`TrackListItem::Track(${rust})`);
        j = next;
      }
      items.push(`TrackListItem::Repeat(${rep}, ${rustList(inner)})`);
      i = j + 1;
      continue;
    }
    const [rust, next] = trackSize(tokens, i, needs);
    items.push(`TrackListItem::Track(${rust})`);
    i = next;
  }
  return rustList(items);
}

function autoTracks(list, needs) {
  if (!list || !list.length) return "Vec::new()";
  return `vec![${list
    .map((t) => {
      if (t.kind === "scalar") {
        if (t.unit === "px") return `TrackSize::points(${f32(t.value)})`;
        if (t.unit === "percent") return `TrackSize::percent(${f32(t.value * 100)})`;
        if (t.unit === "fr") return `TrackSize::fr(${f32(t.value)})`;
        if (t.unit === "auto") return "TrackSize::auto()";
        if (t.unit === "min-content") return "TrackSize::min_content()";
        if (t.unit === "max-content") return "TrackSize::max_content()";
      }
      if (t.kind === "function" && t.name === "minmax") {
        const b = (a, fr) =>
          a.unit === "px"
            ? { kind: "points", v: a.value }
            : a.unit === "percent"
              ? { kind: "percent", v: a.value * 100 }
              : a.unit === "fr" && fr
                ? { kind: "fr", v: a.value }
                : a.unit === "min-content"
                  ? { kind: "min" }
                  : a.unit === "max-content"
                    ? { kind: "max" }
                    : { kind: "auto" };
        return `TrackSize::minmax(${minTrack(b(t.arguments[0], false))}, ${maxTrack(b(t.arguments[1], true))})`;
      }
      needs.add(`later: auto track ${JSON.stringify(t).slice(0, 40)}`);
      return "TrackSize::auto()";
    })
    .join(", ")}]`;
}

function gridLine(p, needs) {
  if (!p || p.kind === "auto") return "GridLine::Auto";
  if (p.kind === "line") {
    if (Math.abs(p.value) > 1000) needs.add("later: grid line limits");
    return `GridLine::Line(${Math.max(-32768, Math.min(32767, p.value))})`;
  }
  if (p.kind === "span") {
    if (p.value > 1000) needs.add("later: grid line limits");
    return `GridLine::Span(${Math.min(65535, p.value)})`;
  }
  if (p.kind === "named") {
    const parts = String(p.value).trim().split(/\s+/);
    const span = parts[0] === "span";
    if (span) parts.shift();
    const num = parts.find((t) => /^-?\d+$/.test(t));
    const name = parts.find((t) => !/^-?\d+$/.test(t));
    const n = num === undefined ? null : Number(num);
    const id = `GridName::new(${JSON.stringify(name)})`;
    if (span) return `GridLine::NamedSpan(${id}, ${n ?? 1})`;
    if (n === null) return `GridLine::Name(${id})`;
    return `GridLine::NamedLine(${id}, ${n})`;
  }
  needs.add(`later: grid line ${p.kind}`);
  return "GridLine::Auto";
}

// ---- alignment -------------------------------------------------------------

function align(v, needs, kind) {
  if (v === undefined) return null;
  if (/safe/.test(v)) needs.add("later: safe alignment");
  const base = v.replace(/^(safe|unsafe) /, "");
  if (base === "baseline" || base === "first baseline" || base === "last baseline") {
    needs.add("later: grid baseline");
  }
  const items = {
    start: "FlexStart",
    "flex-start": "FlexStart",
    "self-start": "SelfStart",
    end: "FlexEnd",
    "flex-end": "FlexEnd",
    "self-end": "SelfEnd",
    center: "Center",
    stretch: "Stretch",
    baseline: "Baseline",
    normal: "Stretch",
  };
  if (kind === "content") {
    const content = {
      start: "FlexStart",
      "flex-start": "FlexStart",
      end: "FlexEnd",
      "flex-end": "FlexEnd",
      center: "Center",
      stretch: "Stretch",
      "space-between": "SpaceBetween",
      "space-around": "SpaceAround",
      "space-evenly": "SpaceEvenly",
      normal: "Stretch",
    };
    return content[base] ?? (needs.add(`later: align ${v}`), "FlexStart");
  }
  if (kind === "justify-content") {
    const content = {
      start: "FlexStart",
      "flex-start": "FlexStart",
      end: "FlexEnd",
      "flex-end": "FlexEnd",
      center: "Center",
      "space-between": "SpaceBetween",
      "space-around": "SpaceAround",
      "space-evenly": "SpaceEvenly",
      normal: "Stretch",
      stretch: "Stretch",
    };
    return content[base] ?? (needs.add(`later: justify ${v}`), "FlexStart");
  }
  return items[base] ?? (needs.add(`later: align ${v}`), "FlexStart");
}

// ---- nodes -----------------------------------------------------------------

function nodeStyle(n, needs, names) {
  const s = n.style;
  const lines = [];
  const set = (x) => lines.push(x);
  const display = s.display ?? "flex";
  if (display === "grid") set("s.display = Display::Grid;");
  else if (display === "none") set("s.display = Display::None;");
  else if (display === "block") {
    if (n.children.length) needs.add("later: block layout");
    set("s.flex_direction = FlexDirection::Column;");
  } else if (display !== "flex") needs.add(`later: display ${display}`);
  if (s.boxSizing === "content-box") set("s.box_sizing = BoxSizing::ContentBox;");
  if (s.position === "absolute") set("s.position_type = PositionType::Absolute;");
  if (s.position === "static") set("s.position_type = PositionType::Static;");
  if (s.direction === "rtl") set("s.direction = Direction::Rtl;");
  // Computed styles list `ltr` everywhere; in an RTL variant it can only
  // be a node that asks for it.
  if (s.direction === "ltr" && currentVariant.endsWith("rtl")) set("s.direction = Direction::Ltr;");
  if (s.writingMode && s.writingMode !== "horizontal-tb") needs.add("later: writing mode");
  if (s.cssFloat || s.clear) needs.add("later: float");
  if (s.overflowX === "scroll" || s.overflowY === "scroll") needs.add("later: scrollbar gutter");
  if (s.overflowX === "hidden" || s.overflowY === "hidden" || s.overflowX === "clip") {
    set("s.overflow = Overflow::Hidden;");
  }
  const fd = { row: "Row", column: "Column", "row-reverse": "RowReverse", "column-reverse": "ColumnReverse" };
  if (s.flexDirection) set(`s.flex_direction = FlexDirection::${fd[s.flexDirection]};`);
  const fw = { nowrap: "NoWrap", wrap: "Wrap", "wrap-reverse": "WrapReverse" };
  if (s.flexWrap) set(`s.flex_wrap = FlexWrap::${fw[s.flexWrap]};`);
  const ai = align(s.alignItems, needs, "items");
  if (ai) set(`s.align_items = AlignItems::${ai};`);
  const ji = align(s.justifyItems, needs, "items");
  if (ji) set(`s.justify_items = AlignItems::${ji};`);
  const as = align(s.alignSelf, needs, "items");
  if (as) set(`s.align_self = AlignSelf::${as};`);
  const js = align(s.justifySelf, needs, "items");
  if (js) set(`s.justify_self = AlignSelf::${js};`);
  const ac = align(s.alignContent, needs, "content");
  if (ac) set(`s.align_content = AlignContent::${ac};`);
  const jc = align(s.justifyContent, needs, "justify-content");
  if (jc) set(`s.justify_content = JustifyContent::${jc};`);
  if (s.flexGrow !== undefined) set(`s.flex_grow = ${f32(s.flexGrow)};`);
  if (s.flexShrink !== undefined) set(`s.flex_shrink = ${f32(s.flexShrink)};`);
  if (s.flexBasis) {
    const k = sizeKeyword(s.flexBasis);
    set(k ? `s.size_keywords.flex_basis = ${k};` : `s.flex_basis = ${length(s.flexBasis, needs)};`);
  }
  for (const [axis, key] of [
    ["row", "gridRow"],
    ["column", "gridColumn"],
  ]) {
    const start = s[`${key}Start`];
    const end = s[`${key}End`];
    if (start || end) {
      set(`s.grid_${axis} = GridPlacement { start: ${gridLine(start, needs)}, end: ${gridLine(end, needs)} };`);
    }
  }
  if (s.gap) {
    if (s.gap.row) set(`s.gap.row = ${length(s.gap.row, needs)};`);
    if (s.gap.column) set(`s.gap.column = ${length(s.gap.column, needs)};`);
  }
  for (const [field, key] of [
    ["size", "size"],
    ["min_size", "minSize"],
    ["max_size", "maxSize"],
  ]) {
    const v = s[key];
    for (const axis of ["width", "height"]) {
      if (!v?.[axis]) continue;
      const k = field === "size" ? sizeKeyword(v[axis]) : null;
      set(k ? `s.size_keywords.${axis} = ${k};` : `s.${field}.${axis} = ${length(v[axis], needs)};`);
    }
  }
  if (s.aspectRatio !== undefined) set(`s.aspect_ratio = Some(${f32(s.aspectRatio)});`);
  for (const [field, key] of [
    ["margin", "margin"],
    ["padding", "padding"],
    ["inset", "inset"],
  ]) {
    const v = s[key];
    if (!v) continue;
    for (const side of ["left", "right", "top", "bottom"]) {
      if (v[side]) {
        const edge = side[0].toUpperCase() + side.slice(1);
        set(`s.${field}.set(Edge::${edge}, ${length(v[side], needs)});`);
      }
    }
  }
  if (s.border) {
    for (const side of ["left", "right", "top", "bottom"]) {
      const v = s.border[side];
      if (v?.unit === "px") {
        const edge = side[0].toUpperCase() + side.slice(1);
        set(`s.border.set(Edge::${edge}, Some(${f32(v.value)}));`);
      }
    }
  }
  let grid = null;
  if (display === "grid") {
    const flow = s.gridAutoFlow
      ? `GridAutoFlow::${s.gridAutoFlow.direction === "column" ? "Column" : "Row"}${s.gridAutoFlow.algorithm === "dense" ? "Dense" : ""}`
      : "GridAutoFlow::Row";
    grid = `GridTemplate { columns: ${trackList(s.gridTemplateColumns, needs, names)}, rows: ${trackList(s.gridTemplateRows, needs, names)}, auto_columns: ${autoTracks(s.gridAutoColumns, needs)}, auto_rows: ${autoTracks(s.gridAutoRows, needs)}, auto_flow: ${flow}, areas: Vec::new() }`;
  }
  return { lines, grid };
}

let currentVariant = "";

const VARIANTS = ["border_box_ltr", "border_box_rtl", "content_box_ltr", "content_box_rtl"];
const VARIANT_CONST = {
  border_box_ltr: "BORDER_BOX_LTR",
  border_box_rtl: "BORDER_BOX_RTL",
  content_box_ltr: "CONTENT_BOX_LTR",
  content_box_rtl: "CONTENT_BOX_RTL",
};

// One variant of a fixture: its nodes (style lines, grid, text), the
// layout call and the expected boxes.
function describe(name, variant, data) {
  currentVariant = variant;
  const needs = new Set();
  const names = new Set();
  const nodes = [];
  const expected = [];
  // The page reports an absolute box against its containing block; the
  // engine (like Yoga) places every node against its parent. `chain` holds
  // the ancestors with their page offsets.
  const walk = (n, parent, chain) => {
    const id = `n${nodes.length}`;
    const { lines, grid } = nodeStyle(n, needs, names);
    // Zero-width spaces written as escapes: invisible in the source otherwise.
    const text = n.textContent ? JSON.stringify(n.textContent).replace(/​/g, "\\u{200B}") : null;
    nodes.push({ id, parent, lines, grid, text });
    const l = n.unroundedLayout;
    let ref = chain[chain.length - 1];
    if (n.style.position === "absolute" && chain.length) {
      ref = [...chain].reverse().find((c) => c.position !== "static") ?? chain[0];
    }
    const page = { x: (ref?.x ?? 0) + l.x, y: (ref?.y ?? 0) + l.y };
    const own = chain[chain.length - 1] ?? { x: 0, y: 0 };
    // In RTL the page places the root against the right of the viewport;
    // a layout root has no such placement, so its x is not compared.
    const x = !parent && variant.endsWith("rtl") ? "f32::NAN" : f32(page.x - own.x);
    expected.push(`[${x}, ${f32(page.y - own.y)}, ${f32(l.width)}, ${f32(l.height)}]`);
    const next = [...chain, { ...page, position: n.style.position }];
    n.children.forEach((c) => walk(c, id, next));
  };
  walk(data, null, []);
  const vp = data.viewport ?? {};
  const avail = (d) => (d?.unit === "px" ? `AvailableSpace::Definite(${f32(d.value)})` : "AvailableSpace::MaxContent");
  const layout = `t.layout(n0, Size::new(${avail(vp.width)}, ${avail(vp.height)}))?;`;
  if (DISPUTED[name]) needs.add(DISPUTED[name]);
  const open = [...needs].filter((r) => !DONE.has(r.split(":")[0])).sort();
  const refused = open.filter((r) => REFUSED[r]).map((r) => REFUSED[r]);
  const reason = refused.length
    ? `refused: ${refused.join(", ")}`
    : open.length
      ? `${open.join(", ")}`
      : "";
  return { nodes, expected, layout, reason };
}

// The condition under which a style line applies, from the variants that
// have it (bit i: VARIANTS[i]).
function condition(mask) {
  const named = { 0b1010: "v.rtl", 0b0101: "!v.rtl", 0b1100: "v.content_box", 0b0011: "!v.content_box" };
  if (named[mask]) return named[mask];
  return VARIANTS.filter((_, i) => mask & (1 << i))
    .map((v) => `v == chrome_common::Variant::${VARIANT_CONST[v]}`)
    .join(" || ");
}

// One builder per fixture, shared by its four tests; the lines that differ
// between variants (direction, box sizing) go under conditions.
function emitFixture(name, data) {
  const ds = [data.borderBoxLtrData, data.borderBoxRtlData, data.contentBoxLtrData, data.contentBoxRtlData].map(
    (d, i) => describe(name, VARIANTS[i], d),
  );
  const same = ds.every(
    (d) =>
      d.layout === ds[0].layout &&
      d.nodes.length === ds[0].nodes.length &&
      d.nodes.every((n, i) => {
        const o = ds[0].nodes[i];
        return n.parent === o.parent && n.grid === o.grid && n.text === o.text;
      }),
  );
  if (!same) throw new Error(`${name}: the variants differ in more than styles`);
  let out = `fn build_${name}(\n    t: &mut chrome_common::Fixture,\n    v: chrome_common::Variant,\n) -> Result<Vec<NodeId>, String> {\n`;
  ds[0].nodes.forEach((node, i) => {
    const order = [];
    const masks = new Map();
    ds.forEach((d, vi) => {
      for (const line of d.nodes[i].lines) {
        if (!masks.has(line)) {
          masks.set(line, 0);
          order.push(line);
        }
        masks.set(line, masks.get(line) | (1 << vi));
      }
    });
    const common = order.filter((l) => masks.get(l) === 0b1111);
    const groups = new Map();
    for (const l of order.filter((l) => masks.get(l) !== 0b1111)) {
      const c = condition(masks.get(l));
      if (!groups.has(c)) groups.set(c, []);
      groups.get(c).push(l);
    }
    out += `    let ${node.id} = t.node(${node.parent ? `Some(${node.parent})` : "None"}, |s| {\n`;
    for (const l of common) out += `        ${l}\n`;
    for (const [c, lines] of groups) {
      out += `        if ${c} {\n`;
      for (const l of lines) out += `            ${l}\n`;
      out += "        }\n";
    }
    if (!order.length) out += "        let _ = s;\n";
    out += "    })?;\n";
    if (node.grid) out += `    t.grid(${node.id}, ${node.grid})?;\n`;
    if (node.text) out += `    t.text(${node.id}, ${node.text})?;\n`;
  });
  out += `    ${ds[0].layout}\n    Ok(vec![${ds[0].nodes.map((n) => n.id).join(", ")}])\n}\n\n`;
  ds.forEach((d, vi) => {
    if (d.reason) out += `#[ignore = "${d.reason.replace(/"/g, "'")}"]\n`;
    out += `#[test]\nfn ${name}__${VARIANTS[vi]}() -> chrome_common::Check {\n`;
    out += "    let mut t = chrome_common::Fixture::new();\n";
    out += `    let nodes = build_${name}(&mut t, chrome_common::Variant::${VARIANT_CONST[VARIANTS[vi]]})?;\n`;
    out += `    t.expect_all(&nodes, &[${d.expected.join(", ")}]);\n    t.done()\n}\n\n`;
  });
  return out;
}

const files = fs.readdirSync(dir).filter((f) => f.endsWith(".json")).sort();
const header = (n) =>
  `//! Layout tests from Chrome, part ${n}. The fixtures are Taffy's grid\n//! fixtures (MIT, see tests/NOTICE-taffy.md), laid out by Chrome.\n\n` +
  `// @generated by crates/iron-layout/tools/port-chrome-tests.mjs. Do not edit by hand.\n` +
  `#![allow(clippy::float_cmp, unused_imports, non_snake_case)]\n\nmod chrome_common;\n\n` +
  `use iron_layout::{\n    AlignContent, AlignItems, AlignSelf, AvailableSpace, BoxSizing, Direction, Display, Edge,\n    FlexDirection, FlexWrap, GridAutoFlow, GridLine, GridName, GridPlacement, GridTemplate, JustifyContent,\n    Length, MaxTrack, MinTrack, NodeId, Overflow, PositionType, Repetition, Size, SizeKeyword, TrackListItem, TrackSize,\n};\n\n`;
let part = 0;
let total = 0;
for (let i = 0; i < files.length; i += perFile) {
  part += 1;
  let body = header(part);
  for (const file of files.slice(i, i + perFile)) {
    const data = JSON.parse(fs.readFileSync(path.join(dir, file), "utf8"));
    const name = file.replace(/\.json$/, "").replace(/[^A-Za-z0-9_]/g, "_").toLowerCase();
    body += emitFixture(name, data);
    total += 4;
  }
  fs.writeFileSync(path.join(out, `chrome_${prefix}_${String(part).padStart(2, "0")}.rs`), body);
}
console.log(`${files.length} fixtures, ${total} tests in ${part} files`);
