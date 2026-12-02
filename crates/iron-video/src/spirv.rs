//! The two shaders of the conversion pass, assembled as SPIR-V words.
//!
//! The YCbCr conversion only works through a *combined* image sampler with an
//! immutable sampler, which WGSL (and so naga) cannot express; the shaders
//! are small enough to write out by hand instead.

/// Opcodes and enumerants used below (SPIR-V 1.0 specification).
mod op {
    pub const CAPABILITY: u16 = 17;
    pub const MEMORY_MODEL: u16 = 14;
    pub const ENTRY_POINT: u16 = 15;
    pub const EXECUTION_MODE: u16 = 16;
    pub const DECORATE: u16 = 71;
    pub const TYPE_VOID: u16 = 19;
    pub const TYPE_INT: u16 = 21;
    pub const TYPE_FLOAT: u16 = 22;
    pub const TYPE_VECTOR: u16 = 23;
    pub const TYPE_IMAGE: u16 = 25;
    pub const TYPE_SAMPLED_IMAGE: u16 = 27;
    pub const TYPE_POINTER: u16 = 32;
    pub const TYPE_FUNCTION: u16 = 33;
    pub const CONSTANT: u16 = 43;
    pub const FUNCTION: u16 = 54;
    pub const FUNCTION_END: u16 = 56;
    pub const VARIABLE: u16 = 59;
    pub const LOAD: u16 = 61;
    pub const STORE: u16 = 62;
    pub const COMPOSITE_CONSTRUCT: u16 = 80;
    pub const IMAGE_SAMPLE_IMPLICIT_LOD: u16 = 87;
    pub const CONVERT_S_TO_F: u16 = 111;
    pub const F_SUB: u16 = 131;
    pub const F_MUL: u16 = 133;
    pub const SHIFT_LEFT_LOGICAL: u16 = 196;
    pub const BITWISE_AND: u16 = 199;
    pub const LABEL: u16 = 248;
    pub const RETURN: u16 = 253;

    pub const SHADER: u32 = 1;
    pub const LOGICAL: u32 = 0;
    pub const GLSL450: u32 = 1;
    pub const VERTEX: u32 = 0;
    pub const FRAGMENT: u32 = 4;
    pub const ORIGIN_UPPER_LEFT: u32 = 7;
    pub const BUILT_IN: u32 = 11;
    pub const LOCATION: u32 = 30;
    pub const BINDING: u32 = 33;
    pub const DESCRIPTOR_SET: u32 = 34;
    pub const POSITION: u32 = 0;
    pub const VERTEX_INDEX: u32 = 42;
    pub const UNIFORM_CONSTANT: u32 = 0;
    pub const INPUT: u32 = 1;
    pub const OUTPUT: u32 = 3;
    pub const DIM_2D: u32 = 1;
}

#[derive(Default)]
struct Asm {
    words: Vec<u32>,
    bound: u32,
}

impl Asm {
    fn id(&mut self) -> u32 {
        self.bound += 1;
        self.bound
    }

    fn op(&mut self, code: u16, operands: &[u32]) {
        let count = operands.len() as u32 + 1;
        self.words.push((count << 16) | u32::from(code));
        self.words.extend_from_slice(operands);
    }

    fn finish(self) -> Vec<u32> {
        let mut out = vec![0x0723_0203, 0x0001_0000, 0, self.bound + 1, 0];
        out.extend(self.words);
        out
    }
}

/// `text` as a nul-terminated literal string, padded to whole words.
fn string(text: &str) -> Vec<u32> {
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(0);
    while !bytes.len().is_multiple_of(4) {
        bytes.push(0);
    }
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect()
}

fn entry(model: u32, main: u32, interface: &[u32]) -> Vec<u32> {
    let mut words = vec![model, main];
    words.extend(string("main"));
    words.extend_from_slice(interface);
    words
}

