//! An effect the app writes in WGSL and applies to a component.
//!
//! An [`EffectShader`] is the source of one function:
//!
//! ```wgsl
//! fn effect(at: vec2<f32>) -> vec4<f32>
//! ```
//!
//! It returns the color of the component at the place `at`, in dp from the
//! top left corner of its box. It may read:
//!
//! - `layer(at)`: the component as it was drawn, at any place. Nothing is
//!   there outside what it drew.
//! - `value(i)`: the numbers of [`ShaderEffect::values`], `i` from 0 to 15.
//! - `box_size()`: the size of the box, in dp.
//!
//! Colors are linear and premultiplied by their alpha, in and out. A color
//! effect changes `layer(at)`, a distortion reads another place, and a layer
//! effect reads several.
//!
//! Only the wgpu renderer runs them (`GraphicsApi::Wgpu`). Elsewhere, or when
//! the source has an error, the component is drawn without the effect and
//! [`EffectShader::error`] says why; the host also logs it once.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

/// Numbers an effect takes.
pub const SHADER_VALUES: usize = 16;

static NEXT: AtomicU64 = AtomicU64::new(1);
/// What the host has not logged yet.
static REFUSED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The WGSL of an effect (see the [module](self)). Cloning shares it; keep one
/// for every component that uses it, because each is compiled once.
#[derive(Debug, Clone)]
pub struct EffectShader(Arc<ShaderSource>);

/// What an [`EffectShader`] shares.
pub struct ShaderSource {
    id: u64,
    wgsl: String,
    error: OnceLock<String>,
}

/// Without the number it has in this run: two dumps of a scene are equal.
impl std::fmt::Debug for ShaderSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShaderSource")
            .field("wgsl", &self.wgsl)
            .field("error", &self.error.get())
            .finish_non_exhaustive()
    }
}

impl PartialEq for EffectShader {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}

impl EffectShader {
    /// The effect written in `wgsl`. It is compiled when the first component
    /// with it is drawn.
    pub fn new(wgsl: impl Into<String>) -> Self {
        Self(Arc::new(ShaderSource {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            wgsl: wgsl.into(),
            error: OnceLock::new(),
        }))
    }

    /// Different for each effect made.
    pub fn id(&self) -> u64 {
        self.0.id
    }

    /// The source it was made with.
    pub fn wgsl(&self) -> &str {
        &self.0.wgsl
    }

    /// Why the component is drawn without the effect.
    pub fn error(&self) -> Option<&str> {
        self.0.error.get().map(String::as_str)
    }

    /// Called by a renderer that cannot run the effect. Only the first reason
    /// is kept.
    pub fn refuse(&self, why: &str) {
        if self.0.error.set(why.to_owned()).is_ok() {
            let mut refused = REFUSED.lock().unwrap_or_else(PoisonError::into_inner);
            refused.push(format!("Component shader not applied: {why}"));
        }
    }

    /// For a renderer's cache: alive while some component may use the effect.
    pub fn downgrade(&self) -> Weak<ShaderSource> {
        Arc::downgrade(&self.0)
    }
}

/// Takes the reasons given since the last call, for the host to log.
pub fn take_refused_shaders() -> Vec<String> {
    let mut refused = REFUSED.lock().unwrap_or_else(PoisonError::into_inner);
    std::mem::take(&mut refused)
}

/// An [`EffectShader`] with its numbers, as one component uses it.
#[derive(Debug, Clone, PartialEq)]
pub struct ShaderEffect {
    /// The effect.
    pub shader: EffectShader,
    /// What `value(i)` returns.
    pub values: [f32; SHADER_VALUES],
    /// How far from the component the effect draws, dp: the height of a wave,
    /// the radius of a halo. What falls farther is cut.
    pub reach: f32,
}

impl ShaderEffect {
    /// `shader` with every number 0 and nothing drawn around the component.
    pub fn new(shader: &EffectShader) -> Self {
        Self {
            shader: shader.clone(),
            values: [0.0; SHADER_VALUES],
            reach: 0.0,
        }
    }

    /// The first numbers (builder); what goes past the 16th is left out.
    #[must_use]
    pub fn with_values(mut self, values: &[f32]) -> Self {
        for (slot, value) in self.values.iter_mut().zip(values) {
            *slot = *value;
        }
        self
    }

    /// How far from the component it draws, dp (builder).
    #[must_use]
    pub fn with_reach(mut self, reach: f32) -> Self {
        self.reach = reach;
        self
    }

    /// `reach`, or 0 when it is not a usable number.
    pub fn safe_reach(&self) -> f32 {
        if self.reach.is_finite() {
            self.reach.clamp(0.0, 4096.0)
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_reason_is_kept_and_logged() {
        let shader = EffectShader::new("fn effect");
        let same = shader.clone();
        assert!(shader == same && shader != EffectShader::new("fn effect"));
        assert_eq!(shader.error(), None);
        shader.refuse("first");
        same.refuse("second");
        assert_eq!(shader.error(), Some("first"));
        let logged = take_refused_shaders();
        assert_eq!(logged.iter().filter(|m| m.ends_with("first")).count(), 1);
        assert!(!logged.iter().any(|m| m.ends_with("second")));
    }

    #[test]
    fn values_past_the_last_are_left_out() {
        let shader = EffectShader::new("");
        let effect = ShaderEffect::new(&shader)
            .with_values(&[1.0; 20])
            .with_reach(f32::NAN);
        assert_eq!(effect.values, [1.0; SHADER_VALUES]);
        assert_eq!(effect.safe_reach(), 0.0);
    }
}
