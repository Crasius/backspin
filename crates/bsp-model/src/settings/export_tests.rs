use super::*;
use crate::settings::Settings;
use crate::time::TimeSpan;
use crate::units::{FrameRate, FrameSize};

const MBPS: u32 = 1_000_000;

/// A clip as the user records it: 1440p at 144 fps and 100 Mbit/s, two sound tracks at 192
/// kbit/s.
fn clip(secs: i64) -> ClipFacts {
    ClipFacts {
        size: FrameSize::new(2560, 1440),
        frame_rate: FrameRate::fps(144),
        bitrate: Bitrate::from_mbps(100),
        length: TimeSpan::from_secs(secs),
        tracks: 2,
        track_bitrate: Bitrate::from_kbps(192),
    }
}

fn shipped(id: &str) -> ExportPreset {
    ExportPreset::shipped_by_id(&PresetId::new(id)).expect("a shipped id")
}

/// (width, height, fps, video bit/s) of a plan.
fn shape(plan: &Plan) -> (u32, u32, u32, u32) {
    (plan.size.width, plan.size.height, plan.frame_rate.rounded(), plan.video_bitrate.as_bps())
}

/// A settings file as today's build writes it (version 3), from before the export section.
const VERSION_3_FILE: &str = r#"{
  "version": 3,
  "recording": {"codec": "av1", "frame_rate": 144, "rate_control": {"bitrate": 100000000}},
  "audio": {"system": true, "microphone": false, "bitrate": 192000},
  "per_game": {},
  "storage": {"clips_folder": "D:\\Clips", "max_age_days": null},
  "auto_clips": {"games": {}},
  "integrations": {"installed": ["cs2"], "gsi_port": 52317, "games": {}},
  "general": {"start_with_windows": true, "clip_sound": true, "gpu_luid": null, "theme": "dark"},
  "library": {"best_clip_big": true, "hover_preview": "moments", "sort": "newest_first"},
  "addons": {}
}"#;

#[test]
fn a_settings_file_from_before_the_export_section_loads_the_shipped_three() {
    let s: Settings = serde_json::from_str(VERSION_3_FILE).unwrap();
    assert!(s.audio.system && s.general.start_with_windows, "the rest as stored");
    let names: Vec<_> = s.export.presets.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Discord", "YouTube", "Compact"]);
    assert_eq!((s.export.folder.as_deref(), s.export.reveal), (None, true));
    assert_eq!(s.export, ExportSettings::default());
    let clips = s.storage.clips_folder.as_deref().unwrap();
    assert_eq!(s.export.exports_folder(clips), clips.join("Exports"));
    assert_eq!(s.clone().normalized().export, s.export, "the shipped three are in range");
}

