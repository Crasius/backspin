//! The tail on files of the test's own in a scratch folder (rule `testing`, must-tests of the log
//! source): appends while the writer holds the file open, a line written in two parts, a
//! rotation to a backup name and a new file, and the bounds.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use super::*;

/// A scratch folder of the test's own, removed at the end.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("bsp-events-tail-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn log(&self) -> PathBuf {
        self.0.join("Game.log")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _gone = fs::remove_dir_all(&self.0);
    }
}

/// One look's lines, with `NEW` for a new file's start.
fn look(tail: &mut Tail) -> (Vec<String>, Look) {
    let mut lines = Vec::new();
    let look = tail
        .look(|seen| match seen {
            Seen::NewFile => lines.push("NEW".to_owned()),
            Seen::Line(line) => lines.push(line.to_owned()),
        })
        .unwrap();
    (lines, look)
}

/// The writer as the game holds it: open for appending, shared, written without a close.
fn writer(path: &PathBuf) -> File {
    OpenOptions::new().create(true).append(true).open(path).unwrap()
}

#[test]
fn appends_while_the_writer_holds_the_file_are_read_line_by_line() {
    let scratch = Scratch::new("append");
    let mut tail = Tail::new(scratch.log());
    assert_eq!(look(&mut tail), (vec![], Look { missing: true, ..Look::default() }));
    let mut game = writer(&scratch.log());
    game.write_all("\u{feff}Log file open, 11/16/26 10:00:00\r\n[a] first\r\n[b] sec".as_bytes())
        .unwrap();
    let (lines, first) = look(&mut tail);
    assert_eq!(lines, ["Log file open, 11/16/26 10:00:00", "[a] first"], "the BOM and CR go");
    assert!(!first.missing && !first.more);
    assert_eq!(look(&mut tail).0, Vec::<String>::new(), "the half line waits");
    game.write_all(b"ond\n[c] third\n").unwrap();
    assert_eq!(look(&mut tail).0, ["[b] second", "[c] third"], "the line written in two parts");
    game.write_all(&[b'[', b'd', b']', b' ', 0xFF, b'\n']).unwrap();
    assert_eq!(look(&mut tail).0, ["[d] \u{fffd}"], "a byte that is no UTF-8 is replaced");
}

#[test]
fn a_rotation_to_a_backup_name_and_a_new_file_starts_over_at_the_new_files_start() {
    let scratch = Scratch::new("rotate");
    let mut tail = Tail::new(scratch.log());
    let mut game = writer(&scratch.log());
    game.write_all(b"Log file open, 11/16/26 10:00:00\n[a] old match\n[b] more\n").unwrap();
    drop(game);
    assert_eq!(look(&mut tail).0.len(), 3);
    // The game starts again: it renames its log and begins a new one at once, longer than the
    // old one by the time of the next look.
    fs::rename(scratch.log(), scratch.0.join("Game-backup-2026.11.16-10.05.00.log")).unwrap();
    let mut game = writer(&scratch.log());
    let fresh = "Log file open, 11/16/26 10:05:01\n[c] new match\n[d] a line long enough to pass \
                 the old file's length\n";
    game.write_all(fresh.as_bytes()).unwrap();
    let (lines, _) = look(&mut tail);
    assert_eq!(lines.first().map(String::as_str), Some("NEW"));
    assert_eq!(lines.get(2).map(String::as_str), Some("[c] new match"), "{lines:?}");
    // A new file shorter than what was read, with the same first line.
    drop(game);
    fs::write(scratch.log(), b"Log file open, 11/16/26 10:05:01\n").unwrap();
    assert_eq!(look(&mut tail).0, ["NEW", "Log file open, 11/16/26 10:05:01"]);
}

#[test]
fn an_overlong_line_is_dropped_and_a_long_append_is_read_over_several_looks() {
    let scratch = Scratch::new("bounds");
    let mut tail = Tail::new(scratch.log());
    let mut game = writer(&scratch.log());
    let long = "x".repeat(MAX_LINE + 10);
    game.write_all(format!("[a] before\n{long}").as_bytes()).unwrap();
    assert_eq!(look(&mut tail).0, ["[a] before"]);
    game.write_all(b"still the long line\n[b] after\n").unwrap();
    assert_eq!(look(&mut tail).0, ["[b] after"], "the long line is dropped whole");

    let line = format!("[c] {}\n", "y".repeat(1000));
    let count = usize::try_from(MAX_READ).unwrap() / line.len() + 10;
    game.write_all(line.repeat(count).as_bytes()).unwrap();
    let (first, look_one) = look(&mut tail);
    assert!(look_one.more, "more than one look reads");
    let (second, look_two) = look(&mut tail);
    assert!(!look_two.more);
    assert_eq!(first.len() + second.len(), count, "every line once");
}
