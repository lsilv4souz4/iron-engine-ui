//! WGSL of the flat renderer -> HLSL (naga) -> Direct3D 11 bytecode (FXC).
#![allow(unsafe_code)]

#[path = "../tests/support/wgsl.rs"]
mod wgsl;

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = here.join("shaders");
    for module in wgsl::MODULES {
        let wgsl = wgsl::source(module)?;
        let (hlsl, names) = tool::to_hlsl(&wgsl)?;
        std::fs::write(out.join(format!("{}.hlsl", module.name)), &hlsl)?;
        for (pair, vertex, fragment) in module.pairs {
            for (entry, profile, ext) in [(vertex, "vs_5_0", "vs"), (fragment, "ps_5_0", "ps")] {
                let entry = names.get(*entry).ok_or("entry point not found")?;
                let code = tool::compile(&hlsl, entry, profile)?;
                println!("{pair}.{ext}: {} bytes", code.len());
                std::fs::write(out.join(format!("{pair}.{ext}.cso")), code)?;
            }
        }
    }
    std::fs::write(out.join(wgsl::FINGERPRINT), wgsl::fingerprint()?)?;
    Ok(())
}

#[cfg(windows)]
mod tool {
    use std::collections::HashMap;

    use naga::back::hlsl;
    use windows::core::PCSTR;
    use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};

    type Failure = Box<dyn std::error::Error>;

    /// The HLSL and, by WGSL name, the entry points as the HLSL names them.
    pub fn to_hlsl(wgsl: &str) -> Result<(String, HashMap<String, String>), Failure> {
        let module = naga::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .map_err(|e| format!("{e:?}"))?;
        let mut binding_map = hlsl::BindingMap::default();
        let mut samplers = hlsl::SamplerIndexBufferBindingMap::default();
        for (_, global) in module.global_variables.iter() {
            let Some(binding) = global.binding else {
                continue;
            };
            // The uniform block in b0; a texture in t<4 * group + binding>.
            let register = if global.space == naga::AddressSpace::Uniform {
                0
            } else {
                binding.group * 4 + binding.binding
            };
            let target = hlsl::BindTarget {
                register,
                ..Default::default()
            };
            binding_map.insert(binding, target);
            // Only to please the writer: `direct_samplers` drops the heap.
            samplers.insert(
                hlsl::SamplerIndexBufferKey {
                    group: binding.group,
                },
                target,
            );
        }
        let options = hlsl::Options {
            sampler_buffer_binding_map: samplers,
            shader_model: hlsl::ShaderModel::V5_0,
            binding_map,
            fake_missing_bindings: false,
            ..Default::default()
        };
        let pipeline = hlsl::PipelineOptions::default();
        let mut text = String::new();
        let reflection =
            hlsl::Writer::new(&mut text, &options, &pipeline).write(&module, &info, None)?;
        let names = module
            .entry_points
            .iter()
            .zip(reflection.entry_point_names)
            .filter_map(|(entry, name)| Some((entry.name.clone(), name.ok()?)))
            .collect();
        Ok((direct_samplers(&text), names))
    }

    /// naga reaches samplers through the Direct3D 12 sampler heap; Direct3D 11
    /// binds each one to its own `s` register.
    fn direct_samplers(hlsl: &str) -> String {
        let mut out = String::with_capacity(hlsl.len());
        let mut slot = 0;
        for line in hlsl.lines() {
            if line.starts_with("SamplerState nagaSamplerHeap")
                || line.starts_with("SamplerComparisonState nagaComparisonSamplerHeap")
                || line.starts_with("StructuredBuffer<uint> nagaGroup")
            {
                continue;
            }
            let sampler = line
                .strip_prefix("static const SamplerState ")
                .and_then(|rest| rest.split_once(" = nagaSamplerHeap["));
            match sampler {
                Some((name, _)) => {
                    out.push_str(&format!("SamplerState {name} : register(s{slot});"));
                    slot += 1;
                }
                None => out.push_str(line),
            }
            out.push('\n');
        }
        out
    }

    pub fn compile(hlsl: &str, entry: &str, profile: &str) -> Result<Vec<u8>, Failure> {
        let entry = std::ffi::CString::new(entry)?;
        let profile = std::ffi::CString::new(profile)?;
        let mut code = None;
        let mut errors = None;
        // SAFETY: the source and names are valid for the call; a returned blob
        // owns `GetBufferSize` bytes at `GetBufferPointer`.
        let result = unsafe {
            D3DCompile(
                hlsl.as_ptr().cast(),
                hlsl.len(),
                PCSTR::null(),
                None,
                None,
                PCSTR(entry.as_ptr().cast()),
                PCSTR(profile.as_ptr().cast()),
                D3DCOMPILE_OPTIMIZATION_LEVEL3,
                0,
                &mut code,
                Some(&mut errors),
            )
        };
        if let Err(error) = result {
            let detail = errors
                // SAFETY: the source and names are valid for the call; a returned blob
                // owns `GetBufferSize` bytes at `GetBufferPointer`.
                .map(|blob| unsafe {
                    let bytes = std::slice::from_raw_parts(
                        blob.GetBufferPointer().cast::<u8>(),
                        blob.GetBufferSize(),
                    );
                    String::from_utf8_lossy(bytes).into_owned()
                })
                .unwrap_or_default();
            return Err(format!("{error}: {detail}").into());
        }
        let blob = code.ok_or("no bytecode")?;
        // SAFETY: the source and names are valid for the call; a returned blob
        // owns `GetBufferSize` bytes at `GetBufferPointer`.
        Ok(unsafe {
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
                .to_vec()
        })
    }
}

#[cfg(not(windows))]
fn main() {}
