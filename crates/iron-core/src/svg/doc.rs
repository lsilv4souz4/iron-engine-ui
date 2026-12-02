//! Document tree: element kinds, typed attributes and validation of the
//! references (cycles, `use` depth and expansion).

use super::values::{self, AspectRatio, Declared, Length, SvgViewBox, Unit};
use super::xml::{decode, Token, Tokenizer};
use super::{SvgDocument, SvgError, SvgLimits};
use crate::scene::Affine2;
use md3_icons::{PathSegment, SvgPathParser};
use std::collections::HashMap;

/// Element kinds kept in the tree (everything else is dropped).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Svg,
    G,
    Switch,
    Defs,
    Symbol,
    Use,
    Path,
    Rect,
    Circle,
    Ellipse,
    Line,
    Polyline,
    Polygon,
    LinearGradient,
    RadialGradient,
    Stop,
    ClipPath,
}

impl Kind {
    fn of(name: &str) -> Option<Self> {
        let name = name.strip_prefix("svg:").unwrap_or(name);
        Some(match name {
            "svg" => Self::Svg,
            "g" | "a" => Self::G,
            "switch" => Self::Switch,
            "defs" => Self::Defs,
            "symbol" => Self::Symbol,
            "use" => Self::Use,
            "path" => Self::Path,
            "rect" => Self::Rect,
            "circle" => Self::Circle,
            "ellipse" => Self::Ellipse,
            "line" => Self::Line,
            "polyline" => Self::Polyline,
            "polygon" => Self::Polygon,
            "linearGradient" => Self::LinearGradient,
            "radialGradient" => Self::RadialGradient,
            "stop" => Self::Stop,
            "clipPath" => Self::ClipPath,
            _ => return None,
        })
    }

    /// Basic shapes and paths.
    pub(super) fn is_shape(self) -> bool {
        matches!(
            self,
            Self::Path
                | Self::Rect
                | Self::Circle
                | Self::Ellipse
                | Self::Line
                | Self::Polyline
                | Self::Polygon
        )
    }

    pub(super) fn is_gradient(self) -> bool {
        matches!(self, Self::LinearGradient | Self::RadialGradient)
    }
}

/// `spreadMethod`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Spread {
    Pad,
    Reflect,
    Repeat,
}

/// Geometry attributes (only those of the element's kind are used).
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Geom {
    pub(super) x: Option<Length>,
    pub(super) y: Option<Length>,
    pub(super) width: Option<Length>,
    pub(super) height: Option<Length>,
    pub(super) rx: Option<Length>,
    pub(super) ry: Option<Length>,
    pub(super) cx: Option<Length>,
    pub(super) cy: Option<Length>,
    pub(super) r: Option<Length>,
    pub(super) x1: Option<Length>,
    pub(super) y1: Option<Length>,
    pub(super) x2: Option<Length>,
    pub(super) y2: Option<Length>,
}

/// One kept element.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Node {
    pub(super) kind: Kind,
    pub(super) id: Option<String>,
    pub(super) children: Vec<usize>,
    pub(super) decl: Declared,
    pub(super) transform: Option<Affine2>,
    pub(super) geom: Geom,
    pub(super) view_box: Option<SvgViewBox>,
    pub(super) aspect: AspectRatio,
    /// Same-document reference (`href` wins over `xlink:href`).
    pub(super) href: Option<String>,
    /// `gradientUnits` / `clipPathUnits` is `objectBoundingBox`.
    pub(super) units_obb: Option<bool>,
    pub(super) spread: Option<Spread>,
    pub(super) gradient_transform: Option<Affine2>,
    /// `stop` offset, `0..=1`.
    pub(super) offset: Option<f32>,
    /// Path data (`path`, `polyline`, `polygon`), user space.
    pub(super) segments: Vec<PathSegment>,
}

impl Node {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            id: None,
            children: Vec::new(),
            decl: Declared::default(),
            transform: None,
            geom: Geom::default(),
            view_box: None,
            aspect: AspectRatio::default(),
            href: None,
            units_obb: None,
            spread: None,
            gradient_transform: None,
            offset: None,
            segments: Vec::new(),
        }
    }
}

