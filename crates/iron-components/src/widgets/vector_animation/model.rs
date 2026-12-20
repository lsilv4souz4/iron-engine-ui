//! Layers and shapes of an animation, read from its JSON.
use super::value::{curve, four, number, numbers, Curve, Four, Track};
use super::VectorAnimationError;
use iron_engine_core::scene::{LineCap, LineJoin};
use iron_engine_runtime::common::json::{parse_with, DuplicateKeys, JsonValue, ParseOptions};
use std::collections::{BTreeSet, HashMap};

/// Largest file read, bytes.
const MAX_FILE: usize = 8 << 20;
/// Most layers and shapes of a file, all compositions together.
pub(super) const MAX_PARTS: usize = 20_000;

#[derive(Debug)]
pub(super) struct Animation {
    pub size: [f32; 2],
    /// First and last frame.
    pub frames: [f32; 2],
    /// Frames a second.
    pub rate: f32,
    pub layers: Vec<Layer>,
    pub assets: HashMap<String, Vec<Layer>>,
    pub unsupported: Vec<String>,
}

#[derive(Debug)]
pub(super) struct Layer {
    pub index: Option<i64>,
    pub parent: Option<i64>,
    /// Frames in which it shows.
    pub shown: [f32; 2],
    /// Where the first frame of a nested composition is, and its speed.
    pub start: f32,
    pub stretch: f32,
    pub transform: Transform,
    /// Only what is inside shows.
    pub mask: Option<Track<Curve>>,
    pub content: Content,
}

#[derive(Debug)]
pub(super) enum Content {
    /// Only moves the layers it is the parent of.
    Empty,
    Shapes(Vec<Shape>),
    Solid {
        size: [f32; 2],
        color: Four,
    },
    /// Another composition, in a box of this size.
    Nested {
        asset: String,
        size: [f32; 2],
    },
}

#[derive(Debug)]
pub(super) struct Transform {
    pub anchor: Track<Four>,
    pub position: Position,
    /// Percent.
    pub scale: Track<Four>,
    /// Degrees.
    pub rotation: Track<Four>,
    /// Percent.
    pub opacity: Track<Four>,
}

#[derive(Debug)]
pub(super) enum Position {
    Both(Track<Four>),
    Split(Track<Four>, Track<Four>),
}

#[derive(Debug)]
pub(super) enum Shape {
    Group(Vec<Shape>, Box<Transform>),
    Path(Track<Curve>),
    Rect {
        center: Track<Four>,
        size: Track<Four>,
        radius: Track<Four>,
    },
    Ellipse {
        center: Track<Four>,
        size: Track<Four>,
    },
    Star {
        center: Track<Four>,
        points: Track<Four>,
        rotation: Track<Four>,
        outer: Track<Four>,
        /// `None` is a polygon.
        inner: Option<Track<Four>>,
    },
    Fill {
        paint: Paint,
        opacity: Track<Four>,
        even_odd: bool,
    },
    Stroke(Box<Stroke>),
    /// Start, end and offset of what is left of the paths.
    Trim([Track<Four>; 3]),
}

#[derive(Debug)]
pub(super) struct Stroke {
    pub paint: Paint,
    pub opacity: Track<Four>,
    pub width: Track<Four>,
    pub cap: LineCap,
    pub join: LineJoin,
    pub miter: f32,
    pub dash: Vec<Track<Four>>,
    pub dash_offset: Option<Track<Four>>,
}

#[derive(Debug)]
pub(super) enum Paint {
    Color(Track<Four>),
    Gradient {
        /// How many stops are colors (offset, r, g, b); the numbers after
        /// them are pairs of offset and alpha.
        colors: usize,
        stops: Track<Vec<f32>>,
        from: Track<Four>,
        to: Track<Four>,
        radial: bool,
    },
}

type Read<T> = Result<T, VectorAnimationError>;

impl Animation {
    pub fn read(text: &str) -> Read<Self> {
        let options = ParseOptions::new()
            .max_input(MAX_FILE)
            .max_depth(128)
            .duplicate_keys(DuplicateKeys::LastWins);
        let json = parse_with(text, &options)
            .map_err(|error| VectorAnimationError::Json(error.to_string()))?;
        let top = |key: &'static str| {
            let value = json.get(key).ok_or(VectorAnimationError::Missing(key))?;
            number(value).ok_or(VectorAnimationError::Wrong(key))
        };
        let mut reader = Reader::default();
        let mut assets = HashMap::new();
        for asset in list(&json, "assets") {
            match asset.get("id").and_then(JsonValue::as_str) {
                Some(id) if asset.get("layers").is_some() => {
                    assets.insert(id.to_owned(), reader.layers(asset)?);
                }
                _ => reader.skip("image"),
            }
        }
        let animation = Self {
            size: [top("w")?, top("h")?],
            frames: [top("ip")?, top("op")?],
            rate: top("fr")?,
            layers: reader.layers(&json)?,
            assets,
            unsupported: reader.unsupported.into_iter().collect(),
        };
        let ([width, height], [first, last]) = (animation.size, animation.frames);
        if width <= 0.0 || height <= 0.0 || last <= first || animation.rate <= 0.0 {
            return Err(VectorAnimationError::Empty);
        }
        Ok(animation)
    }
}

