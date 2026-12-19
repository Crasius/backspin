use std::path::PathBuf;

use bsp_model::units::ByteSize;

use super::*;
use crate::verify::Md5;

const STARTED: i64 = 1_794_500_000_000;
const NAME: &str = "cs2/clip.mp4";

fn folder(name: &str) -> PathBuf {
    let unique = format!("journal-{name}-{}", std::process::id());
    let dir = std::env::temp_dir().join("bsp-cloud-tests").join(unique);
    // A run before may have left it.
    let _absent = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn stamp() -> FileStamp {
    FileStamp {
        size: ByteSize::from_bytes(3500),
        modified: WallTime::from_unix_millis(STARTED - 9000),
    }
}

fn target() -> TargetId {
    TargetId::new("b2").unwrap()
}

fn journal() -> Journal {
    Journal::open(Opening {
        clip: ClipId::from_u128(7),
        target: target(),
        name: NAME.to_owned(),
        object: "clips/cs2/clip.mp4".to_owned(),
        upload_id: Some("upload-1".to_owned()),
        part_size: 1000,
        file: stamp(),
        started: WallTime::from_unix_millis(STARTED),
        checksum: true,
    })
}

fn part(number: u32) -> PieceDone {
    let md5 = Md5::of(&number.to_le_bytes());
    PieceDone { number, len: 1000, md5, etag: format!("\"{md5}\""), crc64nvme: None }
}

fn held(number: u32) -> HeldPiece {
    let part = part(number);
    HeldPiece { number, len: part.len, etag: part.etag }
}

#[test]
fn a_journal_is_on_disk_when_the_upload_begins_and_after_every_part() {
    let dir = folder("roundtrip");
    let path = dir.join("uploads").join("7.json");
    assert_eq!(Journal::load(&path), None, "none yet");
    let mut journal = journal();
    journal.save(&path).unwrap();
    assert_eq!(Journal::load(&path), Some(journal.clone()), "named before the first part");
    for number in 1..=3_u32 {
        journal.record(part(number));
        journal.save(&path).unwrap();
        let loaded = Journal::load(&path).unwrap();
        assert_eq!(loaded.parts.last(), Some(&part(number)));
        assert_eq!(loaded.bytes_done(), u64::from(number) * 1000);
    }
    assert_eq!(upload_ids(&dir.join("uploads")), BTreeSet::from(["upload-1".to_owned()]));
    assert!(upload_ids(&dir.join("nowhere")).is_empty());
    remove(&path).unwrap();
    remove(&path).unwrap();
    assert_eq!(Journal::load(&path), None);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_damaged_journal_and_one_of_another_version_are_no_journal() {
    let dir = folder("damaged");
    let path = dir.join("7.json");
    let mut whole = journal();
    whole.record(part(1));
    whole.record(part(2));
    let json = serde_json::to_string(&whole).unwrap();
    for (name, text) in [
        ("cut off", json.get(..json.len() / 2).unwrap().to_owned()),
        ("a newer version", json.replacen("\"version\":2", "\"version\":3", 1)),
        ("the version before", json.replacen("\"version\":2", "\"version\":1", 1)),
        ("a part twice", json.replacen("\"number\":1", "\"number\":2", 1)),
        ("a part 0", json.replacen("\"number\":1", "\"number\":0", 1)),
        ("no part size", json.replacen("\"part_size\":1000", "\"part_size\":0", 1)),
        ("empty", String::new()),
    ] {
        assert_ne!(text, json, "{name}: the case changes the file");
        fs::write(&path, text).unwrap();
        assert_eq!(Journal::load(&path), None, "{name}");
    }
    fs::write(&path, &json).unwrap();
    assert_eq!(Journal::load(&path), Some(whole));
    assert!(upload_ids(&dir).contains("upload-1"));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_journal_describes_its_upload_only_for_the_same_target_name_and_file_within_six_days() {
    let journal = journal();
    let now = WallTime::from_unix_millis(STARTED + 60_000);
    assert!(journal.describes(&target(), NAME, stamp(), now));
    assert!(!journal.describes(&TargetId::new("r2").unwrap(), NAME, stamp(), now));
    assert!(!journal.describes(&target(), "cs2/other.mp4", stamp(), now));
    let grown = FileStamp { size: ByteSize::from_bytes(3501), ..stamp() };
    assert!(!journal.describes(&target(), NAME, grown, now), "the file's length changed");
    let touched = FileStamp { modified: WallTime::from_unix_millis(STARTED), ..stamp() };
    assert!(!journal.describes(&target(), NAME, touched, now), "the file's time changed");
    let at = |ms: i64| WallTime::from_unix_millis(STARTED + ms);
    let six_days = MAX_AGE.as_millis();
    assert!(journal.describes(&target(), NAME, stamp(), at(six_days)));
    assert!(!journal.describes(&target(), NAME, stamp(), at(six_days + 1)), "expired");
    assert!(!journal.describes(&target(), NAME, stamp(), at(-1)), "from the future");
}

#[test]
fn a_journal_agrees_with_a_target_that_holds_its_parts_as_recorded() {
    let mut journal = journal();
    assert!(journal.agrees_with(&[]), "no part recorded, nothing to hold");
    journal.record(part(1));
    journal.record(part(2));
    assert!(journal.agrees_with(&[held(1), held(2)]));
    assert!(journal.agrees_with(&[held(2), held(3), held(1)]), "a part beyond is sent again");
    let unquoted = HeldPiece { etag: held(2).etag.trim_matches('"').to_uppercase(), ..held(2) };
    assert!(journal.agrees_with(&[held(1), unquoted]), "ETags compare bare");
    assert!(!journal.agrees_with(&[held(1)]), "a part is missing");
    let shorter = HeldPiece { len: 999, ..held(2) };
    assert!(!journal.agrees_with(&[held(1), shorter]), "another length");
    let other = HeldPiece { etag: held(3).etag, ..held(2) };
    assert!(!journal.agrees_with(&[held(1), other]), "other bytes");
}

#[test]
fn a_journal_holds_no_field_a_secret_could_sit_in() {
    let mut journal = journal();
    journal.record(part(1));
    let json = serde_json::to_value(&journal).unwrap();
    let mut fields: Vec<&str> = json.as_object().unwrap().keys().map(String::as_str).collect();
    fields.sort_unstable();
    let expected = [
        "checksum",
        "clip",
        "file_modified",
        "file_size",
        "name",
        "object",
        "part_size",
        "parts",
        "stalled",
        "started",
        "target",
        "upload_id",
        "version",
    ];
    assert_eq!(fields, expected);
}

/// Parts finish in any order (module doc, A set of parts): the journal keeps them by number,
/// with the gaps there are, reads back as written and says which ones it holds.
#[test]
fn parts_recorded_in_any_order_are_kept_by_number_with_their_gaps() {
    let dir = folder("set");
    let path = dir.join("7.json");
    let mut journal = journal();
    for number in [5, 2, 9, 3] {
        journal.record(part(number));
    }
    let again = PieceDone { etag: "\"sent again\"".to_owned(), ..part(2) };
    journal.record(again.clone());
    let numbers: Vec<u32> = journal.parts.iter().map(|part| part.number).collect();
    assert_eq!(numbers, [2, 3, 5, 9]);
    assert_eq!(journal.parts.first(), Some(&again), "a part sent again replaces the one before");
    assert!((1..=9).all(|number| journal.has(number) == [2, 3, 5, 9].contains(&number)));
    assert_eq!(journal.bytes_done(), 4000);
    journal.save(&path).unwrap();
    assert_eq!(Journal::load(&path), Some(journal.clone()), "a journal with gaps is a journal");
    let again_held = HeldPiece { number: 2, len: again.len, etag: again.etag };
    assert!(journal.agrees_with(&[held(9), held(5), held(3), again_held]));
    assert!(!journal.agrees_with(&[held(2), held(3), held(5)]), "part 9 is missing there");
    fs::remove_dir_all(&dir).unwrap();
}
