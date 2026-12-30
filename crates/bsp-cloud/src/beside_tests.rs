use std::collections::BTreeMap;
use std::fs;

use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::ByteSize;
use bsp_store::library::ClipFiles;

use super::*;
use crate::Objects;
use crate::TargetId;
use crate::transfer::test_support::Bench;

fn sidecar() -> Sidecar {
    serde_json::from_str(&Bench::sidecar()).unwrap()
}

/// What the keeping of copies writes into a sidecar asks for no upload, what the user changes does,
/// and the file and the library's index of it read to the same.
#[test]
fn a_digest_follows_the_clip_and_not_its_copies() {
    let own = sidecar();
    let mut kept = own.clone();
    kept.version += 1;
    kept.brought_back = true;
    kept.moved_from = vec![bsp_model::addon::AddonId::cloud_s3()];
    assert_eq!(digest(&kept), digest(&own));
    let mut renamed = own.clone();
    renamed.title = Some("Ace".to_owned());
    let mut tagged = own.clone();
    tagged.tags = vec!["clutch".to_owned()];
    assert!(digest(&renamed) != digest(&own) && digest(&tagged) != digest(&own));
    let index = serde_json::to_vec(&renamed).unwrap();
    assert_eq!(digest_of(&index), Some(digest(&renamed)));
    assert_eq!(digest_of(b"{}"), None);
}

/// Of a clip beside its copy: every file that is here counts once for a copy that kept no record,
/// none while nothing changed, one that is gone here never, and nothing for another video.
#[test]
fn only_what_is_here_and_changed_is_behind() {
    let bench = Bench::new("beside-behind");
    let video_path = bench.file("cs2/clip.mp4", 100);
    let sidecar_path = bench.file("cs2/clip.json", 10);
    let (picture, input) = (bench.file("cs2/clip.jpg", 20), bench.file("cs2/clip.bspinput", 30));
    let modified = WallTime::from_unix_millis(5);
    let size = ByteSize::from_bytes(100);
    let own = sidecar();
    let mark = digest(&own);
    let files = ClipFiles::default();
    let mut entry =
        ClipEntry { id: own.id, sidecar: own, video_path, sidecar_path, size, modified, files };
    let mut copy = CloudCopy {
        target: TargetId::new("r2").unwrap(),
        object: "cs2/clip.mp4".to_owned(),
        beside: BTreeMap::new(),
        sent: BTreeMap::new(),
        objects: Objects::default(),
        size,
        file_modified: modified,
        etag: String::new(),
        crc64nvme: None,
        uploaded: modified,
        verified: true,
        left: Vec::new(),
    };
    let names = |entry: &ClipEntry, copy: &CloudCopy, is_here| -> Vec<&str> {
        behind(entry, copy, is_here).into_iter().map(|(extension, _)| extension).collect()
    };
    assert_eq!(names(&entry, &copy, true), [PICTURE, INPUT, SIDECAR], "an older copy");
    let sent = [(PICTURE, 20), (INPUT, 30), (SIDECAR, mark)];
    copy.sent = sent.map(|(extension, mark)| (extension.to_owned(), mark)).into();
    assert!(names(&entry, &copy, true).is_empty() && names(&entry, &copy, false).is_empty());

    let mut removed = entry.clone();
    removed.sidecar.input_removed = true;
    assert_eq!(names(&removed, &copy, true), [SIDECAR], "never the file, if it is still here");
    assert!(holds_removed_input(&removed, &copy) && !holds_removed_input(&entry, &copy));

    fs::write(&picture, b"another").unwrap();
    entry.sidecar.favourite = true;
    assert_eq!(names(&entry, &copy, false), [PICTURE, SIDECAR]);
    fs::remove_file(&input).unwrap();
    fs::remove_file(&picture).unwrap();
    assert_eq!(names(&entry, &copy, false), [SIDECAR], "what was lost here stays there");
    let unproven = CloudCopy { verified: false, ..copy.clone() };
    assert!(names(&entry, &unproven, false).is_empty(), "no word of a copy without a proof");
    entry.modified = WallTime::from_unix_millis(TimeSpan::from_secs(1).as_millis());
    assert!(names(&entry, &copy, true).is_empty(), "it goes with its new video");
}

#[test]
fn a_label_names_the_video_it_belongs_to() {
    let label = label("cs2/a.v2", "0190-ab", INPUT);
    assert_eq!(label, "cs2/a.v2.0190-ab.bspinput");
    assert_eq!(video_of(label.strip_suffix(".bspinput").unwrap()), Some("0190-ab"));
    assert_eq!(video_of("cs2/a"), None);
}
