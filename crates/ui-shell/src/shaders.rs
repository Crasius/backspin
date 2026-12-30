//! The shaders as the graphics card takes them: bytecode, compiled when the source changes and
//! committed beside it (`shaders/bytecode/`), as `bsp-gpu`'s are, so the app never compiles anything
//! or loads the compiler.
//!
//! - `made_of.txt` holds a hash of the source; a test compares it with the source of today, so a
//!   change without its bytecode fails. Another compiles every source again and compares the bytes.
//! - **After a change**, on Windows: `cargo test -p ui-shell --lib write_the_bytecode -- --ignored`.

/// The corners of the triangles (`vs_4_0`).
pub(crate) const CORNER: &[u8] = include_bytes!("shaders/bytecode/corner.cso");
/// The pixels of the window (`ps_4_0`).
pub(crate) const WINDOW: &[u8] = include_bytes!("shaders/bytecode/window.cso");
/// A triangle over a whole target (`vs_4_0`).
pub(crate) const SCREEN: &[u8] = include_bytes!("shaders/bytecode/screen.cso");
/// A film's picture in RGB (`ps_4_0`).
pub(crate) const FILM: &[u8] = include_bytes!("shaders/bytecode/film.cso");
/// The pixels of the tests' pictures, the same on every card (`ps_4_0`).
#[cfg(any(test, feature = "test-support"))]
pub(crate) const EXACT: &[u8] = include_bytes!("shaders/bytecode/exact.cso");

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use windows::core::{PCSTR, s};

    use super::*;
    use crate::platform::compile::compile;

    const UI: &str = include_str!("shaders/ui.hlsl");
    const FILMS: &str = include_str!("shaders/film.hlsl");
    /// Every entry point, its source, the profile it is compiled for, and what became of it.
    const ENTRIES: [(&str, &str, PCSTR, PCSTR, &[u8]); 5] = [
        ("corner", UI, s!("corner"), s!("vs_4_0"), CORNER),
        ("window", UI, s!("window"), s!("ps_4_0"), WINDOW),
        ("exact", UI, s!("exact"), s!("ps_4_0"), EXACT),
        ("screen", FILMS, s!("screen"), s!("vs_4_0"), SCREEN),
        ("film", FILMS, s!("film"), s!("ps_4_0"), FILM),
    ];

    /// `made_of.txt` for the sources of today: the FNV-1a hash of each, whatever its line ends.
    fn made_of() -> String {
        let hash = |source: &str| {
            source
                .bytes()
                .filter(|byte| *byte != b'\r')
                .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
                })
        };
        format!("ui.hlsl {:016x}\nfilm.hlsl {:016x}\n", hash(UI), hash(FILMS))
    }

    #[test]
    fn the_bytecode_is_of_the_source_of_today() {
        let noted = include_str!("shaders/bytecode/made_of.txt");
        let is_same = noted.lines().eq(made_of().lines());
        assert!(is_same, "the source changed: write its bytecode anew (module doc)");
        for (name, .., code) in ENTRIES {
            assert!(code.starts_with(b"DXBC"), "{name}");
        }
    }

    /// A bytecode whose hash was written without it would pass the test above.
    #[test]
    fn the_bytecode_is_what_the_compiler_makes_of_the_source() {
        for (name, source, entry, profile, code) in ENTRIES {
            let made = compile(source, entry, profile).expect(name);
            assert!(made == code, "{name}: write it anew (module doc)");
        }
    }

    #[test]
    #[ignore = "writes: the bytecode of every shader into the source tree"]
    fn write_the_bytecode() {
        let crate_folder = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo names it");
        let folder = PathBuf::from(crate_folder).join("src/shaders/bytecode");
        for (name, source, entry, profile, _) in ENTRIES {
            let code = compile(source, entry, profile).expect(name);
            std::fs::write(folder.join(format!("{name}.cso")), code).expect(name);
        }
        std::fs::write(folder.join("made_of.txt"), made_of()).expect("the hash");
    }
}