/// Full-screen triangle; `uv` at location 0 runs 0..1 across the target.
pub(crate) fn vertex() -> Vec<u32> {
    let mut a = Asm::default();
    let [main, index, position, uv_out] = [a.id(), a.id(), a.id(), a.id()];
    let [void, function, int, float, vec2, vec4] = [a.id(), a.id(), a.id(), a.id(), a.id(), a.id()];
    let [in_int, out_vec4, out_vec2] = [a.id(), a.id(), a.id()];
    let [one_i, two_i, zero_f, one_f, two_f] = [a.id(), a.id(), a.id(), a.id(), a.id()];
    let label = a.id();
    let [i, shifted, xi, yi, x, y, uv, x2, px, y2, py, pos] = [
        a.id(),
        a.id(),
        a.id(),
        a.id(),
        a.id(),
        a.id(),
        a.id(),
        a.id(),
        a.id(),
        a.id(),
        a.id(),
        a.id(),
    ];
    a.op(op::CAPABILITY, &[op::SHADER]);
    a.op(op::MEMORY_MODEL, &[op::LOGICAL, op::GLSL450]);
    a.op(
        op::ENTRY_POINT,
        &entry(op::VERTEX, main, &[index, position, uv_out]),
    );
    a.op(op::DECORATE, &[index, op::BUILT_IN, op::VERTEX_INDEX]);
    a.op(op::DECORATE, &[position, op::BUILT_IN, op::POSITION]);
    a.op(op::DECORATE, &[uv_out, op::LOCATION, 0]);
    a.op(op::TYPE_VOID, &[void]);
    a.op(op::TYPE_FUNCTION, &[function, void]);
    a.op(op::TYPE_INT, &[int, 32, 1]);
    a.op(op::TYPE_FLOAT, &[float, 32]);
    a.op(op::TYPE_VECTOR, &[vec2, float, 2]);
    a.op(op::TYPE_VECTOR, &[vec4, float, 4]);
    a.op(op::TYPE_POINTER, &[in_int, op::INPUT, int]);
    a.op(op::TYPE_POINTER, &[out_vec4, op::OUTPUT, vec4]);
    a.op(op::TYPE_POINTER, &[out_vec2, op::OUTPUT, vec2]);
    a.op(op::CONSTANT, &[int, one_i, 1]);
    a.op(op::CONSTANT, &[int, two_i, 2]);
    a.op(op::CONSTANT, &[float, zero_f, 0.0f32.to_bits()]);
    a.op(op::CONSTANT, &[float, one_f, 1.0f32.to_bits()]);
    a.op(op::CONSTANT, &[float, two_f, 2.0f32.to_bits()]);
    a.op(op::VARIABLE, &[in_int, index, op::INPUT]);
    a.op(op::VARIABLE, &[out_vec4, position, op::OUTPUT]);
    a.op(op::VARIABLE, &[out_vec2, uv_out, op::OUTPUT]);
    a.op(op::FUNCTION, &[void, main, 0, function]);
    a.op(op::LABEL, &[label]);
    // uv = vec2((i << 1) & 2, i & 2): (0,0), (2,0), (0,2).
    a.op(op::LOAD, &[int, i, index]);
    a.op(op::SHIFT_LEFT_LOGICAL, &[int, shifted, i, one_i]);
    a.op(op::BITWISE_AND, &[int, xi, shifted, two_i]);
    a.op(op::BITWISE_AND, &[int, yi, i, two_i]);
    a.op(op::CONVERT_S_TO_F, &[float, x, xi]);
    a.op(op::CONVERT_S_TO_F, &[float, y, yi]);
    a.op(op::COMPOSITE_CONSTRUCT, &[vec2, uv, x, y]);
    a.op(op::STORE, &[uv_out, uv]);
    // position = vec4(uv * 2 - 1, 0, 1); Vulkan's y points down, as uv does.
    a.op(op::F_MUL, &[float, x2, x, two_f]);
    a.op(op::F_SUB, &[float, px, x2, one_f]);
    a.op(op::F_MUL, &[float, y2, y, two_f]);
    a.op(op::F_SUB, &[float, py, y2, one_f]);
    a.op(op::COMPOSITE_CONSTRUCT, &[vec4, pos, px, py, zero_f, one_f]);
    a.op(op::STORE, &[position, pos]);
    a.op(op::RETURN, &[]);
    a.op(op::FUNCTION_END, &[]);
    a.finish()
}

