//! Stand-in for `fxc.exe` when cross-compiling: produces the shader objects
//! that gpui_renderer_d3d11's build script expects in `GPUI_SHADERS_DIR`,
//! using the compiler library that ships with Windows.
//!
//! usage: compile-shaders <shaders.hlsl> <output directory>

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use std::{fs, path::Path};

    use anyhow::{Context as _, bail};
    use windows::{
        Win32::Graphics::Direct3D::{
            Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile},
            ID3DBlob,
        },
        core::PCSTR,
    };

    // Keep in step with gpui_renderer_d3d11's build.rs.
    const MODULES: [&str; 8] = [
        "quad",
        "opaque_quad",
        "shadow",
        "path_tile",
        "underline",
        "monochrome_sprite",
        "subpixel_sprite",
        "polychrome_sprite",
    ];
    const STAGES: [(&str, &str); 2] = [("vertex", "vs"), ("fragment", "ps")];

    fn bytes(blob: &ID3DBlob) -> &[u8] {
        // SAFETY: the blob owns this buffer and outlives the borrow.
        unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()) }
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    let [source, out_dir] = args.as_slice() else {
        bail!("usage: compile-shaders <shaders.hlsl> <output directory>");
    };
    let source = fs::read(source).with_context(|| format!("cannot read {source}"))?;
    fs::create_dir_all(out_dir)?;
    for module in MODULES {
        for (stage, suffix) in STAGES {
            let entry = format!("{module}_{stage}\0");
            let profile = format!("{suffix}_4_1\0");
            let (mut code, mut errors) = (None, None);
            // SAFETY: both names are NUL-terminated and every buffer outlives the call.
            let result = unsafe {
                D3DCompile(
                    source.as_ptr().cast(),
                    source.len(),
                    PCSTR::null(),
                    None,
                    None,
                    PCSTR(entry.as_ptr()),
                    PCSTR(profile.as_ptr()),
                    D3DCOMPILE_OPTIMIZATION_LEVEL3,
                    0,
                    &mut code,
                    Some(&mut errors),
                )
            };
            if let Err(e) = result {
                let detail = errors
                    .as_ref()
                    .map(|b| String::from_utf8_lossy(bytes(b)).into_owned());
                bail!("{module}_{stage}: {e}\n{}", detail.unwrap_or_default());
            }
            let code = code.context("the compiler returned no code")?;
            fs::write(
                Path::new(out_dir).join(format!("{module}_{suffix}.cso")),
                bytes(&code),
            )?;
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("runs on Windows only");
    std::process::exit(1);
}
