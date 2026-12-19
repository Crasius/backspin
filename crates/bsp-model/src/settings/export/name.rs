//! An export's file name: `<the clip's file stem> - <preset name>.mp4`,
//! for example `THE FINALS 2026-11-15 21-30-15 Triple kill - Discord.mp4`. A taken name gets
//! ` (2)` to ` (99)`, as library names do; an export never overwrites, since the older file may
//! be the one an upload dialog holds open.

/// The highest collision suffix tried, ` (99)`.
const MAX_SUFFIX: u32 = 99;

/// What a preset's name leaves for a file name when it is empty or only holds characters a
/// file name cannot.
const FALLBACK: &str = "Export";

/// The export's file name for the clip of file stem `stem` and the preset named `preset_name`:
/// the first of `<stem> - <name>.mp4`, `<stem> - <name> (2).mp4` .. ` (99).mp4` that
/// `is_taken` says is free; `None` when every one is taken. The stem is a file's own and stays
/// as it is; the preset's name goes through [`file_safe`].
pub fn export_file_name(
    stem: &str,
    preset_name: &str,
    is_taken: impl Fn(&str) -> bool,
) -> Option<String> {
    let base = format!("{stem} - {}", file_safe(preset_name));
    std::iter::once(format!("{base}.mp4"))
        .chain((2..=MAX_SUFFIX).map(|n| format!("{base} ({n}).mp4")))
        .find(|name| !is_taken(name))
}

/// `name` with the characters a Windows file name cannot hold left out (`<>:"/\|?*` and the
/// control characters), without spaces at its start and spaces or dots at its end, which
/// Windows drops; "Export" when nothing is left.
pub fn file_safe(name: &str) -> String {
    let kept: String =
        name.chars().filter(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c)).collect();
    let trimmed = kept.trim_start().trim_end_matches([' ', '.']);
    if trimmed.is_empty() { FALLBACK.to_owned() } else { trimmed.to_owned() }
}