fn list<'a>(json: &'a JsonValue, key: &str) -> &'a [JsonValue] {
    json.get(key).and_then(JsonValue::as_array).unwrap_or(&[])
}

fn track(json: &JsonValue, key: &'static str) -> Read<Track<Four>> {
    let value = json.get(key).ok_or(VectorAnimationError::Missing(key))?;
    Track::read(value, &four).ok_or(VectorAnimationError::Wrong(key))
}

/// A property a file may leave out.
fn track_or(json: &JsonValue, key: &'static str, other: Four) -> Read<Track<Four>> {
    match json.get(key) {
        Some(_) => track(json, key),
        None => Ok(Track::still(other)),
    }
}

fn path(json: &JsonValue, key: &'static str) -> Read<Track<Curve>> {
    let value = json.get(key).ok_or(VectorAnimationError::Missing(key))?;
    Track::read(value, &curve).ok_or(VectorAnimationError::Wrong(key))
}

fn code(json: &JsonValue, key: &str) -> i64 {
    json.get(key).and_then(JsonValue::as_f64).unwrap_or(0.0) as i64
}

fn plain(json: &JsonValue, key: &str, other: f32) -> f32 {
    json.get(key).and_then(number).unwrap_or(other)
}

fn kind(json: &JsonValue) -> &str {
    json.get("ty").and_then(JsonValue::as_str).unwrap_or("")
}

fn hidden(json: &JsonValue) -> bool {
    json.get("hd").and_then(JsonValue::as_bool) == Some(true)
}

#[derive(Default)]
struct Reader {
    parts: usize,
    unsupported: BTreeSet<String>,
}

impl Reader {
    fn skip(&mut self, what: &str) {
        self.unsupported.insert(what.to_owned());
    }

    fn count(&mut self) -> Read<()> {
        self.parts += 1;
        match self.parts > MAX_PARTS {
            true => Err(VectorAnimationError::TooLarge),
            false => Ok(()),
        }
    }

    fn layers(&mut self, json: &JsonValue) -> Read<Vec<Layer>> {
        let mut layers = Vec::new();
        for layer in list(json, "layers") {
            self.count()?;
            layers.push(self.layer(layer)?);
        }
        Ok(layers)
    }