fn points_segments(value: &str, close: bool, out: &mut Vec<PathSegment>) {
    let mut nums = Vec::new();
    // An error keeps the points read so far (SVG error handling).
    let _complete = values::number_list(value, &mut nums);
    for (i, &[x, y]) in nums.as_chunks::<2>().0.iter().enumerate() {
        out.push(if i == 0 {
            PathSegment::MoveTo([x, y])
        } else {
            PathSegment::LineTo([x, y])
        });
    }
    if close && !out.is_empty() {
        out.push(PathSegment::Close);
    }
}

/// Builds a node from the raw attributes of its start tag.
fn node_from(
    kind: Kind,
    attrs: &[(&str, &str)],
    offset: usize,
    segments_total: &mut usize,
    limits: &SvgLimits,
) -> Result<Node, SvgError> {
    let mut node = Node::new(kind);
    let mut style = None;
    let mut xlink_href = None;
    for &(name, raw) in attrs {
        let value = decode(raw).map_err(|e| match e {
            SvgError::Xml { message, .. } => SvgError::Xml { offset, message },
            other => other,
        })?;
        let value = value.as_ref();
        let g = &mut node.geom;
        let len = || values::length(value);
        match name {
            "id" => node.id = Some(value.trim().to_owned()),
            "style" => style = Some(value.to_owned()),
            "transform" => node.transform = values::transform(value),
            "gradientTransform" => node.gradient_transform = values::transform(value),
            "x" => g.x = len(),
            "y" => g.y = len(),
            "width" => g.width = len(),
            "height" => g.height = len(),
            "rx" => g.rx = len(),
            "ry" => g.ry = len(),
            "cx" => g.cx = len(),
            "cy" => g.cy = len(),
            "r" => g.r = len(),
            "x1" => g.x1 = len(),
            "y1" => g.y1 = len(),
            "x2" => g.x2 = len(),
            "y2" => g.y2 = len(),
            "fx" | "fy" | "fr" => {}
            "offset" => {
                node.offset = len().map(|l| l.fraction().clamp(0.0, 1.0));
            }
            "viewBox" => node.view_box = values::view_box(value),
            "preserveAspectRatio" => {
                if let Some(par) = values::aspect_ratio(value) {
                    node.aspect = par;
                }
            }
            "href" => node.href = values::local_href(value),
            "xlink:href" => xlink_href = Some(values::local_href(value)),
            "gradientUnits" | "clipPathUnits" => {
                node.units_obb = match value.trim() {
                    "objectBoundingBox" => Some(true),
                    "userSpaceOnUse" => Some(false),
                    _ => None,
                }
            }
            "spreadMethod" => {
                node.spread = match value.trim() {
                    "pad" => Some(Spread::Pad),
                    "reflect" => Some(Spread::Reflect),
                    "repeat" => Some(Spread::Repeat),
                    _ => None,
                }
            }
            "d" if kind == Kind::Path => SvgPathParser::parse_into(value, &mut node.segments),
            "points" if matches!(kind, Kind::Polyline | Kind::Polygon) => {
                points_segments(value, kind == Kind::Polygon, &mut node.segments)
            }
            other => node.decl.apply(other, value),
        }
    }
    *segments_total = segments_total.saturating_add(node.segments.len());
    if *segments_total > limits.max_path_segments {
        return Err(SvgError::TooManyPathSegments {
            max: limits.max_path_segments,
        });
    }
    if node.href.is_none() {
        node.href = xlink_href.flatten();
    }
    if let Some(style) = style {
        node.decl.apply_style(&style);
    }
    Ok(node)
}

