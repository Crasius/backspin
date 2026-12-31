//! What the pages in `docs/addons` show is compiled: every block of Rust there stands, line by line,
//! in one of the files beside this one. The first add-on is what `backspin new` lays down, which
//! the test of the tool builds.
#![expect(dead_code, reason = "the examples are shown, not run")]
#![expect(
    clippy::needless_pass_by_value,
    clippy::struct_field_names,
    clippy::unused_self,
    reason = "they read as an add-on is written, which asks for no such care"
)]

#[path = "docs/cookbook.rs"]
mod cookbook;
#[path = "docs/design.rs"]
mod design;
#[path = "docs/places.rs"]
mod places;
#[path = "docs/player.rs"]
mod player;
#[path = "docs/readme.rs"]
mod readme;
#[path = "docs/regions.rs"]
mod regions;
#[path = "docs/views.rs"]
mod views;

use std::path::Path;

/// What `backspin new clip-goal page` writes.
fn first_addon() -> String {
    include_str!("../../../tools/backspin/templates/page/lib.rs").replace("MyAddon", "ClipGoal")
}

const COMPILED: [&str; 7] = [
    include_str!("docs/cookbook.rs"),
    include_str!("docs/design.rs"),
    include_str!("docs/places.rs"),
    include_str!("docs/player.rs"),
    include_str!("docs/readme.rs"),
    include_str!("docs/regions.rs"),
    include_str!("docs/views.rs"),
];

/// Its lines without what depends on where they stand.
fn plain(code: &str) -> Vec<&str> {
    code.lines().map(str::trim).filter(|line| !line.is_empty()).collect()
}

/// The blocks of Rust on a page, with the line each begins in.
fn blocks(page: &str) -> Vec<(usize, String)> {
    let mut blocks = Vec::new();
    let mut open: Option<(usize, String)> = None;
    for (at, line) in page.lines().enumerate() {
        match &mut open {
            Some(_) if line == "```" => blocks.extend(open.take()),
            Some((_, block)) => {
                block.push_str(line);
                block.push('\n');
            }
            None if line == "```rust" => open = Some((at + 2, String::new())),
            None => {}
        }
    }
    blocks
}

#[test]
fn every_example_on_the_pages_is_one_that_compiles() {
    let first = first_addon();
    let compiled: Vec<Vec<&str>> =
        COMPILED.into_iter().chain([first.as_str()]).map(plain).collect();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/addons");
    let mut unknown = Vec::new();
    let mut count = 0;
    for page in std::fs::read_dir(folder).unwrap() {
        let page = page.unwrap().path();
        if page.extension().is_none_or(|kind| kind != "md") {
            continue;
        }
        let text = std::fs::read_to_string(&page).unwrap();
        for (line, block) in blocks(&text) {
            count += 1;
            let block = plain(&block);
            if !compiled.iter().any(|own| own.windows(block.len()).any(|part| part == block)) {
                unknown.push(format!("{}:{line}", page.display()));
            }
        }
    }
    assert!(count > 20, "the blocks are found: {count}");
    assert!(
        unknown.is_empty(),
        "put these into crates/backspin/tests/docs, where they are compiled:\n{}",
        unknown.join("\n")
    );
}
