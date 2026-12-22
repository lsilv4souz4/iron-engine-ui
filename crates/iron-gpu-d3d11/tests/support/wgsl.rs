//! The WGSL of `iron-gpu-wgpu` the bytecode in `shaders/` is made from.

/// One WGSL constant of the renderer and the shader pairs compiled from it.
pub struct Module {
    pub name: &'static str,
    /// Source file (in `crates/iron-gpu-wgpu/src`) and constant of each part;
    /// the parts are joined, as the renderer joins them.
    pub parts: &'static [(&'static str, &'static str)],
    /// Output name, vertex entry, fragment entry.
    pub pairs: &'static [(&'static str, &'static str, &'static str)],
}

pub const MODULES: &[Module] = &[
    Module {
        name: "primitive",
        parts: &[("shaders.rs", "PRIMITIVE_SHADER_WGSL")],
        pairs: &[("primitive", "vs_main", "fs_main")],
    },
    Module {
        name: "text",
        parts: &[("text_pipeline.rs", "TEXT_SHADER_WGSL")],
        pairs: &[("text", "vs_main", "fs_main")],
    },
    Module {
        name: "texture",
        parts: &[("texture_pipeline.rs", "TEXTURE_SHADER_WGSL")],
        pairs: &[("texture", "vs_main", "fs_main")],
    },
    Module {
        name: "vector",
        parts: &[("vector_pipeline.rs", "VECTOR_SHADER_WGSL")],
        pairs: &[
            ("vector-fill", "vs_fill", "fs_fill"),
            ("vector-stroke", "vs_stroke", "fs_stroke"),
            ("vector-points", "vs_points", "fs_points"),
            ("vector-rects", "vs_rects", "fs_rects"),
            ("vector-segments", "vs_segments", "fs_segments"),
            ("vector-mesh", "vs_mesh", "fs_mesh"),
        ],
    },
    Module {
        name: "material",
        parts: &[("material.rs", "SHADER")],
        pairs: &[("material", "vs", "fs"), ("material-blur", "vs", "fs_blur")],
    },
    Module {
        name: "present",
        parts: &[("material.rs", "PRESENT_SHADER")],
        pairs: &[("present", "vs", "fs")],
    },
    Module {
        name: "group",
        parts: &[
            ("group_effects.rs", "GROUP_WGSL"),
            ("effects_blend.rs", "BLEND_WGSL"),
        ],
        pairs: &[("group", "vs", "fs")],
    },
];

/// File in `shaders/` with the fingerprint of the WGSL it was made from.
pub const FINGERPRINT: &str = "wgsl.fingerprint";

/// The WGSL of `module`. It is private to the renderer: read from its source.
pub fn source(module: &Module) -> Result<String, Box<dyn std::error::Error>> {
    let sources = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../iron-gpu-wgpu/src");
    let mut wgsl = String::new();
    for (file, constant) in module.parts {
        let source = std::fs::read_to_string(sources.join(file))?.replace("\r\n", "\n");
        let part = source
            .split_once(&format!("const {constant}: &str = r#\""))
            .and_then(|(_, rest)| rest.split_once("\"#;"))
            .map(|(wgsl, _)| wgsl)
            .ok_or_else(|| format!("{constant} not found in {file}"))?;
        wgsl.push_str(part);
        wgsl.push('\n');
    }
    Ok(wgsl)
}

/// FNV-1a of every module, in hexadecimal.
pub fn fingerprint() -> Result<String, Box<dyn std::error::Error>> {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for module in MODULES {
        for byte in source(module)?.bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    Ok(format!("{hash:016x}\n"))
}
