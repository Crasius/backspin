//! The compute shaders as the graphics card takes them: bytecode (`cs_5_0`), compiled when a
//! source changes and committed beside it (`shaders/bytecode/`), so no recorder compiles anything
//! or loads the compiler (`d3dcompiler_47.dll`). They are not compiled by the build: a release is
//! built on Linux, where the compiler does not exist (`ci/build-release.sh`).
//!
//! - **What stands for what** (`SOURCES` in the tests). Each bytecode is made of the pass's source,
//!   behind the tone map's where it reads a capture, with the compiler's float rules of that pass.
//!   `made_of.txt` holds a hash of both per shader; a test compares it with the sources of today,
//!   on any system, so a changed source without its bytecode fails. Another compiles every source
//!   again and compares the bytes.
//! - **After a change of a source**, on Windows:
//!   `cargo test -p bsp-gpu --lib write_the_bytecode -- --ignored`, then the GPU tests of the
//!   crate, which hold every pass against the CPU's own math.
//! - The driver checks a bytecode when the shader is created from it; one it refuses fails the
//!   start of the session, as a failed compile did.

/// One compiled pass.
#[derive(Clone, Copy)]
pub(crate) struct Shader {
    pub(crate) name: &'static str,
    pub(crate) code: &'static [u8],
}

/// The conversion to NV12 (`convert`).
pub(crate) const CONVERT: Shader =
    Shader { name: "convert", code: include_bytes!("shaders/bytecode/convert.cso") };
/// The conversion to AYUV, 4:4:4.
pub(crate) const CONVERT_444: Shader =
    Shader { name: "convert_444", code: include_bytes!("shaders/bytecode/convert_444.cso") };
/// The region pass (`regions`).
pub(crate) const REGIONS: Shader =
    Shader { name: "regions", code: include_bytes!("shaders/bytecode/regions.cso") };
/// The black-capture check's thumbnail (`thumbnail`).
pub(crate) const THUMBNAIL: Shader =
    Shader { name: "thumbnail", code: include_bytes!("shaders/bytecode/thumbnail.cso") };
/// The picture of a new video (`compose`).
pub(crate) const COMPOSE: Shader =
    Shader { name: "compose", code: include_bytes!("shaders/bytecode/compose.cso") };
/// Its layers on a picture that is scaled afterwards.
pub(crate) const LAY: Shader =
    Shader { name: "lay", code: include_bytes!("shaders/bytecode/lay.cso") };
/// The small picture of a still (`shrink`).
pub(crate) const SHRINK: Shader =
    Shader { name: "shrink", code: include_bytes!("shaders/bytecode/shrink.cso") };
/// A film into a texture (`film`).
pub(crate) const FILM: Shader =
    Shader { name: "film", code: include_bytes!("shaders/bytecode/film.cso") };
/// The same into a layer's place in the composer's buffer.
pub(crate) const FILM_LAYER: Shader =
    Shader { name: "film_layer", code: include_bytes!("shaders/bytecode/film_layer.cso") };

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::gpu_tests::device;
    use crate::platform::compile::{FloatRules, compile};
    use crate::platform::compute::ComputeShader;

    const TONE_MAP: &str = include_str!("shaders/tone_map.hlsl");
    /// The line that turns the conversion into its 4:4:4 variant.
    const FULL_CHROMA: &str = "#define FULL_CHROMA 1\n";

    /// The line that turns the composing pass into the one that only puts the layers on.
    const LAY_ALONE: &str = "#define LAY 1\n";

    /// The line that has a film drawn into the composer's buffer.
    const INTO_BUFFER: &str = "#define INTO_BUFFER 1\n";

    /// Every shader with the parts of its source in order and its float rules.
    pub(crate) const SOURCES: [(Shader, &[&str], FloatRules); 9] = [
        (CONVERT, &[TONE_MAP, include_str!("shaders/convert.hlsl")], FloatRules::Fast),
        (
            CONVERT_444,
            &[FULL_CHROMA, TONE_MAP, include_str!("shaders/convert.hlsl")],
            FloatRules::Fast,
        ),
        (REGIONS, &[TONE_MAP, include_str!("shaders/regions.hlsl")], FloatRules::Ieee),
        (THUMBNAIL, &[TONE_MAP, include_str!("shaders/thumbnail.hlsl")], FloatRules::Fast),
        (COMPOSE, &[include_str!("shaders/compose.hlsl")], FloatRules::Ieee),
        (LAY, &[LAY_ALONE, include_str!("shaders/compose.hlsl")], FloatRules::Ieee),
        (SHRINK, &[include_str!("shaders/shrink.hlsl")], FloatRules::Ieee),
        (FILM, &[include_str!("shaders/film.hlsl")], FloatRules::Ieee),
        (FILM_LAYER, &[INTO_BUFFER, include_str!("shaders/film.hlsl")], FloatRules::Ieee),
    ];

    /// `made_of.txt` for the sources of today: a line per shader with the FNV-1a hash of its float
    /// rules and its source.
    fn made_of() -> String {
        let line = |(shader, parts, rules): &(Shader, &[&str], FloatRules)| {
            let text = format!("{rules:?}\n{}", parts.concat());
            let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
            });
            format!("{} {hash:016x}\n", shader.name)
        };
        SOURCES.iter().map(line).collect()
    }

    #[test]
    fn every_bytecode_is_of_its_source_of_today() {
        assert_eq!(
            include_str!("shaders/bytecode/made_of.txt"),
            made_of(),
            "a shader's source changed: write its bytecode anew (module doc)"
        );
        for (shader, ..) in SOURCES {
            assert!(shader.code.starts_with(b"DXBC"), "{}", shader.name);
        }
    }

    /// A bytecode whose hash was written without it would pass the test above.
    #[test]
    fn every_bytecode_is_what_the_compiler_makes_of_its_source() {
        std::thread::scope(|scope| {
            for (shader, parts, rules) in SOURCES {
                scope.spawn(move || {
                    let code = compile(&parts.concat(), rules).expect(shader.name);
                    assert!(code == shader.code, "{}: write it anew (module doc)", shader.name);
                });
            }
        });
    }

    #[test]
    #[ignore = "gpu: creates a shader of a damaged bytecode"]
    fn a_damaged_bytecode_is_an_error_and_no_shader() {
        let device = device();
        assert!(ComputeShader::new(&device, CONVERT).is_ok());
        let mut code = CONVERT.code.to_vec();
        let middle = code.len() / 2;
        code[middle] ^= 0xff;
        let damaged = Shader { name: "damaged", code: code.leak() };
        assert!(ComputeShader::new(&device, damaged).is_err());
    }

    #[test]
    #[ignore = "writes: the bytecode of every shader into the source tree"]
    fn write_the_bytecode() {
        let crate_folder = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo names it");
        let folder = PathBuf::from(crate_folder).join("src/shaders/bytecode");
        for (shader, parts, rules) in SOURCES {
            let code = compile(&parts.concat(), rules).expect(shader.name);
            std::fs::write(folder.join(format!("{}.cso", shader.name)), code).unwrap();
        }
        std::fs::write(folder.join("made_of.txt"), made_of()).unwrap();
    }
}