/// Samples the YCbCr image (set 0, binding 0, combined) at `uv`; the
/// immutable sampler converts it to RGB.
pub(crate) fn fragment() -> Vec<u32> {
    let mut a = Asm::default();
    let [main, uv_in, color, texture] = [a.id(), a.id(), a.id(), a.id()];
    let [void, function, float, vec2, vec4, image, sampled] =
        [a.id(), a.id(), a.id(), a.id(), a.id(), a.id(), a.id()];
    let [uc_sampled, in_vec2, out_vec4] = [a.id(), a.id(), a.id()];
    let [label, s, uv, rgba] = [a.id(), a.id(), a.id(), a.id()];
    a.op(op::CAPABILITY, &[op::SHADER]);
    a.op(op::MEMORY_MODEL, &[op::LOGICAL, op::GLSL450]);
    a.op(op::ENTRY_POINT, &entry(op::FRAGMENT, main, &[uv_in, color]));
    a.op(op::EXECUTION_MODE, &[main, op::ORIGIN_UPPER_LEFT]);
    a.op(op::DECORATE, &[uv_in, op::LOCATION, 0]);
    a.op(op::DECORATE, &[color, op::LOCATION, 0]);
    a.op(op::DECORATE, &[texture, op::DESCRIPTOR_SET, 0]);
    a.op(op::DECORATE, &[texture, op::BINDING, 0]);
    a.op(op::TYPE_VOID, &[void]);
    a.op(op::TYPE_FUNCTION, &[function, void]);
    a.op(op::TYPE_FLOAT, &[float, 32]);
    a.op(op::TYPE_VECTOR, &[vec2, float, 2]);
    a.op(op::TYPE_VECTOR, &[vec4, float, 4]);
    // Sampled float 2D image: no depth, not arrayed, single sample, used
    // with a sampler, format unknown.
    a.op(op::TYPE_IMAGE, &[image, float, op::DIM_2D, 0, 0, 0, 1, 0]);
    a.op(op::TYPE_SAMPLED_IMAGE, &[sampled, image]);
    a.op(
        op::TYPE_POINTER,
        &[uc_sampled, op::UNIFORM_CONSTANT, sampled],
    );
    a.op(op::TYPE_POINTER, &[in_vec2, op::INPUT, vec2]);
    a.op(op::TYPE_POINTER, &[out_vec4, op::OUTPUT, vec4]);
    a.op(op::VARIABLE, &[uc_sampled, texture, op::UNIFORM_CONSTANT]);
    a.op(op::VARIABLE, &[in_vec2, uv_in, op::INPUT]);
    a.op(op::VARIABLE, &[out_vec4, color, op::OUTPUT]);
    a.op(op::FUNCTION, &[void, main, 0, function]);
    a.op(op::LABEL, &[label]);
    a.op(op::LOAD, &[sampled, s, texture]);
    a.op(op::LOAD, &[vec2, uv, uv_in]);
    a.op(op::IMAGE_SAMPLE_IMPLICIT_LOD, &[vec4, rgba, s, uv]);
    a.op(op::STORE, &[color, rgba]);
    a.op(op::RETURN, &[]);
    a.op(op::FUNCTION_END, &[]);
    a.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_have_a_valid_header_and_whole_instructions() {
        for module in [vertex(), fragment()] {
            assert_eq!(module.first(), Some(&0x0723_0203));
            let bound = module.get(3).copied().unwrap_or(0);
            let mut at = 5;
            while let Some(&word) = module.get(at) {
                let count = (word >> 16) as usize;
                assert!(count > 0, "zero-length instruction at {at}");
                for operand in module.iter().skip(at + 1).take(count - 1) {
                    // Ids and literals here stay far below this.
                    assert!(*operand < bound.max(64) || *operand > 0x3000_0000);
                }
                at += count;
            }
            assert_eq!(at, module.len());
        }
    }

    #[test]
    fn strings_are_nul_terminated_and_padded() {
        assert_eq!(string("main"), vec![u32::from_le_bytes(*b"main"), 0]);
    }
}
