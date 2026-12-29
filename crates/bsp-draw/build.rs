//! Lists the app's icons (`assets/ui-icons/*.svg`) as a table of name and source, so an icon added
//! there can be drawn here without a second list.

use std::fmt::Write as _;
use std::path::PathBuf;

fn main() -> std::io::Result<()> {
    let folder = PathBuf::from("../../assets/ui-icons");
    println!("cargo::rerun-if-changed={}", folder.display());
    let mut names: Vec<PathBuf> = std::fs::read_dir(&folder)?
        .map(|entry| Ok(entry?.path()))
        .collect::<std::io::Result<_>>()?;
    names.retain(|path| path.extension().is_some_and(|kind| kind == "svg"));
    names.sort();
    let mut table = "/// Every icon of the app: its name and its SVG.\n\
                     static ICONS: &[(&str, &[u8])] = &[\n"
        .to_owned();
    for path in names {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let file = std::path::absolute(&path)?;
        let file = file.to_string_lossy();
        // A string's text does not fail to take more.
        let _infallible = writeln!(table, "    ({name:?}, include_bytes!({file:?})),");
    }
    table.push_str("];\n");
    let out = std::env::var_os("OUT_DIR").map(PathBuf::from).unwrap_or_default();
    std::fs::write(out.join("icons.rs"), table)
}
