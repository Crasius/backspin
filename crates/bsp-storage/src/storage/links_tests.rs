//! What the files of links come to, and which of them have to go.

use bsp_cloud::target::TargetError;
use bsp_cloud::target::fake::{Call, FakeTarget};
use bsp_model::clip::Sidecar;
use bsp_model::units::ByteSize;
use bsp_store::library::ClipFiles;

use super::quality::comes_to;
use super::*;

/// The menu beside "Share link" names what each quality makes of this clip: 9 s at 1440p120.
#[test]
fn each_quality_says_the_picture_and_the_size_of_its_file() {
    let sidecar: Sidecar = serde_json::from_str(
        r#"{"version":7,"id":"7","game":"test","game_name":"Test Game","kind":"auto",
        "created":1,"duration":90000000,"video":{"codec":"av1","width":2560,"height":1440,
        "frame_rate":{"num":120,"den":1},"bitrate":60000000}}"#,
    )
    .unwrap();
    let entry = ClipEntry {
        id: sidecar.id,
        video_path: "C:/Clips/Test Game/a secret name.mp4".into(),
        sidecar_path: "C:/Clips/Test Game/a secret name.json".into(),
        size: ByteSize::from_bytes(9),
        modified: sidecar.created,
        sidecar,
        files: ClipFiles::default(),
    };
    let all = [Quality::Original, Quality::High, Quality::Balanced, Quality::Small];
    let said = all.map(|quality| comes_to(quality, &entry).replace('\u{a0}', " "));
    assert_eq!(said, ["1440p120 · 9 B", "1440p120 · 45 MB", "1080p60 · 18 MB", "1080p60 · 9 MB"]);
}

/// The files of a job that runs are nobody's to delete until the job gave them up.
#[test]
fn a_running_jobs_files_are_left_alone_and_known_after_a_crash() {
    let dir = std::env::temp_dir().join(format!("bsp-links-crash-{}", std::process::id()));
    let _absent = fs::remove_dir_all(&dir);
    let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
    let (addon, account) = (AddonId::cloud_s3(), TargetId::new("account-1").unwrap());
    let place = FakeTarget::new();
    place.go_by_id();
    for object in ["a", "b", "clip"] {
        place.put_object(object, b"bytes");
    }
    let start = |keeps: &[&str]| {
        let keeps: Vec<String> = keeps.iter().map(ToString::to_string).collect();
        LinkFiles::load(&paths, &addon, &keeps)
    };
    let files = start(&[]);
    files.made(&account, "a");
    files.made(&account, "b");
    assert!(!files.has_due(&account));
    assert!(start(&[]).has_due(&account), "a crash leaves none behind");
    // One became a link's, the other was given up.
    files.give_up(&["b".to_owned(), "clip".to_owned()]);
    files.clear(&TargetId::new("account-2").unwrap(), &place);
    assert_eq!(place.objects().len(), 3, "another account's are its own");
    files.clear(&account, &place);
    assert_eq!(place.objects(), ["a", "clip"], "what exists for no link alone stays");
    assert!(!files.has_due(&account));
    // The link of the first one ended.
    assert!(!start(&["a"]).has_due(&account), "its link still plays it");
    let files = start(&[]);
    files.clear(&account, &place);
    assert_eq!(place.objects(), ["clip"]);
    let _removed = fs::remove_dir_all(&dir);
}

/// Regression (one failure left every file of ended links in the user's space): what the place did
/// not confirm stays due. One it refuses holds up none of the others; one that is late ends the round.
#[test]
fn a_file_is_due_until_the_place_confirms_that_it_went() {
    let dir = std::env::temp_dir().join(format!("bsp-links-due-{}", std::process::id()));
    let _absent = fs::remove_dir_all(&dir);
    let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
    let account = TargetId::new("account-1").unwrap();
    let place = FakeTarget::new();
    place.go_by_id();
    let files = LinkFiles::load(&paths, &AddonId::cloud_s3(), &[]);
    let all = ["a", "b", "c"].map(str::to_owned);
    for object in &all {
        place.put_object(object, b"bytes");
        files.made(&account, object);
    }
    files.give_up(&all);
    let fails = |problem| {
        place.fail_next(Call::Delete, 1, &TargetError::new(problem, "it does not work"));
        files.clear(&account, &place);
        (place.objects(), files.has_due(&account))
    };
    assert_eq!(fails(Problem::Busy), (all.to_vec(), true));
    assert_eq!(fails(Problem::Rejected), (vec!["a".to_owned()], true));
    files.clear(&account, &place);
    assert_eq!((place.objects(), files.has_due(&account)), (Vec::new(), false));
    let _removed = fs::remove_dir_all(&dir);
}
