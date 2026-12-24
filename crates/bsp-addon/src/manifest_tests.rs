use super::*;
use crate::CONTRACT;

const CLOUD_S3: &str = r#"{
    "id": "cloud-s3",
    "name": "Cloud storage (S3)",
    "version": "0.1.0",
    "author": "Backspin",
    "contract": 2,
    "exe": "Backspin S3 Storage.exe",
    "background": true,
    "hosts": { "kind": "configured" },
    "views": [
        { "id": "settings", "kind": "page", "title": "Cloud storage", "icon": "cloud" },
        { "id": "add-target", "kind": "sheet" },
        { "id": "cards", "kind": "card_overlay" },
        { "id": "storage-rows", "kind": "row_group", "page": "storage" }
    ],
    "capabilities": [
        { "kind": "target", "targets": [
            { "id": "s3", "label": "S3-compatible bucket",
              "abilities": { "reads_ranges": true, "proves_copy": true, "keeps_bytes": true,
                             "resumes": true },
              "playback": "one_track" }
        ] }
    ]
}"#;

fn cloud_s3() -> Manifest {
    serde_json::from_str(CLOUD_S3).unwrap()
}

#[test]
fn a_manifest_reads_with_its_views_and_targets_and_round_trips() {
    let manifest = cloud_s3();
    assert_eq!((manifest.id.as_str(), manifest.contract), ("cloud-s3", CONTRACT));
    assert!(manifest.background && !manifest.own_window);
    assert!(manifest.hosts.leaves_this_pc());
    assert_eq!(manifest.problem("cloud-s3"), None);
    assert_eq!(manifest.standing(), Standing::Usable);
    let page = manifest.view("settings").unwrap();
    let ViewKind::Page { title, place, .. } = &page.kind else { panic!("a page") };
    assert_eq!((title.as_str(), *place), ("Cloud storage", PagePlace::Settings));
    assert_eq!(
        manifest.view("storage-rows").unwrap().kind,
        ViewKind::RowGroup { page: "storage".to_owned() }
    );
    let target = manifest.targets().next().unwrap();
    assert!(target.abilities.reads_ranges && !target.abilities.needs_sign_in);
    assert_eq!(target.playback, Playback::OneTrack);
    let again = serde_json::to_string(&manifest).unwrap();
    assert_eq!(serde_json::from_str::<Manifest>(&again).unwrap(), manifest);
}

#[test]
fn a_manifest_of_data_only_needs_four_fields() {
    let minimal = r#"{"id":"game-x","name":"X","version":"1","contract":2}"#;
    let manifest: Manifest = serde_json::from_str(minimal).unwrap();
    assert_eq!((manifest.exe.as_deref(), &manifest.hosts), (None, &Hosts::Nowhere));
    assert!(!manifest.hosts.leaves_this_pc() && !Hosts::Loopback.leaves_this_pc());
    assert_eq!(manifest.problem("game-x"), None);
    assert_eq!(manifest.targets().count(), 0);
    let listed = r#"{"kind":"list","hosts":["example.com"]}"#;
    assert!(serde_json::from_str::<Hosts>(listed).unwrap().leaves_this_pc());
}

/// Every reason the base refuses a manifest, each reached.
#[test]
fn a_manifest_is_held_to_its_folder_and_its_program_to_the_prefix() {
    let with = |change: fn(&mut Manifest)| {
        let mut manifest = cloud_s3();
        change(&mut manifest);
        manifest.problem("cloud-s3")
    };
    assert_eq!(with(|m| m.id = "Cloud S3".to_owned()), Some(ManifestProblem::BadId));
    assert_eq!(
        cloud_s3().problem("other"),
        Some(ManifestProblem::IdIsNotFolder { folder: "other".to_owned() })
    );
    assert_eq!(with(|m| m.name = "  ".to_owned()), Some(ManifestProblem::NoName));
    for exe in [
        "uploader.exe",
        r"..\Backspin X.exe",
        "sub/Backspin X.exe",
        r"C:\Backspin X.exe",
        "Backspin .exe",
        "Backspin X.dll",
        "Backspin X",
    ] {
        let mut manifest = cloud_s3();
        manifest.exe = Some(exe.to_owned());
        assert_eq!(manifest.problem("cloud-s3"), Some(ManifestProblem::BadExe), "{exe}");
    }
    assert!(is_addon_exe("backspin s3 storage.EXE"), "the file system ignores case");
    assert_eq!(with(|m| m.exe = None), Some(ManifestProblem::NeedsExe));
    assert_eq!(
        with(|m| m.views[1].id = "settings".to_owned()),
        Some(ManifestProblem::BadViewId("settings".to_owned()))
    );
    assert_eq!(
        with(|m| m.views[0].id = "Settings Page".to_owned()),
        Some(ManifestProblem::BadViewId("Settings Page".to_owned()))
    );
    for problem in [ManifestProblem::BadExe, ManifestProblem::NeedsExe, ManifestProblem::BadId] {
        assert_ne!(problem.to_string(), "");
    }
}

/// One number, and kinds a newer contract added: listed, never started.
#[test]
fn another_contract_or_an_unknown_kind_leaves_the_add_on_unusable() {
    let mut newer = cloud_s3();
    newer.contract = CONTRACT + 1;
    assert_eq!(newer.standing(), Standing::NeedsUpdate);
    assert_eq!(newer.standing().sentence(), Some("Needs an update for this version of Backspin"));
    let game =
        CLOUD_S3.replace(r#""capabilities": ["#, r#""capabilities": [{"kind":"game","id":"x"},"#);
    let game: Manifest = serde_json::from_str(&game).unwrap();
    assert_eq!(game.capabilities[0], Capability::Unknown);
    assert_eq!(game.standing(), Standing::NeedsNewerBase);
    assert_eq!(game.standing().sentence(), Some("Needs a newer Backspin"));
    assert_eq!(game.targets().count(), 1, "the kinds it knows still read");
    let view = CLOUD_S3.replace(r#""kind": "sheet""#, r#""kind": "hologram", "depth": 3"#);
    let view: Manifest = serde_json::from_str(&view).unwrap();
    assert_eq!(view.standing(), Standing::NeedsNewerBase);
    assert_eq!(Standing::Usable.sentence(), None);
}