    fn layer(&mut self, json: &JsonValue) -> Read<Layer> {
        let index = |key: &str| json.get(key).map(|_| code(json, key));
        let size = |w: &str, h: &str| [plain(json, w, 0.0), plain(json, h, 0.0)];
        let text = |key: &'static str| {
            let value = json.get(key).and_then(JsonValue::as_str);
            value.ok_or(VectorAnimationError::Missing(key))
        };
        let content = match code(json, "ty") {
            _ if hidden(json) => Content::Empty,
            0 => Content::Nested {
                asset: text("refId")?.to_owned(),
                size: size("w", "h"),
            },
            1 => Content::Solid {
                size: size("sw", "sh"),
                color: hex(text("sc")?).ok_or(VectorAnimationError::Wrong("sc"))?,
            },
            3 => Content::Empty,
            4 => Content::Shapes(self.shapes(list(json, "shapes"))?),
            other => {
                self.skip(match other {
                    2 => "image layer",
                    5 => "text layer",
                    _ => "layer of another kind",
                });
                Content::Empty
            }
        };
        if !list(json, "ef").is_empty() {
            self.skip("layer effect");
        }
        if json.get("tt").is_some() {
            self.skip("matte");
        }
        if code(json, "bm") != 0 {
            self.skip("blend mode");
        }
        let masks = list(json, "masksProperties");
        let mask = masks.iter().find(|mask| {
            mask.get("mode").and_then(JsonValue::as_str) == Some("a")
                && mask.get("inv").and_then(JsonValue::as_bool) != Some(true)
        });
        if masks.len() > usize::from(mask.is_some()) {
            self.skip("more than one mask, or one that does not add");
        }
        Ok(Layer {
            index: index("ind"),
            parent: index("parent"),
            shown: [plain(json, "ip", 0.0), plain(json, "op", f32::MAX)],
            start: plain(json, "st", 0.0),
            stretch: plain(json, "sr", 1.0).max(1e-3),
            transform: self.transform(json.get("ks").unwrap_or(&JsonValue::Null))?,
            mask: mask.map(|mask| path(mask, "pt")).transpose()?,
            content,
        })
    }

    fn transform(&mut self, json: &JsonValue) -> Read<Transform> {
        let split = json.get("p").filter(|p| p.get("x").is_some());
        let skew = json.get("sk").and_then(|skew| skew.get("k"));
        if skew.is_some_and(|skew| number(skew) != Some(0.0)) {
            self.skip("skew");
        }
        Ok(Transform {
            anchor: track_or(json, "a", [0.0; 4])?,
            position: match split {
                Some(p) => Position::Split(track(p, "x")?, track_or(p, "y", [0.0; 4])?),
                None => Position::Both(track_or(json, "p", [0.0; 4])?),
            },
            scale: track_or(json, "s", [100.0; 4])?,
            // A layer that may turn in three dimensions names the axis.
            rotation: match json.get("rz") {
                Some(_) => track(json, "rz")?,
                None => track_or(json, "r", [0.0; 4])?,
            },
            opacity: track_or(json, "o", [100.0; 4])?,
        })
    }

    fn shapes(&mut self, items: &[JsonValue]) -> Read<Vec<Shape>> {
        let mut shapes = Vec::with_capacity(items.len());
        for item in items.iter().filter(|item| !hidden(item)) {
            self.count()?;
            shapes.extend(self.shape(item)?);
        }
        Ok(shapes)
    }

    fn shape(&mut self, json: &JsonValue) -> Read<Option<Shape>> {
        let name = kind(json);
        Ok(Some(match name {
            "gr" => {
                let items = list(json, "it");
                let transform = items.iter().find(|item| kind(item) == "tr");
                let transform = self.transform(transform.unwrap_or(&JsonValue::Null))?;
                Shape::Group(self.shapes(items)?, Box::new(transform))
            }
            "tr" => return Ok(None),
            "sh" => Shape::Path(path(json, "ks")?),
            "rc" => Shape::Rect {
                center: track(json, "p")?,
                size: track(json, "s")?,
                radius: track_or(json, "r", [0.0; 4])?,
            },
            "el" => Shape::Ellipse {
                center: track(json, "p")?,
                size: track(json, "s")?,
            },
            "sr" => Shape::Star {
                center: track(json, "p")?,
                points: track(json, "pt")?,
                rotation: track_or(json, "r", [0.0; 4])?,
                outer: track(json, "or")?,
                inner: match code(json, "sy") {
                    2 => None,
                    _ => Some(track(json, "ir")?),
                },
            },
            "fl" | "gf" => Shape::Fill {
                paint: paint(json, name == "gf")?,
                opacity: track_or(json, "o", [100.0; 4])?,
                even_odd: code(json, "r") == 2,
            },
            "st" | "gs" => Shape::Stroke(Box::new(stroke(json, name == "gs")?)),
            "tm" => {
                if code(json, "m") == 2 {
                    self.skip("trim of the paths one after the other");
                }
                Shape::Trim([
                    track(json, "s")?,
                    track(json, "e")?,
                    track_or(json, "o", [0.0; 4])?,
                ])
            }
            other => {
                self.skip(match other {
                    "rp" => "repeater",
                    "mm" => "merged paths",
                    "rd" => "rounded corners of a path",
                    _ => "shape of another kind",
                });
                return Ok(None);
            }
        }))
    }
}

fn paint(json: &JsonValue, gradient: bool) -> Read<Paint> {
    if !gradient {
        return Ok(Paint::Color(track(json, "c")?));
    }
    let stops = json.get("g").ok_or(VectorAnimationError::Missing("g"))?;
    let values = stops.get("k").ok_or(VectorAnimationError::Missing("k"))?;
    Ok(Paint::Gradient {
        colors: code(stops, "p").clamp(0, 256) as usize,
        stops: Track::read(values, &numbers).ok_or(VectorAnimationError::Wrong("g"))?,
        from: track(json, "s")?,
        to: track(json, "e")?,
        radial: code(json, "t") == 2,
    })
}

fn stroke(json: &JsonValue, gradient: bool) -> Read<Stroke> {
    let mut dash = Vec::new();
    let mut dash_offset = None;
    for part in list(json, "d") {
        let length = track(part, "v")?;
        match part.get("n").and_then(JsonValue::as_str) {
            Some("o") => dash_offset = Some(length),
            _ => dash.push(length),
        }
    }
    Ok(Stroke {
        paint: paint(json, gradient)?,
        opacity: track_or(json, "o", [100.0; 4])?,
        width: track(json, "w")?,
        cap: match code(json, "lc") {
            2 => LineCap::Round,
            3 => LineCap::Square,
            _ => LineCap::Butt,
        },
        join: match code(json, "lj") {
            2 => LineJoin::Round,
            3 => LineJoin::Bevel,
            _ => LineJoin::Miter,
        },
        miter: plain(json, "ml", 4.0),
        dash,
        dash_offset,
    })
}

/// `#rrggbb` as fractions.
fn hex(text: &str) -> Option<Four> {
    let value = u32::from_str_radix(text.strip_prefix('#')?, 16).ok()?;
    let [_, r, g, b] = value.to_be_bytes().map(|v| f32::from(v) / 255.0);
    (text.len() == 7).then_some([r, g, b, 1.0])
}
