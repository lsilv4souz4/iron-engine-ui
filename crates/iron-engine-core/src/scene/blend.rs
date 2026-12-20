//! Canvas blend and compositing modes: Porter-Duff and the separable modes
//! of W3C Compositing and Blending Level 1, over premultiplied RGBA pixels.
//! Pure functions; `composite` works on RGBA8 buffers without allocating.

/// Canvas blend/compositing mode (Porter-Duff + the separable modes of W3C Compositing and Blending Level 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BlendMode {
    /// Clears the destination (`clear`).
    Clear,
    /// Replaces the destination with the source (`copy`).
    Src,
    /// Keeps the destination, ignores the source (`destination`).
    Dst,
    /// Source over destination (`source-over`, default).
    #[default]
    SrcOver,
    /// Destination over source (`destination-over`).
    DstOver,
    /// Source where the destination exists (`source-in`).
    SrcIn,
    /// Destination where the source exists (`destination-in`).
    DstIn,
    /// Source where the destination does not exist (`source-out`).
    SrcOut,
    /// Destination where the source does not exist (`destination-out`).
    DstOut,
    /// Source over destination, restricted to the destination (`source-atop`).
    SrcAtop,
    /// Destination over source, restricted to the source (`destination-atop`).
    DstAtop,
    /// Source and destination excluding the overlap (`xor`).
    Xor,
    /// Sum of colors and alphas, clamped to 1 (`lighter`).
    Plus,
    /// Multiply (`multiply`).
    Multiply,
    /// Screen (`screen`).
    Screen,
    /// Overlay (`overlay`).
    Overlay,
    /// Darken (`darken`).
    Darken,
    /// Lighten (`lighten`).
    Lighten,
    /// Color dodge (`color-dodge`).
    ColorDodge,
    /// Color burn (`color-burn`).
    ColorBurn,
    /// Hard light (`hard-light`).
    HardLight,
    /// Soft light (`soft-light`).
    SoftLight,
    /// Difference (`difference`).
    Difference,
    /// Exclusion (`exclusion`).
    Exclusion,
    /// Ink over glass (`vibrant`, not a CSS mode): the source takes part of
    /// the destination's color and then gets lighter or darker until it has
    /// [`VIBRANT_CONTRAST`] against it. It keeps its side (light or dark ink)
    /// unless that side cannot reach the contrast.
    Vibrant,
}

/// Contrast ratio [`BlendMode::Vibrant`] keeps against the destination.
pub const VIBRANT_CONTRAST: f32 = 4.5;
/// What `Vibrant` aims at, so that rounding to 8 bits stays above the ratio.
const VIBRANT_TARGET: f32 = 4.65;
/// How much of the destination's color `Vibrant` takes.
const VIBRANT_TINT: f32 = 0.5;

impl BlendMode {
    /// All modes, in the order of `code()`.
    pub const ALL: [BlendMode; 25] = [
        BlendMode::Clear,
        BlendMode::Src,
        BlendMode::Dst,
        BlendMode::SrcOver,
        BlendMode::DstOver,
        BlendMode::SrcIn,
        BlendMode::DstIn,
        BlendMode::SrcOut,
        BlendMode::DstOut,
        BlendMode::SrcAtop,
        BlendMode::DstAtop,
        BlendMode::Xor,
        BlendMode::Plus,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Vibrant,
    ];