/// Parses the text into a validated document.
pub(super) fn build(text: &str, limits: &SvgLimits) -> Result<SvgDocument, SvgError> {
    let mut tok = Tokenizer::new(text);
    let mut nodes: Vec<Node> = Vec::new();
    let mut ids: HashMap<String, usize> = HashMap::new();
    // Open elements: name and kept node (None = ignored subtree).
    let mut stack: Vec<(&str, Option<usize>)> = Vec::new();
    let mut elements = 0usize;
    let mut segments = 0usize;
    let mut root_done = false;
    loop {
        let offset = tok.offset();
        match tok.next_token()? {
            None => break,
            Some(Token::Start { name, self_closing }) => {
                if root_done {
                    return Err(SvgError::Xml {
                        offset,
                        message: "content after the root element",
                    });
                }
                elements += 1;
                if elements > limits.max_elements {
                    return Err(SvgError::TooManyElements {
                        max: limits.max_elements,
                    });
                }
                if stack.len() >= limits.max_depth {
                    return Err(SvgError::TooDeep {
                        max: limits.max_depth,
                    });
                }
                let kind = match stack.last() {
                    None => match Kind::of(name) {
                        Some(Kind::Svg) => Some(Kind::Svg),
                        _ => return Err(SvgError::NotSvg),
                    },
                    Some((_, None)) => None,
                    Some((_, Some(_))) => Kind::of(name),
                };
                let index = match kind {
                    Some(kind) => {
                        let node = node_from(kind, &tok.attrs, offset, &mut segments, limits)?;
                        let index = nodes.len();
                        if let Some(id) = node.id.clone() {
                            ids.entry(id).or_insert(index);
                        }
                        nodes.push(node);
                        if let Some(parent) = stack
                            .last()
                            .and_then(|(_, p)| *p)
                            .and_then(|p| nodes.get_mut(p))
                        {
                            parent.children.push(index);
                        }
                        Some(index)
                    }
                    None => None,
                };
                if self_closing {
                    root_done = stack.is_empty();
                } else {
                    stack.push((name, index));
                }
            }
            Some(Token::End { name }) => {
                let Some((open, _)) = stack.pop() else {
                    return Err(SvgError::Xml {
                        offset,
                        message: "unexpected end tag",
                    });
                };
                if open != name {
                    return Err(SvgError::Xml {
                        offset,
                        message: "mismatched end tag",
                    });
                }
                root_done = stack.is_empty();
            }
        }
    }
    if !stack.is_empty() {
        return Err(SvgError::Xml {
            offset: text.len(),
            message: "unclosed element",
        });
    }
    if nodes.is_empty() {
        return Err(SvgError::NotSvg);
    }
    Validator::new(&nodes, &ids, limits).run()?;
    check_gradient_chains(&nodes, &ids)?;
    let (width, height, view_box) = intrinsic(&nodes);
    Ok(SvgDocument {
        nodes,
        ids,
        width,
        height,
        view_box,
        limits: *limits,
    })
}

fn intrinsic(nodes: &[Node]) -> (f32, f32, Option<SvgViewBox>) {
    let Some(root) = nodes.first() else {
        return (300.0, 150.0, None);
    };
    let abs = |l: Option<Length>| {
        l.filter(|l| l.unit == Unit::User && l.v >= 0.0)
            .map(|l| l.v)
    };
    let (w, h) = (abs(root.geom.width), abs(root.geom.height));
    let vb = root.view_box;
    let ratio = vb.filter(|v| v.width > 0.0 && v.height > 0.0);
    let (w, h) = match (w, h, ratio) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some(v)) => (w, w * v.height / v.width),
        (None, Some(h), Some(v)) => (h * v.width / v.height, h),
        (None, None, Some(v)) => (v.width, v.height),
        (w, h, None) => (w.unwrap_or(300.0), h.unwrap_or(150.0)),
    };
    (w, h, vb)
}

/// Subtree cost after `use` expansion.
#[derive(Debug, Clone, Copy, Default)]
struct Cost {
    elements: usize,
    segments: usize,
    use_depth: usize,
}

/// Depth-first walk that rejects reference cycles and too large expansions.
struct Validator<'a> {
    nodes: &'a [Node],
    ids: &'a HashMap<String, usize>,
    limits: &'a SvgLimits,
    /// 0 = new, 1 = on the current path, 2 = done (cost memoized).
    state: Vec<u8>,
    memo: Vec<Cost>,
}

impl<'a> Validator<'a> {
    fn new(nodes: &'a [Node], ids: &'a HashMap<String, usize>, limits: &'a SvgLimits) -> Self {
        Self {
            nodes,
            ids,
            limits,
            state: vec![0; nodes.len()],
            memo: vec![Cost::default(); nodes.len()],
        }
    }

