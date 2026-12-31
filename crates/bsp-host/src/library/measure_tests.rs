//! What a large library takes in the host while its list is held and once it rests, and how long a
//! question and the word of a change take (a tool, not a test). Run it in the release profile:
//!
//! ```text
//! cargo test --release -p bsp-host --lib library::measure_tests -- --ignored --nocapture
//! ```

#![expect(clippy::disallowed_methods, reason = "a measurement is about real time and asks once")]

use std::process::Command;
use std::time::Instant;

use super::tests::{all_is_done, desk, librarian};
use super::*;
use crate::scratch::Scratch;

const CLIPS: u128 = 5_000;

fn memory() -> String {
    let pid = std::process::id();
    let ask =
        format!("'{{0:n1}} MB private' -f ((Get-Process -Id {pid}).PrivateMemorySize64 / 1MB)");
    let said = Command::new("powershell").args(["-NoProfile", "-Command", &ask]).output();
    String::from_utf8(said.unwrap().stdout).unwrap().trim().to_owned()
}

#[test]
#[ignore = "measure: 5,000 clips in the host; a quiet PC"]
fn a_large_library() {
    let scratch = Scratch::new("measure");
    drop(desk(&scratch, &(1..=CLIPS).collect::<Vec<_>>()));
    let (librarian, library, said) = librarian(&scratch);
    println!("nobody asked yet: {}", memory());
    for turn in ["first", "second"] {
        let began = Instant::now();
        let count = library.clips().list.len();
        println!("the {turn} list of {count} clips after {:.1?}: {}", began.elapsed(), memory());
        let entry = library::read_entry(&library.get(ClipId(7)).unwrap().video).unwrap();
        let began = Instant::now();
        library::update_sidecar(&Catalogue::of(&scratch.paths), &entry, |own| {
            own.favourite = !own.favourite;
        })
        .unwrap();
        assert_eq!(said.recv().unwrap().clips, [ClipId(7)]);
        println!("  a clip that changed is told after {:.1?}, its write included", began.elapsed());
        librarian.rest();
        all_is_done(&librarian);
        println!("  at rest: {}", memory());
        let began = Instant::now();
        assert!(library.get(ClipId(9)).is_some());
        println!("  one clip after {:.1?}: {}", began.elapsed(), memory());
    }
}