    /// CSS-style name (`globalCompositeOperation`) of the mode.
    pub fn name(self) -> &'static str {
        match self {
            BlendMode::Clear => "clear",
            BlendMode::Src => "copy",
            BlendMode::Dst => "destination",
            BlendMode::SrcOver => "source-over",
            BlendMode::DstOver => "destination-over",
            BlendMode::SrcIn => "source-in",
            BlendMode::DstIn => "destination-in",
            BlendMode::SrcOut => "source-out",
            BlendMode::DstOut => "destination-out",
            BlendMode::SrcAtop => "source-atop",
            BlendMode::DstAtop => "destination-atop",
            BlendMode::Xor => "xor",
            BlendMode::Plus => "lighter",
            BlendMode::Multiply => "multiply",
            BlendMode::Screen => "screen",
            BlendMode::Overlay => "overlay",
            BlendMode::Darken => "darken",
            BlendMode::Lighten => "lighten",
            BlendMode::ColorDodge => "color-dodge",
            BlendMode::ColorBurn => "color-burn",
            BlendMode::HardLight => "hard-light",
            BlendMode::SoftLight => "soft-light",
            BlendMode::Difference => "difference",
            BlendMode::Exclusion => "exclusion",
            BlendMode::Vibrant => "vibrant",
        }
    }

    /// Converts a name (see `name`) into the corresponding mode; `None` if unknown.
    pub fn from_name(name: &str) -> Option<BlendMode> {
        Self::ALL.iter().copied().find(|mode| mode.name() == name)
    }

    /// true when the mode changes destination pixels where the source alpha is 0 (Clear, Src, SrcIn, DstIn, SrcOut, DstAtop): the compositor must visit the whole clip, not only the source bounds.
    pub fn affects_uncovered(self) -> bool {
        matches!(
            self,
            BlendMode::Clear
                | BlendMode::Src
                | BlendMode::SrcIn
                | BlendMode::DstIn
                | BlendMode::SrcOut
                | BlendMode::DstAtop
        )
    }

    /// Code used by the shaders (index into `ALL`, as u32).
    pub fn code(self) -> u32 {
        self as u32
    }
}

/// Porter-Duff factors (Fa, Fb) for the compositing modes; `None` for the blend modes.
fn porter_duff_factors(mode: BlendMode, sa: f32, da: f32) -> Option<(f32, f32)> {
    use BlendMode::*;
    Some(match mode {
        Clear => (0.0, 0.0),
        Src => (1.0, 0.0),
        Dst => (0.0, 1.0),
        SrcOver => (1.0, 1.0 - sa),
        DstOver => (1.0 - da, 1.0),
        SrcIn => (da, 0.0),
        DstIn => (0.0, sa),
        SrcOut => (1.0 - da, 0.0),
        DstOut => (0.0, 1.0 - sa),
        SrcAtop => (da, 1.0 - sa),
        DstAtop => (1.0 - da, sa),
        Xor => (1.0 - da, 1.0 - sa),
        Plus | Multiply | Screen | Overlay | Darken | Lighten | ColorDodge | ColorBurn
        | HardLight | SoftLight | Difference | Exclusion | Vibrant => return None,
    })
}

/// W3C hard-light: `b` is the base color (backdrop), `s` the blend color (source).
fn hard_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        b * (2.0 * s)
    } else {
        let t = 2.0 * s - 1.0;
        b + t - b * t
    }
}

/// W3C soft-light with the specification's D(Cb) function.
fn soft_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        b - (1.0 - 2.0 * s) * b * (1.0 - b)
    } else {
        let d = if b <= 0.25 {
            ((16.0 * b - 12.0) * b + 4.0) * b
        } else {
            b.sqrt()
        };
        b + (2.0 * s - 1.0) * (d - b)
    }
}

/// W3C B(Cb, Cs) function for the separable modes (non-premultiplied colors).
fn separable(mode: BlendMode, cb: f32, cs: f32) -> f32 {
    use BlendMode::*;
    match mode {
        Multiply => cb * cs,
        Screen => cb + cs - cb * cs,
        Overlay => hard_light(cs, cb),
        Darken => cb.min(cs),
        Lighten => cb.max(cs),
        ColorDodge => {
            if cb <= 0.0 {
                0.0
            } else if cs >= 1.0 {
                1.0
            } else {
                (cb / (1.0 - cs)).min(1.0)
            }
        }
        ColorBurn => {
            if cb >= 1.0 {
                1.0
            } else if cs <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - cb) / cs).min(1.0)
            }
        }
        HardLight => hard_light(cb, cs),
        SoftLight => soft_light(cb, cs),
        Difference => (cb - cs).abs(),
        Exclusion => cb + cs - 2.0 * cb * cs,
        // Composite modes do not reach here (see `porter_duff_factors`).
        _ => cb,
    }
}

