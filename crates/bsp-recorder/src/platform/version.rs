//! The names in a program file's version resource, for a game the user adds by its program file
//! (`crate::control` submodule `games`): `GetFileVersionInfoW` copies the resource out of the file
//! on disk and `VerQueryValueW` finds the strings in that copy. No process is opened or read
//! (rule `anticheat`, AC-02): the file is the one the user picked, read like Explorer's
//! Properties page reads it.
//!
//! - **Language.** The strings sit under a language and code page. The pairs of the resource's
//!   translation table come first, then US English in Unicode and in Windows Latin 1, the pairs
//!   most programs carry \[untested\]; the first pair that holds the string wins.
//! - **Reading.** `VerQueryValueW` answers with a pointer into the copy. The words are read from
//!   the copy at that pointer's offset, only when the whole value lies inside it, so no pointer
//!   from the system is dereferenced.
#![warn(clippy::indexing_slicing)]

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;

use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::core::PCWSTR;

use super::wide;

/// The language and code page pairs tried after the translation table (module doc, Language).
const FALLBACK_PAIRS: [(u16, u16); 2] = [(0x0409, 0x04B0), (0x0409, 0x04E4)];

/// The two names a version resource may carry, in the order a game's name prefers them.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ProgramNames {
    /// `ProductName`.
    pub product: Option<String>,
    /// `FileDescription`.
    pub description: Option<String>,
}

/// The names in the version resource of the program at `path`; none when it has no resource or
/// cannot be read.
pub(crate) fn program_names(path: &Path) -> ProgramNames {
    let Some(block) = version_block(path) else { return ProgramNames::default() };
    let mut pairs = translations(&block);
    pairs.extend(FALLBACK_PAIRS);
    let named = |key: &str| pairs.iter().find_map(|&pair| string(&block, pair, key));
    ProgramNames { product: named("ProductName"), description: named("FileDescription") }
}

/// The resource copied out of the file, in words so every value in it is aligned.
fn version_block(path: &Path) -> Option<Vec<u32>> {
    let file: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: `file` is NUL-terminated and lives for the call; no handle is asked for.
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(file.as_ptr()), None) };
    let words = usize::try_from(size).ok()?.div_ceil(4);
    if words == 0 {
        return None;
    }
    let mut block = vec![0_u32; words];
    // SAFETY: `block` holds at least `size` bytes, the length the call is given; `file` as above.
    unsafe { GetFileVersionInfoW(PCWSTR(file.as_ptr()), None, size, block.as_mut_ptr().cast()) }
        .ok()?;
    Some(block)
}

/// The resource's language and code page pairs (`\VarFileInfo\Translation`).
fn translations(block: &[u32]) -> Vec<(u16, u16)> {
    let Some((value, bytes)) = query(block, r"\VarFileInfo\Translation") else {
        return Vec::new();
    };
    let words = words_at(block, value, bytes / 2).unwrap_or_default();
    let (pairs, _odd) = words.as_chunks::<2>();
    pairs.iter().map(|&[language, code_page]| (language, code_page)).collect()
}

/// The string `key` under the language and code page `pair`, trimmed; `None` when it is missing
/// or empty.
fn string(block: &[u32], (language, code_page): (u16, u16), key: &str) -> Option<String> {
    let sub_block = format!(r"\StringFileInfo\{language:04x}{code_page:04x}\{key}");
    let (value, chars) = query(block, &sub_block)?;
    let words = words_at(block, value, chars)?;
    let text = words.split(|&word| word == 0).next().unwrap_or_default();
    let text = String::from_utf16_lossy(text);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Where the value `sub_block` lies in `block` and its length (bytes for binary values,
/// characters for strings); `None` when the resource lacks it.
fn query(block: &[u32], sub_block: &str) -> Option<(*const c_void, usize)> {
    let name = wide(sub_block);
    let mut value: *mut c_void = std::ptr::null_mut();
    let mut len: u32 = 0;
    // SAFETY: `block` is the resource GetFileVersionInfoW filled and outlives the call; `name` is
    // NUL-terminated; both out-parameters are locals.
    let found = unsafe {
        VerQueryValueW(block.as_ptr().cast(), PCWSTR(name.as_ptr()), &raw mut value, &raw mut len)
    };
    let found = found.as_bool() && !value.is_null();
    found.then(|| (value.cast_const(), usize::try_from(len).unwrap_or(0)))
}

/// The `count` UTF-16 words at `value`, read from `block` (module doc, Reading); `None` when
/// they do not lie inside it.
fn words_at(block: &[u32], value: *const c_void, count: usize) -> Option<Vec<u16>> {
    let offset = value.addr().checked_sub(block.as_ptr().addr())?;
    let end = offset.checked_add(count.checked_mul(2)?)?;
    if !offset.is_multiple_of(2) || end > block.len().checked_mul(4)? {
        return None;
    }
    let word = |byte: usize| {
        let [b0, b1, b2, b3] = block.get(byte / 4)?.to_le_bytes();
        let low_half = byte.is_multiple_of(4);
        Some(u16::from_le_bytes(if low_half { [b0, b1] } else { [b2, b3] }))
    };
    (offset..end).step_by(2).map(word).collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A program of Windows itself carries both names in its resource, in whatever language the
    /// system shows; a file without a resource has none.
    #[test]
    fn a_program_file_names_its_product_and_its_description() {
        let root = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let names = program_names(&root.join("System32").join("cmd.exe"));
        for name in [&names.product, &names.description] {
            assert!(name.as_deref().is_some_and(|name| name.contains("Windows")), "{names:?}");
        }
        let missing = root.join("System32").join("bsp-recorder-no-such-program.exe");
        assert_eq!(program_names(&missing), ProgramNames::default());
    }
}
