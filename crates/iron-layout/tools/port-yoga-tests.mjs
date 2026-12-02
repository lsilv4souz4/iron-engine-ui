// Ports Yoga's generated layout tests (MIT, Meta Platforms) into Rust
// tests for iron-layout. Yoga's tests come from HTML fixtures laid out by
// Chrome (gentest), so the expected numbers are the browser's.
//
//   node crates/iron-layout/tools/port-yoga-tests.mjs <folder with YG*Test.cpp>
//
// Writes crates/iron-layout/tests/yoga_<name>.rs. Each test is marked with
// `#[ignore = "..."]` when it needs a feature of a later stage, so a
// stage is done when its tests run without the mark.

import fs from 'node:fs';
import path from 'node:path';

const src = process.argv[2];
// Stages already done: their needs no longer mark a test as ignored.
const DONE = new Set(['L3', 'L4', 'L5']);
if (!src) {
  console.error('usage: node port-yoga-tests.mjs <folder with YG*Test.cpp>');
  process.exit(2);
}
const out = path.join(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1')), '..', 'tests');

const EDGE = {
  YGEdgeLeft: 'Left', YGEdgeTop: 'Top', YGEdgeRight: 'Right', YGEdgeBottom: 'Bottom',
  YGEdgeStart: 'Start', YGEdgeEnd: 'End', YGEdgeHorizontal: 'Horizontal',
  YGEdgeVertical: 'Vertical', YGEdgeAll: 'All',
};
const ALIGN = {
  YGAlignAuto: 'Auto', YGAlignFlexStart: 'FlexStart', YGAlignCenter: 'Center',
  YGAlignFlexEnd: 'FlexEnd', YGAlignStretch: 'Stretch', YGAlignBaseline: 'Baseline',
  YGAlignSpaceBetween: 'SpaceBetween', YGAlignSpaceAround: 'SpaceAround',
  YGAlignSpaceEvenly: 'SpaceEvenly',
};
const JUSTIFY = {
  YGJustifyFlexStart: 'FlexStart', YGJustifyCenter: 'Center', YGJustifyFlexEnd: 'FlexEnd',
  YGJustifySpaceBetween: 'SpaceBetween', YGJustifySpaceAround: 'SpaceAround',
  YGJustifySpaceEvenly: 'SpaceEvenly',
};
const DIRECTION = {
  YGFlexDirectionRow: 'Row', YGFlexDirectionColumn: 'Column',
  YGFlexDirectionRowReverse: 'RowReverse', YGFlexDirectionColumnReverse: 'ColumnReverse',
};
const WRAP = { YGWrapNoWrap: 'NoWrap', YGWrapWrap: 'Wrap', YGWrapWrapReverse: 'WrapReverse' };
const POSITION = {
  YGPositionTypeStatic: 'Static', YGPositionTypeRelative: 'Relative',
  YGPositionTypeAbsolute: 'Absolute',
};
const OVERFLOW = { YGOverflowVisible: 'Visible', YGOverflowHidden: 'Hidden', YGOverflowScroll: 'Scroll' };

const num = (v) => {
  const n = Number(v.replace(/f$/, ''));
  if (!Number.isFinite(n)) throw new Error(`number ${v}`);
  return Number.isInteger(n) ? `${n}.0` : `${n}`;
};

// One style call -> Rust statement on `s` (a `&mut Style`) and the stage it needs.
function styleCall(fn, args, needs) {
  const [, ...a] = args;
  switch (fn) {
    case 'YGNodeStyleSetWidth': return `s.size.width = Length::Points(${num(a[0])});`;
    case 'YGNodeStyleSetHeight': return `s.size.height = Length::Points(${num(a[0])});`;
    case 'YGNodeStyleSetWidthPercent': return `s.size.width = Length::Percent(${num(a[0])});`;
    case 'YGNodeStyleSetHeightPercent': return `s.size.height = Length::Percent(${num(a[0])});`;
    case 'YGNodeStyleSetWidthAuto': return `s.size.width = Length::Auto;`;
    case 'YGNodeStyleSetHeightAuto': return `s.size.height = Length::Auto;`;
    case 'YGNodeStyleSetMinWidth': return `s.min_size.width = Length::Points(${num(a[0])});`;
    case 'YGNodeStyleSetMinHeight': return `s.min_size.height = Length::Points(${num(a[0])});`;
    case 'YGNodeStyleSetMaxWidth': return `s.max_size.width = Length::Points(${num(a[0])});`;
    case 'YGNodeStyleSetMaxHeight': return `s.max_size.height = Length::Points(${num(a[0])});`;
    case 'YGNodeStyleSetMinWidthPercent': return `s.min_size.width = Length::Percent(${num(a[0])});`;
    case 'YGNodeStyleSetMinHeightPercent': return `s.min_size.height = Length::Percent(${num(a[0])});`;
    case 'YGNodeStyleSetMaxWidthPercent': return `s.max_size.width = Length::Percent(${num(a[0])});`;
    case 'YGNodeStyleSetMaxHeightPercent': return `s.max_size.height = Length::Percent(${num(a[0])});`;
    case 'YGNodeStyleSetFlexGrow': return `s.flex_grow = ${num(a[0])};`;
    case 'YGNodeStyleSetFlexShrink': return `s.flex_shrink = ${num(a[0])};`;
    case 'YGNodeStyleSetFlexBasis': return `s.flex_basis = Length::Points(${num(a[0])});`;
    case 'YGNodeStyleSetFlexBasisPercent': return `s.flex_basis = Length::Percent(${num(a[0])});`;
    case 'YGNodeStyleSetFlexBasisAuto': return `s.flex_basis = Length::Auto;`;
    // Size keywords.
    case 'YGNodeStyleSetWidthMaxContent': return `s.size_keywords.width = Some(SizeKeyword::MaxContent);`;
    case 'YGNodeStyleSetHeightMaxContent': return `s.size_keywords.height = Some(SizeKeyword::MaxContent);`;
    case 'YGNodeStyleSetWidthFitContent': return `s.size_keywords.width = Some(SizeKeyword::FitContent);`;
    case 'YGNodeStyleSetHeightFitContent': return `s.size_keywords.height = Some(SizeKeyword::FitContent);`;
    case 'YGNodeStyleSetWidthStretch': return `s.size_keywords.width = Some(SizeKeyword::Stretch);`;
    case 'YGNodeStyleSetHeightStretch': return `s.size_keywords.height = Some(SizeKeyword::Stretch);`;
    case 'YGNodeStyleSetFlexBasisMaxContent': return `s.size_keywords.flex_basis = Some(SizeKeyword::MaxContent);`;
    case 'YGNodeStyleSetFlexBasisFitContent': return `s.size_keywords.flex_basis = Some(SizeKeyword::FitContent);`;
    case 'YGNodeStyleSetFlexBasisStretch': return `s.size_keywords.flex_basis = Some(SizeKeyword::Stretch);`;
    case 'YGNodeStyleSetFlexDirection': return `s.flex_direction = FlexDirection::${DIRECTION[a[0]]};`;
    case 'YGNodeStyleSetFlexWrap':
      if (a[0] !== 'YGWrapNoWrap') needs.add('L3: wrap');
      return `s.flex_wrap = FlexWrap::${WRAP[a[0]]};`;
    case 'YGNodeStyleSetJustifyContent': return `s.justify_content = JustifyContent::${JUSTIFY[a[0]]};`;
    case 'YGNodeStyleSetAlignItems':
      if (a[0] === 'YGAlignBaseline') needs.add('L4: baseline');
      return `s.align_items = AlignItems::${ALIGN[a[0]]};`;
    case 'YGNodeStyleSetAlignSelf':
      if (a[0] === 'YGAlignBaseline') needs.add('L4: baseline');
      return `s.align_self = AlignSelf::${ALIGN[a[0]]};`;
    case 'YGNodeStyleSetAlignContent': return `s.align_content = AlignContent::${ALIGN[a[0]]};`;
    case 'YGNodeStyleSetPositionType':
      return `s.position_type = PositionType::${POSITION[a[0]]};`;
    case 'YGNodeStyleSetPosition':
      needs.add('L5: insets');
      return `s.inset.set(Edge::${EDGE[a[0]]}, Length::Points(${num(a[1])}));`;
    case 'YGNodeStyleSetPositionPercent':
      needs.add('L5: insets');
      return `s.inset.set(Edge::${EDGE[a[0]]}, Length::Percent(${num(a[1])}));`;
    case 'YGNodeStyleSetPositionAuto':
      needs.add('L5: insets');
      return `s.inset.set(Edge::${EDGE[a[0]]}, Length::Auto);`;
    case 'YGNodeStyleSetMargin': return `s.margin.set(Edge::${EDGE[a[0]]}, Length::Points(${num(a[1])}));`;
    case 'YGNodeStyleSetMarginPercent': return `s.margin.set(Edge::${EDGE[a[0]]}, Length::Percent(${num(a[1])}));`;
    case 'YGNodeStyleSetMarginAuto': return `s.margin.set(Edge::${EDGE[a[0]]}, Length::Auto);`;
    case 'YGNodeStyleSetPadding': return `s.padding.set(Edge::${EDGE[a[0]]}, Length::Points(${num(a[1])}));`;
    case 'YGNodeStyleSetPaddingPercent': return `s.padding.set(Edge::${EDGE[a[0]]}, Length::Percent(${num(a[1])}));`;
    case 'YGNodeStyleSetBorder': return `s.border.set(Edge::${EDGE[a[0]]}, Some(${num(a[1])}));`;
    case 'YGNodeStyleSetGap':
    case 'YGNodeStyleSetGapPercent': {
      const v = fn.endsWith('Percent') ? `Length::Percent(${num(a[1])})` : `Length::Points(${num(a[1])})`;
      if (a[0] === 'YGGutterColumn') return `s.gap.column = ${v};`;
      if (a[0] === 'YGGutterRow') return `s.gap.row = ${v};`;
      return `s.gap.row = ${v}; s.gap.column = ${v};`;
    }
    case 'YGNodeStyleSetDisplay':
      if (a[0] === 'YGDisplayContents') needs.add('later: display contents');
      else if (a[0] === 'YGDisplayNone') needs.add('L4: display none');
      return a[0] === 'YGDisplayNone' ? `s.display = Display::None;` : `s.display = Display::Flex;`;
    case 'YGNodeStyleSetBoxSizing':
      return `s.box_sizing = BoxSizing::${a[0] === 'YGBoxSizingContentBox' ? 'ContentBox' : 'BorderBox'};`;
    case 'YGNodeStyleSetOverflow': return `s.overflow = Overflow::${OVERFLOW[a[0]]};`;
    case 'YGNodeStyleSetAspectRatio':
      needs.add('L4: aspect ratio');
      return `s.aspect_ratio = Some(${num(a[0])});`;
    case 'YGNodeStyleSetDirection':
      needs.add('L5: direction');
      return `s.direction = Direction::${a[0] === 'YGDirectionRTL' ? 'Rtl' : a[0] === 'YGDirectionLTR' ? 'Ltr' : 'Inherit'};`;
    default:
      needs.add(`later: ${fn}`);
      return `// not ported: ${fn}(${args.join(', ')})`;
  }
}

function snake(name) {
  return name.replace(/[^A-Za-z0-9_]/g, '_').toLowerCase();
}

function port(file) {
  const text = fs.readFileSync(file, 'utf8');
  const tests = [...text.matchAll(/TEST\(YogaTest, (\w+)\) \{([\s\S]*?)\n\}/g)];
  const base = path.basename(file, '.cpp').replace(/^YG/, '').replace(/Test$/, '');
  const fnName = snake(base.replace(/([a-z])([A-Z])/g, '$1_$2'));
  let body = '';
  let ported = 0;
  for (const [, name, code] of tests) {
    const needs = new Set();
    const lines = [];
    const nodes = new Map();
    const texts = [];
    let positions = 0;
    for (const raw of code.split('\n')) {
      const line = raw.trim();
      let m;
      if ((m = line.match(/^YGNodeRef (\w+) = YGNodeNewWithConfig\(config\);/))) {
        nodes.set(m[1], []);
        continue;
      }
      if ((m = line.match(/^(YGNodeStyleSet\w+)\((\w+)(?:, ([^)]*))?\);/))) {
        const args = [m[2], ...(m[3] ? m[3].split(',').map((s) => s.trim()) : [])];
        nodes.get(m[2]).push(styleCall(m[1], args, needs));
        continue;
      }
      if ((m = line.match(/^YGNodeSetContext\((\w+), \(void\*\)"(.*)"\);$/))) {
        needs.add('L4: measure');
        texts.push([m[1], m[2]]);
        continue;
      }
      if (line.startsWith('YGNodeSetMeasureFunc')) {
        needs.add('L4: measure');
        continue;
      }
      if ((m = line.match(/^YGConfigSet(\w+)/))) {
        needs.add(`config ${m[1]}`);
        continue;
      }
      if ((m = line.match(/^YGNodeInsertChild\((\w+), (\w+), \d+\);/))) {
        lines.push({ kind: 'child', parent: m[1], child: m[2] });
        continue;
      }
      if ((m = line.match(/^YGNodeCalculateLayout\(root, YGUndefined, YGUndefined, YGDirection(LTR|RTL)\);/))) {
        positions += 1;
        lines.push({ kind: 'layout', dir: m[1] === 'RTL' ? 'Rtl' : 'Ltr' });
        continue;
      }
      if ((m = line.match(/^ASSERT_FLOAT_EQ\(([-\d.e]+f?), YGNodeLayoutGet(Left|Top|Width|Height)\((\w+)\)\);/))) {
        lines.push({ kind: 'assert', value: num(m[1]), what: m[2].toLowerCase(), node: m[3] });
        continue;
      }
    }
    // Absolute nodes other than the root (gentest makes every root absolute).
    for (const [n, calls] of nodes) {
      if (n !== 'root' && calls.some((c) => c.includes('PositionType::Absolute'))) needs.add('L5: absolute');
      if (n !== 'root' && calls.some((c) => c.includes('PositionType::Static'))) needs.add('L5: static');
    }
    const ltr = [];
    const rtl = [];
    let current = null;
    for (const l of lines) {
      if (l.kind === 'layout') current = l.dir === 'Ltr' ? ltr : rtl;
      else if (l.kind === 'assert' && current) current.push(l);
    }
    const node = (n) => `n_${n}`;
    const order = [...nodes.keys()];
    const parents = new Map(lines.filter((l) => l.kind === 'child').map((l) => [l.child, l.parent]));
    const emit = (dir, asserts, extra) => {
      const reason = [...extra].filter((r) => !DONE.has(r.split(':')[0])).sort().join(', ');
      let s = '';
      if (reason) s += `#[ignore = "${reason.replace(/"/g, "'")}"]\n`;
      s += `#[test]\nfn ${name}_${dir.toLowerCase()}() -> common::Check {\n    let mut t = common::Fixture::new();\n`;
      for (const n of order) {
        const calls = nodes.get(n);
        const parent = parents.get(n);
        s += `    let ${node(n)} = t.node(${parent ? `Some(${node(parent)})` : 'None'}, |s| {\n`;
        for (const c of calls) s += `        ${c}\n`;
        if (calls.length === 0) s += `        let _ = s;\n`;
        s += `    })?;\n`;
      }
      for (const [n, text] of texts) s += `    t.text(${node(n)}, ${JSON.stringify(text)})?;\n`;
      s += `    t.layout(${node('root')}, Direction::${dir})?;\n`;
      for (const a of asserts) s += `    t.expect(${node(a.node)}, "${a.node}.${a.what}", common::Edge4::${a.what[0].toUpperCase() + a.what.slice(1)}, ${a.value})?;\n`;
      s += `    t.done()\n}\n\n`;
      return s;
    };
    body += emit('Ltr', ltr, needs);
    const rtlNeeds = new Set(needs);
    rtlNeeds.add('L5: rtl');
    body += emit('Rtl', rtl, rtlNeeds);
    ported += 1;
  }
  const header = `//! Layout tests ported from Yoga's ${path.basename(file)}.

// @generated by crates/iron-layout/tools/port-yoga-tests.mjs from Yoga's\n// tests/generated/${path.basename(file)} (MIT License, Copyright (c) Meta Platforms,\n// Inc. and affiliates; see tests/NOTICE-yoga.md). Do not edit by hand.\n#![allow(clippy::float_cmp, unused_imports)]\n\nmod common;\n\nuse iron_layout::{\n    AlignContent, AlignItems, AlignSelf, BoxSizing, Direction, Display, Edge, FlexDirection,\n    FlexWrap, JustifyContent, Length, Overflow, PositionType, SizeKeyword,\n};\n\n`;
  fs.writeFileSync(path.join(out, `yoga_${fnName}.rs`), header + body);
  return [fnName, ported];
}

const files = fs.readdirSync(src).filter((f) => /^YG\w+Test\.cpp$/.test(f)).sort();
let total = 0;
for (const f of files) {
  const [name, n] = port(path.join(src, f));
  total += n;
  console.log(`${name}: ${n} tests`);
}
console.log(`total: ${total} tests (x2: LTR and RTL)`);