fn to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// The clear color of a see-through window: `[r, g, b]` is linear and not
/// premultiplied. The system blends windows over the desktop in sRGB, so the
/// premultiplication is done there; an opaque color is returned as it is.
///
/// Frames composed apart keep the usual linear premultiplication
/// ([`scene_clear`]); their last pass does this to every pixel.
pub fn window_clear([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    if a >= 1.0 {
        return [r, g, b, a];
    }
    let a = a.max(0.0);
    let [r, g, b] = [r, g, b].map(|v| to_linear(to_srgb(v) * a));
    [r, g, b, a]
}

/// The clear color of a scene composed apart: `[r, g, b]` premultiplied.
pub fn scene_clear([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    [r * a, g * a, b * a, a]
}

fn weigh([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The ink of [`BlendMode::Vibrant`] for the destination `cb` and the source
/// `cs`, both sRGB and not premultiplied.
fn vibrant(cb: [f32; 3], cs: [f32; 3]) -> [f32; 3] {
    let below = weigh(cb.map(to_linear));
    let light = (below + 0.05) * VIBRANT_TARGET - 0.05;
    let dark = (below + 0.05) / VIBRANT_TARGET - 0.05;
    let up = if weigh(cs.map(to_linear)) >= below {
        light <= 1.0
    } else {
        dark < 0.0
    };
    let gray = weigh(cb);
    let ink = map3(cs, cb, |s, b| {
        to_linear(unit(s + VIBRANT_TINT * (b - gray)))
    });
    let has = weigh(ink);
    ink.map(|c| {
        to_srgb(if up && has < light {
            c + (1.0 - c) * ((light - has) / (1.0 - has)).min(1.0)
        } else if !up && has > dark {
            c * (dark / has).max(0.0)
        } else {
            c
        })
    })
}

/// Applies a per-channel function over the RGB colors.
fn map3(s: [f32; 3], d: [f32; 3], f: impl Fn(f32, f32) -> f32) -> [f32; 3] {
    let [sr, sg, sb] = s;
    let [dr, dg, db] = d;
    [f(sr, dr), f(sg, dg), f(sb, db)]
}

/// Clamps to 0..=1; NaN becomes 0.
fn unit(v: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(0.0, 1.0)
    }
}

/// Builds the output pixel, ensuring alpha in 0..=1 and color in 0..=alpha.
fn finish(co: [f32; 3], ao: f32) -> [f32; 4] {
    let a = unit(ao);
    let [r, g, b] = co;
    [r.max(0.0).min(a), g.max(0.0).min(a), b.max(0.0).min(a), a]
}

/// Composites `src` over `dst` (premultiplied RGBA, channels 0..=1) with `mode`. The result is premultiplied, clamped to 0..=1, with color <= alpha.
pub fn blend(src: [f32; 4], dst: [f32; 4], mode: BlendMode) -> [f32; 4] {
    let [sr, sg, sb, sa] = src;
    let [dr, dg, db, da] = dst;
    let s = [sr, sg, sb];
    let d = [dr, dg, db];
    let sa = unit(sa);
    let da = unit(da);

    if let Some((fa, fb)) = porter_duff_factors(mode, sa, da) {
        let ao = fa * sa + fb * da;
        let co = map3(s, d, |cs, cb| fa * cs + fb * cb);
        return finish(co, ao);
    }
    if mode == BlendMode::Plus {
        let co = map3(s, d, |cs, cb| (cs + cb).min(1.0));
        return finish(co, (sa + da).min(1.0));
    }

    let ao = sa + da - sa * da;
    if mode == BlendMode::Vibrant {
        let over = |c: f32, a: f32| if a > 0.0 { unit(c / a) } else { 0.0 };
        let ink = vibrant(d.map(|c| over(c, da)), s.map(|c| over(c, sa)));
        let plain = map3(s, d, |cs, cb| cs * (1.0 - da) + cb * (1.0 - sa));
        return finish(map3(plain, ink, |p, i| p + sa * da * i), ao);
    }
    let co = map3(s, d, |cs, cb| {
        let cs_u = if sa > 0.0 { unit(cs / sa) } else { 0.0 };
        let cb_u = if da > 0.0 { unit(cb / da) } else { 0.0 };
        cs * (1.0 - da) + cb * (1.0 - sa) + sa * da * separable(mode, cb_u, cs_u)
    });
    finish(co, ao)
}

/// Same as `blend`, over premultiplied RGBA8 pixels (0..=255). `opacity` (0..=1) multiplies the source before blending; rounds to nearest.
pub fn blend_u8(src: [u8; 4], dst: [u8; 4], mode: BlendMode, opacity: f32) -> [u8; 4] {
    let k = unit(opacity);
    let s = src.map(|c| f32::from(c) / 255.0 * k);
    let d = dst.map(|c| f32::from(c) / 255.0);
    blend(s, d, mode).map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// Composites the premultiplied RGBA8 buffer `src` over `dst` (same size, multiple of 4) with `mode` and `opacity`. Fast path: SrcOver with source alpha 0 leaves the destination untouched.
pub fn composite(dst: &mut [u8], src: &[u8], mode: BlendMode, opacity: f32) {
    let skip_transparent = mode == BlendMode::SrcOver;
    let pixels_src = src.as_chunks::<4>().0.iter();
    for (out_px, src_px) in dst.as_chunks_mut::<4>().0.iter_mut().zip(pixels_src) {
        let sp = *src_px;
        let [_, _, _, sa] = sp;
        if skip_transparent && sa == 0 {
            continue;
        }
        *out_px = blend_u8(sp, *out_px, mode, opacity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reference source and destination: valid premultiplied pairs (color <= alpha).
    const SRC_A: [f32; 4] = [0.6, 0.2, 0.1, 0.8];
    const DST_A: [f32; 4] = [0.1, 0.3, 0.5, 0.6];
    /// Opaque pair.
    const SRC_B: [f32; 4] = [0.6, 0.2, 0.1, 1.0];
    const DST_B: [f32; 4] = [0.1, 0.3, 0.5, 1.0];

    /// Expected values for (SRC_A, DST_A), in the order of `BlendMode::ALL`.
    const GOLD_A: [[f32; 4]; 24] = [
        [0.0, 0.0, 0.0, 0.0],         // Clear
        [0.6, 0.2, 0.1, 0.8],         // Src
        [0.1, 0.3, 0.5, 0.6],         // Dst
        [0.62, 0.26, 0.2, 0.92],      // SrcOver
        [0.34, 0.38, 0.54, 0.92],     // DstOver
        [0.36, 0.12, 0.06, 0.48],     // SrcIn
        [0.08, 0.24, 0.4, 0.48],      // DstIn
        [0.24, 0.08, 0.04, 0.32],     // SrcOut
        [0.02, 0.06, 0.1, 0.12],      // DstOut
        [0.38, 0.18, 0.16, 0.6],      // SrcAtop
        [0.32, 0.32, 0.44, 0.8],      // DstAtop
        [0.26, 0.14, 0.14, 0.44],     // Xor
        [0.7, 0.5, 0.6, 1.0],         // Plus
        [0.32, 0.2, 0.19, 0.92],      // Multiply
        [0.64, 0.44, 0.55, 0.92],     // Screen
        [0.38, 0.26, 0.48, 0.92],     // Overlay
        [0.34, 0.26, 0.2, 0.92],      // Darken
        [0.62, 0.38, 0.54, 0.92],     // Lighten
        [0.58, 0.46, 0.597143, 0.92], // ColorDodge
        [0.26, 0.14, 0.14, 0.92],     // ColorBurn
        [0.54, 0.26, 0.24, 0.92],     // HardLight
        [0.397778, 0.32, 0.49, 0.92], // SoftLight
        [0.54, 0.26, 0.48, 0.92],     // Difference
        [0.58, 0.38, 0.5, 0.92],      // Exclusion
    ];

    /// Expected values for (SRC_B, DST_B), in the order of `BlendMode::ALL`.
    const GOLD_B: [[f32; 4]; 24] = [
        [0.0, 0.0, 0.0, 0.0],         // Clear
        [0.6, 0.2, 0.1, 1.0],         // Src
        [0.1, 0.3, 0.5, 1.0],         // Dst
        [0.6, 0.2, 0.1, 1.0],         // SrcOver
        [0.1, 0.3, 0.5, 1.0],         // DstOver
        [0.6, 0.2, 0.1, 1.0],         // SrcIn
        [0.1, 0.3, 0.5, 1.0],         // DstIn
        [0.0, 0.0, 0.0, 0.0],         // SrcOut
        [0.0, 0.0, 0.0, 0.0],         // DstOut
        [0.6, 0.2, 0.1, 1.0],         // SrcAtop
        [0.1, 0.3, 0.5, 1.0],         // DstAtop
        [0.0, 0.0, 0.0, 0.0],         // Xor
        [0.7, 0.5, 0.6, 1.0],         // Plus
        [0.06, 0.06, 0.05, 1.0],      // Multiply
        [0.64, 0.44, 0.55, 1.0],      // Screen
        [0.12, 0.12, 0.1, 1.0],       // Overlay
        [0.1, 0.2, 0.1, 1.0],         // Darken
        [0.6, 0.3, 0.5, 1.0],         // Lighten
        [0.25, 0.375, 0.555556, 1.0], // ColorDodge
        [0.0, 0.0, 0.0, 1.0],         // ColorBurn
        [0.28, 0.12, 0.1, 1.0],       // HardLight
        [0.139200, 0.174, 0.3, 1.0],  // SoftLight
        [0.5, 0.1, 0.4, 1.0],         // Difference
        [0.58, 0.38, 0.5, 1.0],       // Exclusion
    ];

    #[test]
    fn vibrant_ink_keeps_the_contrast_over_every_color_and_takes_some_of_it() {
        let lum = |c: [u8; 4]| {
            let [r, g, b, _] = c.map(|v| to_linear(f32::from(v) / 255.0));
            weigh([r, g, b])
        };
        let steps = [0u8, 40, 90, 118, 128, 170, 215, 255];
        for ink in [
            [28, 27, 31],
            [121, 116, 126],
            [230, 224, 233],
            [202, 196, 208],
        ] {
            for r in steps {
                for g in steps {
                    for b in steps {
                        let below = [r, g, b, 255];
                        let [x, y, z] = ink;
                        let out = blend_u8([x, y, z, 255], below, BlendMode::Vibrant, 1.0);
                        let (a, c) = (lum(out), lum(below));
                        let ratio = (a.max(c) + 0.05) / (a.min(c) + 0.05);
                        assert!(
                            ratio >= VIBRANT_CONTRAST,
                            "{ink:?} {below:?} {out:?} {ratio}"
                        );
                    }
                }
            }
        }
        let [r, _, b, _] = blend_u8(
            [230, 230, 230, 255],
            [20, 20, 120, 255],
            BlendMode::Vibrant,
            1.0,
        );
        assert!(b > r, "the ink takes the blue behind it: {r} {b}");
        let over_gray = blend_u8(
            [28, 28, 28, 255],
            [240, 240, 240, 255],
            BlendMode::Vibrant,
            1.0,
        );
        assert_eq!(over_gray, [28, 28, 28, 255]);
    }

    /// Valid premultiplied RGBA8 pixels (color <= alpha).
    const PIXELS: [[u8; 4]; 6] = [
        [0, 0, 0, 0],
        [255, 255, 255, 255],
        [153, 51, 25, 204],
        [60, 120, 200, 255],
        [30, 10, 5, 40],
        [128, 0, 128, 128],
    ];

    fn assert_close(actual: [f32; 4], expected: [f32; 4], ctx: &str) {
        for (a, e) in actual.iter().zip(expected.iter()) {
            assert!(
                (a - e).abs() <= 1e-4,
                "{ctx}: got {actual:?}, expected {expected:?}"
            );
        }
    }

    #[test]
    fn golden_pair_a_for_all_modes() {
        for (mode, expected) in BlendMode::ALL.iter().zip(GOLD_A.iter()) {
            assert_close(blend(SRC_A, DST_A, *mode), *expected, mode.name());
        }
    }

    #[test]
    fn golden_pair_b_opaque_for_all_modes() {
        for (mode, expected) in BlendMode::ALL.iter().zip(GOLD_B.iter()) {
            assert_close(blend(SRC_B, DST_B, *mode), *expected, mode.name());
        }
    }

    #[test]
    fn src_over_opaque_src_returns_src() {
        let out = blend(SRC_B, [0.3, 0.7, 0.2, 0.5], BlendMode::SrcOver);
        assert_close(out, SRC_B, "src-over opaco");
    }

    #[test]
    fn transparent_inputs_give_transparent_for_all_modes() {
        for mode in BlendMode::ALL {
            assert_close(blend([0.0; 4], [0.0; 4], mode), [0.0; 4], mode.name());
        }
    }

    #[test]
    fn color_never_exceeds_alpha_over_grid() {
        const GRID: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
        const T: [f32; 3] = [0.0, 0.5, 1.0];
        for mode in BlendMode::ALL {
            for &sa in GRID.iter() {
                for &st in T.iter() {
                    for &da in GRID.iter() {
                        for &dt in T.iter() {
                            let src = [sa * st, sa * (1.0 - st), sa * st * 0.5, sa];
                            let dst = [da * dt, da * (1.0 - dt), da * dt * 0.5, da];
                            let out = blend(src, dst, mode);
                            let [r, g, b, a] = out;
                            assert!((0.0..=1.0).contains(&a), "{}: alfa {a}", mode.name());
                            for c in [r, g, b] {
                                assert!(
                                    (0.0..=a + 1e-6).contains(&c),
                                    "{}: cor {c} > alfa {a} ({src:?} {dst:?})",
                                    mode.name()
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn names_roundtrip_and_unknown_is_none() {
        for mode in BlendMode::ALL {
            assert_eq!(BlendMode::from_name(mode.name()), Some(mode));
        }
        assert_eq!(BlendMode::from_name("copy"), Some(BlendMode::Src));
        assert_eq!(BlendMode::from_name("does-not-exist"), None);
        assert_eq!(BlendMode::default(), BlendMode::SrcOver);
    }

    #[test]
    fn codes_match_all_indices() {
        for (i, mode) in BlendMode::ALL.iter().enumerate() {
            assert_eq!(mode.code() as usize, i);
        }
    }

    #[test]
    fn affects_uncovered_set() {
        let set: Vec<BlendMode> = BlendMode::ALL
            .iter()
            .copied()
            .filter(|m| m.affects_uncovered())
            .collect();
        assert_eq!(
            set,
            vec![
                BlendMode::Clear,
                BlendMode::Src,
                BlendMode::SrcIn,
                BlendMode::DstIn,
                BlendMode::SrcOut,
                BlendMode::DstAtop,
            ]
        );
    }

    #[test]
    fn blend_u8_agrees_with_blend_within_one() {
        for mode in BlendMode::ALL {
            for s in PIXELS {
                for d in PIXELS {
                    let fs = s.map(|c| f32::from(c) / 255.0);
                    let fd = d.map(|c| f32::from(c) / 255.0);
                    let exact = blend(fs, fd, mode);
                    let got = blend_u8(s, d, mode, 1.0);
                    for (g, e) in got.iter().zip(exact.iter()) {
                        let diff = (f32::from(*g) - e * 255.0).abs();
                        assert!(diff <= 1.0, "{}: {got:?} vs {exact:?}", mode.name());
                    }
                }
            }
        }
    }

    #[test]
    fn composite_equals_per_pixel_blend_u8() {
        let dst_px = PIXELS;
        let src_px = [
            PIXELS[2], PIXELS[0], PIXELS[5], PIXELS[3], PIXELS[1], PIXELS[4],
        ];
        let src_buf: Vec<u8> = src_px.iter().flatten().copied().collect();
        for mode in BlendMode::ALL {
            let mut buf: Vec<u8> = dst_px.iter().flatten().copied().collect();
            composite(&mut buf, &src_buf, mode, 0.7);
            for (i, (d, s)) in dst_px.iter().zip(src_px.iter()).enumerate() {
                let expected = blend_u8(*s, *d, mode, 0.7);
                let got: [u8; 4] = match buf.get(i * 4..i * 4 + 4) {
                    Some([r, g, b, a]) => [*r, *g, *b, *a],
                    _ => [1, 2, 3, 4],
                };
                assert_eq!(got, expected, "{} pixel {i}", mode.name());
            }
        }
    }

    #[test]
    fn composite_src_over_transparent_src_leaves_dst() {
        let mut buf: Vec<u8> = PIXELS.iter().flatten().copied().collect();
        let before = buf.clone();
        let src = vec![0u8; buf.len()];
        composite(&mut buf, &src, BlendMode::SrcOver, 1.0);
        assert_eq!(buf, before);
    }
}