    fn run(&mut self) -> Result<(), SvgError> {
        self.visit(0, 0).map(|_| ())
    }

    fn cycle(&self, i: usize) -> SvgError {
        SvgError::ReferenceCycle {
            id: self
                .nodes
                .get(i)
                .and_then(|n| n.id.clone())
                .unwrap_or_default(),
        }
    }

    fn check(&self, c: &Cost, uses_above: usize) -> Result<(), SvgError> {
        if c.use_depth.saturating_add(uses_above) > self.limits.max_use_depth {
            return Err(SvgError::UseTooDeep {
                max: self.limits.max_use_depth,
            });
        }
        if c.elements > self.limits.max_expanded_elements {
            return Err(SvgError::TooManyExpandedElements {
                max: self.limits.max_expanded_elements,
            });
        }
        if c.segments > self.limits.max_path_segments {
            return Err(SvgError::TooManyPathSegments {
                max: self.limits.max_path_segments,
            });
        }
        Ok(())
    }

    /// `uses_above`: `use` references followed to reach `i` (bounds the
    /// recursion before any cost is known).
    fn visit(&mut self, i: usize, uses_above: usize) -> Result<Cost, SvgError> {
        match self.state.get(i).copied() {
            Some(1) => return Err(self.cycle(i)),
            Some(2) => {
                let c = self.memo.get(i).copied().unwrap_or_default();
                self.check(&c, uses_above)?;
                return Ok(c);
            }
            Some(_) => {}
            None => return Ok(Cost::default()),
        }
        if uses_above > self.limits.max_use_depth {
            return Err(SvgError::UseTooDeep {
                max: self.limits.max_use_depth,
            });
        }
        let nodes = self.nodes;
        let Some(node) = nodes.get(i) else {
            return Ok(Cost::default());
        };
        if let Some(s) = self.state.get_mut(i) {
            *s = 1;
        }
        let mut cost = Cost {
            elements: 1,
            segments: node.segments.len(),
            use_depth: 0,
        };
        for &c in &node.children {
            let cc = self.visit(c, uses_above)?;
            cost.elements = cost.elements.saturating_add(cc.elements);
            cost.segments = cost.segments.saturating_add(cc.segments);
            cost.use_depth = cost.use_depth.max(cc.use_depth);
            self.check(&cost, uses_above)?;
        }
        if node.kind == Kind::Use {
            if let Some(&t) = node.href.as_ref().and_then(|h| self.ids.get(h)) {
                let tc = self.visit(t, uses_above + 1)?;
                cost.elements = cost.elements.saturating_add(tc.elements);
                cost.segments = cost.segments.saturating_add(tc.segments);
                cost.use_depth = cost.use_depth.max(tc.use_depth + 1);
                self.check(&cost, uses_above)?;
            }
        }
        if let Some(s) = self.state.get_mut(i) {
            *s = 2;
        }
        if let Some(m) = self.memo.get_mut(i) {
            *m = cost;
        }
        Ok(cost)
    }
}

/// Rejects cycles in gradient `href` chains (linear time).
fn check_gradient_chains(nodes: &[Node], ids: &HashMap<String, usize>) -> Result<(), SvgError> {
    // 0 = new, 1 = on the chain being walked, 2 = known acyclic.
    let mut state = vec![0u8; nodes.len()];
    let mut chain = Vec::new();
    for start in 0..nodes.len() {
        chain.clear();
        let mut cur = Some(start);
        while let Some(i) = cur {
            let Some(node) = nodes.get(i).filter(|n| n.kind.is_gradient()) else {
                break;
            };
            match state.get(i).copied() {
                Some(1) => {
                    return Err(SvgError::ReferenceCycle {
                        id: node.id.clone().unwrap_or_default(),
                    })
                }
                Some(2) | None => break,
                Some(_) => {}
            }
            if let Some(s) = state.get_mut(i) {
                *s = 1;
            }
            chain.push(i);
            cur = node.href.as_ref().and_then(|h| ids.get(h)).copied();
        }
        for &i in &chain {
            if let Some(s) = state.get_mut(i) {
                *s = 2;
            }
        }
    }
    Ok(())
}
