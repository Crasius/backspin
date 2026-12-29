//! What the pages in `docs/addons` show is compiled: every block of Rust there stands, line by line,
//! in one of the files beside this one.
#![expect(dead_code, reason = "the examples are shown, not run")]
#![expect(
    clippy::cast_precision_loss,
    clippy::needless_pass_by_value,
    clippy::redundant_closure,
    clippy::struct_field_names,
    clippy::unused_self,
    reason = "they read as an add-on is written, which asks for no such care"
)]

#[path = "docs/cookbook.rs"]
mod cookbook;
#[path = "docs/places.rs"]
mod places;
#[path = "docs/readme.rs"]
mod readme;
#[path = "docs/views.rs"]
mod views;

use std::path::Path;

const COMPILED: [&str; 4] = [
    include_str!("docs/cookbook.rs"),
    include_str!("docs/places.rs"),
    include_str!("docs/readme.rs"),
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
    let compiled: Vec<Vec<&str>> = COMPILED.iter().map(|own| plain(own)).collect();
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