#[test]
fn the_export_section_round_trips() {
    let mut s = Settings::default();
    let own = s.export.add_new().unwrap();
    s.export.presets[own].limit = Limit::megabytes(50);
    s.export.presets[own].sound = Sound::Separate;
    s.export.move_preset(own, 0);
    s.export.folder = Some(PathBuf::from(r"E:\Share"));
    s.export.reveal = false;
    let json = serde_json::to_string_pretty(&s).unwrap();
    assert!(
        json.contains(r#""picture": "1080p""#) && json.contains(r#""size": 50000000"#),
        "{json}"
    );
    assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
}

/// Rule `desktop`: a corrupt file must not stop the app. A preset of a newer build is left out
/// and the rest load; a section of another shape is the shipped one.
#[test]
fn an_unreadable_preset_is_left_out_and_an_unreadable_section_is_the_shipped_one() {
    let mut presets = serde_json::to_value(ExportPreset::shipped()).unwrap();
    presets[1]["codec"] = "vvc".into();
    let file = serde_json::json!({"export": {"presets": presets, "reveal": false}});
    let s: Settings = serde_json::from_value(file).unwrap();
    let ids: Vec<_> = s.export.presets.iter().map(|p| p.id.as_str()).collect();
    assert_eq!((ids, s.export.reveal), (vec!["discord", "compact"], false));
    let s: Settings = serde_json::from_str(r#"{"export": {"folder": 5}}"#).unwrap();
    assert_eq!(s.export, ExportSettings::default());
}

/// The Discord preset: 20 MB on a 1440p144 clip by length; from about four minutes on it is
/// refused, naming the longest part that fits.
#[test]
fn a_size_preset_climbs_down_the_ladder_as_the_clip_grows() {
    let discord = shipped("discord");
    let cases: [(i64, (u32, u32, u32, u32)); 4] = [
        (15, (1920, 1080, 60, 10_096_000)),
        (30, (1920, 1080, 60, 4_976_000)),
        (60, (1280, 720, 60, 2_416_000)),
        (120, (854, 480, 30, 1_136_000)),
    ];
    for (secs, want) in cases {
        let plan = plan(&discord, &clip(secs)).unwrap();
        assert_eq!(shape(&plan), want, "{secs} s");
        assert!(plan.bytes <= ByteSize::from_bytes(20_000_000), "{secs} s: {:?}", plan.bytes);
    }
    let refused = plan(&discord, &clip(300)).unwrap_err();
    assert_eq!(
        (refused.length, refused.limit),
        (TimeSpan::from_secs(300), ByteSize::from_bytes(20_000_000))
    );
    // 153.6 Mbit over 0.5 + 0.128 + 0.016 Mbit/s.
    assert_eq!(refused.longest.as_millis(), 238_509);
    assert_eq!(plan(&discord, &clip(238)).unwrap().size.height, 480, "just inside");
}

/// Each step's border, as the video's exact bit rate: a 12 s clip without sound, sizes whose
/// 96 % leave the step's least bitrate after the container, and one byte less.
#[test]
fn each_ladder_step_starts_at_its_least_bitrate() {
    let facts = ClipFacts { tracks: 0, ..clip(12) };
    let cases: [(u64, Option<(u32, u32)>); 8] = [
        (7_056_250, Some((1080, 60))),
        (7_056_249, Some((720, 60))),
        (3_462_500, Some((720, 60))),
        (3_462_499, Some((720, 30))),
        (1_900_000, Some((720, 30))),
        (1_899_999, Some((480, 30))),
        (806_250, Some((480, 30))),
        (806_249, None),
    ];
    for (bytes, want) in cases {
        let preset =
            ExportPreset { limit: Limit::Size(ByteSize::from_bytes(bytes)), ..shipped("discord") };
        let got = plan(&preset, &facts).ok().map(|p| (p.size.height, p.frame_rate.rounded()));
        assert_eq!(got, want, "{bytes} bytes");
    }
}

/// Never above the clip's own picture, frame rate or bitrate; a fixed picture or frame rate of a
/// size preset stands in for the step's.
#[test]
fn a_plan_never_goes_above_the_clip() {
    let small = ClipFacts {
        size: FrameSize::new(1280, 720),
        frame_rate: FrameRate::fps(30),
        bitrate: Bitrate::from_mbps(3),
        ..clip(15)
    };
    assert_eq!(shape(&plan(&shipped("discord"), &small).unwrap()), (1280, 720, 30, 3 * MBPS));
    let source =
        ExportPreset { picture: Picture::Source, frame_rate: RateCap::Fps30, ..shipped("discord") };
    assert_eq!(shape(&plan(&source, &clip(60)).unwrap()), (2560, 1440, 30, 2_416_000));
    let ntsc = ClipFacts { frame_rate: FrameRate::new(60_000, 1001), ..clip(15) };
    let kept = plan(&shipped("compact"), &ntsc).unwrap().frame_rate;
    assert_eq!(kept, FrameRate::new(60_000, 1001), "59.94 stays under a cap of 60");
}

/// The size math: video, sound and container over the length land on 96 % of the limit.
#[test]
fn a_size_plan_fills_96_percent_of_the_limit() {
    let plan = plan(&shipped("discord"), &clip(30)).unwrap();
    assert_eq!(plan.sound_bitrate, Bitrate::from_kbps(128), "one mixed track");
    assert_eq!(plan.bytes, ByteSize::from_bytes(19_200_000));
    let silent = ClipFacts { tracks: 0, ..clip(30) };
    let plan = super::plan(&shipped("discord"), &silent).unwrap();
    assert_eq!((plan.sound_bitrate.as_bps(), plan.video_bitrate.as_bps()), (0, 5_104_000));
}

/// A bitrate preset names the rate of its largest picture; a smaller result gets its share, and
/// never more than the clip's own.
#[test]
fn a_bitrate_preset_shares_its_rate_by_pixels_a_second() {
    let youtube = shipped("youtube");
    let full_hd = |fps, mbps| ClipFacts {
        size: FrameSize::new(1920, 1080),
        frame_rate: FrameRate::fps(fps),
        bitrate: Bitrate::from_mbps(mbps),
        ..clip(60)
    };
    let cases = [
        ("1440p144", clip(60), (2560, 1440, 60, 24 * MBPS)),
        ("1080p60", full_hd(60, 50), (1920, 1080, 60, 13_500_000)),
        ("1080p30", full_hd(30, 50), (1920, 1080, 30, 6_750_000)),
        ("1080p60 at 10", full_hd(60, 10), (1920, 1080, 60, 10 * MBPS)),
    ];
    for (name, facts, want) in cases {
        assert_eq!(shape(&plan(&youtube, &facts).unwrap()), want, "{name}");
    }
    let ultrawide = ClipFacts { size: FrameSize::new(3440, 1440), ..clip(60) };
    assert_eq!(shape(&plan(&shipped("compact"), &ultrawide).unwrap()), (2580, 1080, 60, 8 * MBPS));
    let plan = plan(&youtube, &clip(10)).unwrap();
    assert_eq!(plan.bytes, ByteSize::from_bytes((24_000_000 + 192_000 + 16_000) * 10 / 8));
    let separate = ExportPreset { sound: Sound::Separate, ..youtube };
    assert_eq!(super::plan(&separate, &clip(10)).unwrap().sound_bitrate, Bitrate::from_kbps(384));
}

#[test]
fn the_file_name_keeps_only_what_windows_holds_and_never_overwrites() {
    let cases = [
        ("Discord", "Discord"),
        (r"Nitro: 50/500 MB?", "Nitro 50500 MB"),
        ("  <Shorts> . ", "Shorts"),
        ("a\tb|c*", "abc"),
        ("...", "Export"),
        ("", "Export"),
    ];
    for (name, want) in cases {
        assert_eq!(file_safe(name), want, "{name:?}");
    }
    let stem = "THE FINALS 2026-11-15 21-30-15 Triple kill";
    let free = export_file_name(stem, "Discord", |_| false);
    assert_eq!(free.as_deref(), Some("THE FINALS 2026-11-15 21-30-15 Triple kill - Discord.mp4"));
    let taken = |name: &str| !name.ends_with(" (3).mp4");
    assert_eq!(export_file_name("a", "B", taken).as_deref(), Some("a - B (3).mp4"));
    assert_eq!(export_file_name("a", "B", |_| true), None, "after (99) nothing is free");
}

#[test]
fn the_list_holds_nine_presets_at_most() {
    let mut s = ExportSettings::default();
    let added: Vec<_> = std::iter::from_fn(|| s.add_new()).collect();
    assert_eq!(added, [3, 4, 5, 6, 7, 8]);
    assert_eq!(s.presets.len(), MAX_PRESETS);
    assert_eq!((s.duplicate(0), s.restore_shipped()), (None, 0));
    let ids: Vec<_> = s.presets[3..].iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["own-1", "own-2", "own-3", "own-4", "own-5", "own-6"]);
    let new = &s.presets[3];
    assert_eq!((new.name.as_str(), new.limit), ("New preset", shipped("compact").limit));
}

#[test]
fn list_edits_move_duplicate_reset_delete_and_restore() {
    let mut s = ExportSettings::default();
    assert_eq!(s.duplicate(0), Some(1));
    assert_eq!((s.presets[1].name.as_str(), s.presets[1].id.as_str()), ("Discord copy", "own-1"));
    assert!(!s.presets[1].resettable(), "only a shipped preset resets");
    s.move_preset(1, 9);
    let order =
        |s: &ExportSettings| s.presets.iter().map(|p| p.id.as_str().to_owned()).collect::<Vec<_>>();
    assert_eq!(order(&s), ["discord", "youtube", "compact", "own-1"]);
    s.presets[1].limit = Limit::Bitrate(Bitrate::from_mbps(12));
    assert!(s.presets[1].resettable() && !s.presets[0].resettable());
    assert!(s.reset(1) && !s.reset(3));
    assert_eq!(s.presets[1], shipped("youtube"));
    let (at, gone) = s.delete(0).unwrap();
    s.presets[1].name = "Small".to_owned();
    assert_eq!(s.undo_delete(at, gone.clone()), Some(0));
    assert_eq!(s.undo_delete(at, gone), None, "already back");
    let (_, renamed) = s.delete(2).unwrap();
    assert_eq!(renamed.name, "Small");
    s.delete(0).unwrap();
    assert_eq!(s.restore_shipped(), 2);
    assert_eq!(order(&s), ["youtube", "own-1", "discord", "compact"]);
    assert_eq!(s.presets[3], shipped("compact"), "back as shipped");
}

#[test]
fn normalized_holds_hand_edited_presets_in_their_ranges() {
    let wild = ExportPreset {
        limit: Limit::Bitrate(Bitrate::from_kbps(10)),
        picture: Picture::AsItFits,
        frame_rate: RateCap::AsItFits,
        sound_bitrate: Bitrate::from_kbps(150),
        name: "x".repeat(60),
        ..shipped("discord")
    };
    let n = wild.clone().normalized();
    assert_eq!(
        (n.limit, n.picture, n.frame_rate),
        (Limit::Bitrate(BITRATE_RANGE.0), Picture::Source, RateCap::Source)
    );
    assert_eq!(
        (n.sound_bitrate, n.name.chars().count()),
        (Bitrate::from_kbps(160), MAX_NAME_CHARS)
    );
    let huge =
        ExportPreset { limit: Limit::megabytes(1_000_000), ..shipped("discord") }.normalized();
    assert_eq!(huge.limit, Limit::Size(SIZE_RANGE.1));
    let s = ExportSettings { presets: vec![wild; 12], ..ExportSettings::default() }.normalized();
    let ids: Vec<_> = s.presets.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        ["discord", "own-1", "own-2", "own-3", "own-4", "own-5", "own-6", "own-7", "own-8"]
    );
}
