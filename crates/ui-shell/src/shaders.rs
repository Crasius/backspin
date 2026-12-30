//! The shaders as the graphics card takes them: bytecode, compiled when the source changes and
//! committed beside it (`shaders/bytecode/`), as `bsp-gpu`'s are, so the app never compiles anything
//! or loads the compiler.
//!
//! - `made_of.txt` holds a hash of the source; a test compares it with the source of today, so a
//!   change without its bytecode fails.
//! - **After a change**, on Windows: `cargo test -p ui-shell --lib write_the_bytecode -- --ignored`.

/// The corners of the triangles (`vs_4_0`).
pub(crate) const CORNER: &[u8] = include_bytes!("shaders/bytecode/corner.cso");
/// The pixels of the window (`ps_4_0`).
pub(crate) const WINDOW: &[u8] = include_bytes!("shaders/bytecode/window.cso");
/// The pixels of the tests' pictures, the same on every card (`ps_4_0`).
#[cfg(any(test, feature = "test-support"))]
pub(crate) const EXACT: &[u8] = include_bytes!("shaders/bytecode/exact.cso");

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use windows::core::{PCSTR, s};

    use super::*;
    use crate::platform::compile::compile;

    const SOURCE: &str = include_str!("shaders/ui.hlsl");
    /// Every entry point of the source, the profile it is compiled for, and what became of it.
    const ENTRIES: [(&str, PCSTR, PCSTR, &[u8]); 3] = [
        ("corner", s!("corner"), s!("vs_4_0"), CORNER),
        ("window", s!("window"), s!("ps_4_0"), WINDOW),
        ("exact", s!("exact"), s!("ps_4_0"), EXACT),
    ];

    /// `made_of.txt` for the source of today: its FNV-1a hash, whatever its line ends.
    fn made_of() -> String {
        let hash = SOURCE
            .bytes()
            .filter(|byte| *byte != b'\r')
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
            });
        format!("ui.hlsl {hash:016x}\n")
    }

    #[test]
    fn the_bytecode_is_of_the_source_of_today() {
        let noted = include_str!("shaders/bytecode/made_of.txt");
        let is_same = noted.trim_end() == made_of().trim_end();
        assert!(is_same, "the source changed: write its bytecode anew (module doc)");
        for (name, .., code) in ENTRIES {
            assert!(code.starts_with(b"DXBC"), "{name}");
        }
    }

    #[test]
    #[ignore = "writes: the bytecode of every shader into the source tree"]
    fn write_the_bytecode() {
        let crate_folder = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo names it");
        let folder = PathBuf::from(crate_folder).join("src/shaders/bytecode");
        for (name, entry, profile, _) in ENTRIES {
            let code = compile(SOURCE, entry, profile).expect(name);
            std::fs::write(folder.join(format!("{name}.cso")), code).expect(name);
        }
        std::fs::write(folder.join("made_of.txt"), made_of()).expect("the hash");
    }
}
