use bsp_model::clip::ClipKind;
use bsp_model::time::WallTime;
use bsp_model::units::{Bitrate, ByteSize};

use super::*;

fn s3_target(id: &str) -> CloudTarget {
    CloudTarget {
        id: TargetId::new(id).unwrap(),
        name: "Clips".to_owned(),
        kind: TargetKind::S3(S3Target {
            provider: S3Provider::CloudflareR2,
            endpoint: "https://acc.r2.cloudflarestorage.com".to_owned(),
            region: "auto".to_owned(),
            bucket: "clips".to_owned(),
            prefix: "backspin".to_owned(),
            addressing: Addressing::Path,
        }),
        after_upload: AfterUpload::Remove,
        last_check: Some(TargetCheck {
            at: WallTime::from_unix_millis(1_794_000_000_000),
            can_delete: false,
            stores_crc64nvme: true,
        }),
    }
}

/// An empty file, or one with a single field, reads with the defaults for the rest; the old
/// module's switch, which a file from before add-ons holds, is ignored here.
#[test]
fn a_file_without_a_field_reads_its_default() {
    let empty: CloudSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, CloudSettings::default());
    assert_eq!(empty.targets, []);
    assert_eq!(AfterUpload::default(), AfterUpload::Keep, "kept by default");
    let partial: CloudSettings = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
    assert_eq!(partial.upload_after, UploadAge::default(), "the rest at its defaults");
    assert_eq!(partial.playback.cache_budget, ByteSize::from_gib(4));
    assert_eq!(partial.network.quiet_line, Bitrate::from_mbps(20), "20 % of 100 Mbit/s");
}

/// A target's id holds only characters a credential's name takes.
#[test]
fn a_target_id_holds_only_characters_a_credential_name_takes() {
    assert_eq!(TargetId::new("b2-clips_1").map(|id| id.to_string()).as_deref(), Some("b2-clips_1"));
    for wrong in ["", "Upper", "a/b", "a b", "ü", &"x".repeat(MAX_TARGET_ID_CHARS + 1)] {
        assert_eq!(TargetId::new(wrong), None, "{wrong:?}");
    }
}

#[test]
fn a_file_this_build_writes_reads_back_the_same() {
    let network = NetworkLimits {
        rate_limit: Some(Bitrate::from_mbps(20)),
        quiet_line: Bitrate::from_mbps(100),
        line: Some(Bitrate::from_mbps(500)),
        metered: true,
        hours: vec![TimeWindow { days: Weekdays::WORKDAYS, start: 22 * 60, end: 6 * 60 }],
        measured: Some(LineMeasurement {
            at: WallTime::from_unix_millis(1_794_000_000_000),
            interface: u64::MAX,
            upload: Bitrate::from_mbps(25),
            download: Some(Bitrate::from_mbps(100)),
        }),
        by_hand: HandSet { rate_limit: true },
    };
    let mut s = CloudSettings {
        upload_after: UploadAge { count: 2, unit: AgeUnit::Weeks },
        targets: vec![s3_target("r2")],
        network,
        ..CloudSettings::default()
    };
    s.kinds.recordings = true;
    let json = serde_json::to_string_pretty(&s).unwrap();
    let back: CloudSettings = serde_json::from_str(&json).unwrap();
    assert_eq!(back, s);
    assert_eq!(back.clone().normalized(), back, "in range already");
    assert!(json.contains(r#""type": "s3""#), "{json}");
}

#[test]
fn values_outside_their_ranges_are_clamped() {
    let mut cloud = CloudSettings {
        upload_after: UploadAge { count: 0, unit: AgeUnit::Days },
        ..CloudSettings::default()
    };
    cloud.network.rate_limit = Some(Bitrate::from_kbps(10));
    cloud.network.by_hand.rate_limit = true;
    cloud.network.quiet_line = Bitrate::from_bps(1);
    cloud.network.line = Some(Bitrate::from_kbps(10));
    cloud.playback.cache_budget = ByteSize::from_bytes(1);
    let wide = TimeWindow { days: Weekdays(0xff), start: 5000, end: 9000 };
    let none = TimeWindow { days: Weekdays::NONE, start: 0, end: 60 };
    cloud.network.hours = vec![wide, none];
    let n = cloud.normalized();
    assert_eq!(n.upload_after.count, 1);
    assert_eq!(n.network.rate_limit, Some(Bitrate::from_mbps(1)));
    assert_eq!(n.network.line, Some(Bitrate::from_mbps(1)));
    assert_eq!(n.network.quiet_line, Bitrate::from_kbps(200), "20 % of the line");
    assert_eq!(n.playback.cache_budget, ByteSize::from_mib(512));
    assert_eq!(n.network.hours, [TimeWindow { days: Weekdays::ALL, start: 1439, end: 1439 }]);
    let mut high = CloudSettings {
        upload_after: UploadAge { count: u32::MAX, unit: AgeUnit::Months },
        ..CloudSettings::default()
    };
    high.network.rate_limit = Some(Bitrate::from_bps(u32::MAX));
    high.network.by_hand.rate_limit = true;
    high.network.quiet_line = Bitrate::from_bps(u32::MAX);
    high.network.line = Some(Bitrate::from_bps(u32::MAX));
    high.playback.cache_budget = ByteSize::from_bytes(u64::MAX);
    high.network.hours = vec![TimeWindow { days: Weekdays::ALL, start: 0, end: 60 }; 20];
    let n = high.normalized();
    assert_eq!(n.upload_after.count, 120);
    assert_eq!(n.network.rate_limit, Some(Bitrate::from_mbps(4000)));
    assert_eq!(n.network.line, Some(Bitrate::from_mbps(4000)));
    assert_eq!(n.network.quiet_line, Bitrate::from_mbps(800));
    assert_eq!(n.playback.cache_budget, ByteSize::from_gib(512));
    assert_eq!(n.network.hours.len(), MAX_TIME_WINDOWS);
}

/// `normalized` runs each target's own, so a hand-edited file loads in range.
#[test]
fn the_settings_normalize_their_targets() {
    let mut s = CloudSettings::default();
    let mut padded = s3_target("r2");
    padded.name = "  ".to_owned();
    let TargetKind::S3(s3) = &mut padded.kind;
    s3.endpoint = " https://s3.example.com/ ".to_owned();
    s3.prefix = "/clips/pc/".to_owned();
    s.targets = vec![padded, s3_target("r2"), s3_target("b2")];
    s.targets.push(serde_json::from_str(&broken_target()).unwrap());
    let n = s.normalized();
    let ids: Vec<&str> = n.targets.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["r2", "b2"], "the first of one id stays; a broken id leaves");
    let TargetKind::S3(s3) = &n.targets[0].kind;
    assert_eq!((s3.endpoint.as_str(), s3.prefix.as_str()), ("https://s3.example.com", "clips/pc"));
    assert_eq!(n.targets[0].name, "Cloudflare R2", "an empty name takes the provider's");
    assert!(n.target(&TargetId::new("b2").unwrap()).is_some());
    // An endpoint copied from a console without its scheme loads with `https://`.
    let mut bare = s3_target("b2");
    let TargetKind::S3(s3) = &mut bare.kind;
    s3.endpoint = "s3.eu-central-003.backblazeb2.com".to_owned();
    let n = CloudSettings { targets: vec![bare], ..CloudSettings::default() }.normalized();
    let TargetKind::S3(s3) = &n.targets[0].kind;
    assert_eq!(s3.endpoint, "https://s3.eu-central-003.backblazeb2.com");
}

fn broken_target() -> String {
    let mut json = serde_json::to_value(s3_target("x")).unwrap();
    json["id"] = serde_json::json!("../../x");
    json.to_string()
}

#[test]
fn the_upload_age_counts_days_weeks_and_thirty_day_months() {
    let created = WallTime::from_unix_millis(0);
    let day = 86_400_000;
    let at = WallTime::from_unix_millis;
    let three_days = UploadAge { count: 3, unit: AgeUnit::Days };
    assert!(!three_days.reached(created, at(3 * day - 1)));
    assert!(three_days.reached(created, at(3 * day)));
    assert!(UploadAge { count: 2, unit: AgeUnit::Weeks }.reached(created, at(14 * day)));
    let month = UploadAge::default();
    assert!(!month.reached(created, at(30 * day - 1)) && month.reached(created, at(30 * day)));
    assert!(!month.reached(at(day), created), "a clip from the future is not due");
}

#[test]
fn the_kinds_switch_auto_manual_and_recordings_and_edits_go_with_manual_clips() {
    let kinds = UploadKinds::default();
    assert!(kinds.includes(ClipKind::Auto) && kinds.includes(ClipKind::Manual));
    assert!(kinds.includes(ClipKind::Export) && !kinds.includes(ClipKind::Recording));
    let only_auto = UploadKinds { auto_clips: true, manual_clips: false, recordings: false };
    assert!(!only_auto.includes(ClipKind::Export));
}

#[test]
fn time_windows_hold_their_days_and_may_run_past_midnight() {
    let (monday, tuesday, saturday) = (0, 1, 5);
    let nights = TimeWindow { days: Weekdays::WORKDAYS, start: 22 * 60, end: 6 * 60 };
    assert!(nights.contains(monday, 23 * 60));
    assert!(nights.contains(tuesday, 5 * 60), "Monday's night into Tuesday");
    assert!(!nights.contains(monday, 5 * 60), "Sunday is not a workday");
    assert!(nights.contains(saturday, 60), "Friday's night into Saturday");
    assert!(!nights.contains(saturday, 23 * 60));
    let noon = TimeWindow { days: Weekdays::of(&[saturday, 9]), start: 12 * 60, end: 13 * 60 };
    assert!(noon.contains(saturday, 12 * 60) && !noon.contains(saturday, 13 * 60));
    let whole = TimeWindow { days: Weekdays::of(&[tuesday]), start: 300, end: 300 };
    assert!(whole.contains(tuesday, 0) && !whole.contains(monday, 0));
    assert!(!whole.contains(200, 0), "no such day");
    let limits = NetworkLimits { hours: vec![noon], ..NetworkLimits::default() };
    assert!(NetworkLimits::default().open_at(monday, 0), "no windows: always");
    assert!(!limits.open_at(monday, 12 * 60) && limits.open_at(saturday, 12 * 60 + 30));
}

/// Regression: a limit of 97 Mbit/s, 80 % of one connection's 121 Mbit/s,
/// capped a line ten times as fast. A limit the user did not set is none once the file is read.
#[test]
fn a_rate_limit_not_set_by_hand_is_cleared() {
    let stored = r#"{"network":{"rate_limit":96826492,"by_hand":{"rate_limit":false}}}"#;
    let cloud = serde_json::from_str::<CloudSettings>(stored).unwrap().normalized();
    assert_eq!(cloud.network.rate_limit, None);
    let mut set = CloudSettings::default();
    set.network.rate_limit = Some(Bitrate::from_mbps(250));
    set.network.by_hand.rate_limit = true;
    assert_eq!(set.normalized().network.rate_limit, Some(Bitrate::from_mbps(250)));
}

/// The rule: uploads only with 80 % of the line free. Every stored level of an older rule (twice
/// the other traffic, at least 1 Mbit/s, the 1.5 Mbit/s set by hand then, 80 % of the line) gives
/// way to 20 % of the line's speed when the file is read: the speed test's, or the one the user
/// typed. A measurement written with the other traffic the speed test no longer measures still
/// reads.
#[test]
fn every_stored_busy_level_becomes_a_share_of_the_line() {
    let measured = r#""measured":{"at":0,"interface":7,"other_traffic":67174,"upload":121033115}"#;
    for (stored, hand) in [(1_000_000, false), (1_500_000, true), (96_826_492, false)] {
        let json = format!(
            r#"{{"network":{{"quiet_line":{stored},"by_hand":{{"quiet_line":{hand}}},{measured}}}}}"#
        );
        let cloud = serde_json::from_str::<CloudSettings>(&json).unwrap().normalized();
        assert_eq!(cloud.network.quiet_line, Bitrate::from_bps(24_206_623), "{stored}");
    }
    let mut typed = CloudSettings::default();
    typed.network.line = Some(Bitrate::from_mbps(1250));
    assert_eq!(typed.normalized().network.quiet_line, Bitrate::from_mbps(250));
}

/// A settings file from before the line was measured holds neither field.
#[test]
fn an_older_file_reads_as_not_measured_and_nothing_set_by_hand() {
    let old = r#"{"network":{"rate_limit":20000000,"quiet_line":30000000}}"#;
    let network = serde_json::from_str::<CloudSettings>(old).unwrap().network;
    assert_eq!(network.rate_limit, Some(Bitrate::from_mbps(20)));
    assert_eq!((network.measured, network.by_hand), (None, HandSet::default()));

    let measured = LineMeasurement {
        at: WallTime::from_unix_millis(1_794_000_000_000),
        interface: 0x0006_0080_0000_0000,
        upload: Bitrate::from_mbps(40),
        download: None,
    };
    let kept = NetworkLimits {
        measured: Some(measured),
        quiet_line: Bitrate::from_mbps(8),
        by_hand: HandSet { rate_limit: true },
        ..network
    };
    let json = serde_json::to_string(&kept).unwrap();
    let back: NetworkLimits = serde_json::from_str(&json).unwrap();
    assert_eq!(back.clone().normalized(), kept, "in range: normalized changes nothing");
    assert_eq!(back, kept);
}
