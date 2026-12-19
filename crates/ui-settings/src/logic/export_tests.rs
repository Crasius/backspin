use bsp_model::clip::VideoCodec;
use bsp_model::settings::{ExportPreset, ExportSettings, Limit, Picture, PresetId, RateCap, Sound};
use bsp_model::time::TimeSpan;
use bsp_model::units::{Bitrate, ByteSize};

use super::*;

fn shipped(id: &str) -> ExportPreset {
    ExportPreset::shipped_by_id(&PresetId::new(id)).expect("a shipped id")
}

fn rows(preset: &ExportPreset) -> Vec<(String, String, String, bool)> {
    what_you_get(preset)
        .into_iter()
        .map(|row| (row.length, row.result, row.size, row.is_rough))
        .collect()
}

fn row(length: &str, result: &str, size: &str, is_rough: bool) -> (String, String, String, bool) {
    (length.to_owned(), result.to_owned(), size.to_owned(), is_rough)
}

#[test]
fn what_you_get_from_discord_follows_the_ladder_and_shows_the_limit_as_the_size() {
    assert_eq!(
        rows(&shipped("discord")),
        [
            row("0:15", "1080p60 at 10.1 Mbit/s", "20 MB", false),
            row("0:30", "1080p60 at 5.0 Mbit/s", "20 MB", false),
            row("1:00", "720p60 at 2.4 Mbit/s", "20 MB", false),
            row("2:00", "480p30 at 1.1 Mbit/s, rough", "20 MB", true),
        ]
    );
}

#[test]
fn what_you_get_from_a_bitrate_preset_shows_the_files_size() {
    let youtube = rows(&shipped("youtube"));
    assert_eq!(youtube[0], row("0:15", "1440p60 at 24.0 Mbit/s", "45 MB", false));
    assert_eq!(youtube[3].1, "1440p60 at 24.0 Mbit/s");
    let compact = rows(&shipped("compact"));
    assert_eq!(compact[0].1, "1080p60 at 8.0 Mbit/s", "the share of 1080p at its own top");
    let slow =
        ExportPreset { limit: Limit::Bitrate(Bitrate::from_kbps(900)), ..shipped("compact") };
    assert!(rows(&slow).iter().all(|row| row.3 && row.1.ends_with(", rough")));
}

#[test]
fn a_clip_too_long_for_the_size_says_so_without_a_size() {
    let small = ExportPreset { limit: Limit::megabytes(5), ..shipped("discord") };
    let last = what_you_get(&small).pop().unwrap();
    assert_eq!(
        last,
        Outcome {
            length: "2:00".to_owned(),
            result: "Too long for 5.0 MB".to_owned(),
            size: String::new(),
            is_rough: true,
        }
    );
}

#[test]
fn the_rows_words_name_limit_picture_and_codec() {
    assert_eq!(summary(&shipped("discord")), "Fits in 20 MB, picture as it fits, H.264");
    assert_eq!(summary(&shipped("youtube")), "24 Mbit/s, up to 1440p60, H.264");
    assert_eq!(summary(&shipped("compact")), "8 Mbit/s, up to 1080p60, H.264");
    let source = ExportPreset {
        picture: Picture::Source,
        frame_rate: RateCap::Fps30,
        codec: VideoCodec::Av1,
        limit: Limit::Bitrate(Bitrate::from_kbps(2_500)),
        ..shipped("compact")
    };
    assert_eq!(summary(&source), "2.5 Mbit/s, source picture, up to 30 fps, AV1");
    let plain = ExportPreset { frame_rate: RateCap::Source, ..source };
    assert_eq!(summary(&plain), "2.5 Mbit/s, source picture, AV1");
}

#[test]
fn more_folds_codec_sound_and_overlay_into_one_line() {
    assert_eq!(
        more_summary(&shipped("discord")),
        "H.264, one mixed sound track at 128 kbit/s, overlay burnt in"
    );
    let separate = ExportPreset { sound: Sound::Separate, overlay: false, ..shipped("discord") };
    assert_eq!(more_summary(&separate), "H.264, separate sound tracks, no overlay");
}

#[test]
fn as_it_fits_is_offered_only_under_a_size_limit() {
    assert_eq!(pictures(Limit::megabytes(20)).first(), Some(&Picture::AsItFits));
    assert!(!pictures(Limit::Bitrate(Bitrate::from_mbps(8))).contains(&Picture::AsItFits));
    assert_eq!(rates(Limit::megabytes(20)).len(), 4);
    assert_eq!(
        rates(Limit::Bitrate(Bitrate::from_mbps(8))),
        [RateCap::Source, RateCap::Fps60, RateCap::Fps30]
    );
}

#[test]
fn switching_the_limit_starts_at_its_kinds_value_or_takes_the_parked_one_back() {
    let discord = shipped("discord");
    let by_rate = switch_limit(&discord, false, None);
    assert_eq!(by_rate.limit, BITRATE_START);
    assert_eq!(
        (by_rate.picture, by_rate.frame_rate),
        (Picture::Source, RateCap::Source),
        "as it fits means nothing under a bitrate"
    );
    let parked = Some(Limit::megabytes(50));
    assert_eq!(switch_limit(&by_rate, true, parked).limit, Limit::megabytes(50));
    assert_eq!(switch_limit(&by_rate, true, Some(BITRATE_START)).limit, SIZE_START, "wrong kind");
    assert_eq!(switch_limit(&discord, true, None), discord, "already a size");
}

#[test]
fn a_typed_value_lands_in_its_unit_and_its_range() {
    assert_eq!(with_value(Limit::megabytes(20), 50.0), Limit::megabytes(50));
    assert_eq!(with_value(Limit::megabytes(20), 0.0), Limit::megabytes(1), "1 MB at least");
    let rate = with_value(Limit::Bitrate(Bitrate::from_mbps(8)), 2.5);
    assert_eq!(rate, Limit::Bitrate(Bitrate::from_kbps(2_500)));
    assert_eq!(with_value(rate, 900.0), Limit::Bitrate(Bitrate::from_mbps(400)));
    assert!((limit_value(Limit::megabytes(20)) - 20.0).abs() < 1e-9);
    assert!((limit_value(rate) - 2.5).abs() < 1e-9);
}

#[test]
fn a_typed_name_is_trimmed_cut_and_never_empty() {
    assert_eq!(name_of("  Discord Nitro "), Some("Discord Nitro".to_owned()));
    assert_eq!(name_of("   "), None);
    assert_eq!(name_of(&"x".repeat(60)).map(|name| name.chars().count()), Some(40));
}

#[test]
fn a_dragged_row_lands_in_the_gap_under_the_pointer() {
    let middles = [28.0, 84.0, 140.0];
    assert_eq!(drop_slot(&middles, 0.0), 0);
    assert_eq!(drop_slot(&middles, 100.0), 2);
    assert_eq!(drop_slot(&middles, 500.0), 3);
    assert_eq!(moved_to(0, 3), Some(2), "the first below the last");
    assert_eq!(moved_to(2, 0), Some(0));
    assert_eq!(moved_to(1, 1), None, "into its own gap above");
    assert_eq!(moved_to(1, 2), None, "into its own gap below");
}

#[test]
fn the_list_offers_reset_for_a_changed_shipped_preset_and_restore_for_a_missing_one() {
    let mut settings = ExportSettings::default();
    let none = offers(&settings, Some(0));
    assert_eq!(none, Offers { add: true, reset: false, restore: false });
    settings.presets[0].limit = Limit::megabytes(50);
    assert!(offers(&settings, Some(0)).reset, "Discord at 50 MB");
    let own = settings.add_new().unwrap();
    settings.presets[own].limit = Limit::megabytes(50);
    assert!(!offers(&settings, Some(own)).reset, "the user's own has nothing to go back to");
    settings.delete(1);
    assert!(offers(&settings, None).restore, "YouTube is missing");
    while settings.add_new().is_some() {}
    assert_eq!(offers(&settings, None), Offers { add: false, reset: false, restore: false });
}

#[test]
fn after_a_delete_the_next_preset_is_chosen() {
    assert_eq!(chosen_after_delete(2, 0), Some(0));
    assert_eq!(chosen_after_delete(2, 2), Some(1), "the last went: the one before");
    assert_eq!(chosen_after_delete(0, 0), None);
}

#[test]
fn sizes_and_lengths_read_as_the_board_writes_them() {
    assert_eq!(size_words(ByteSize::from_bytes(8_400_000)), "8.4 MB");
    assert_eq!(size_words(ByteSize::from_bytes(312_000_000)), "312 MB");
    assert_eq!(size_words(ByteSize::from_bytes(1_240_000_000)), "1.2 GB");
    assert_eq!(clock(TimeSpan::from_secs(75)), "1:15");
    assert_eq!(rate_words(Bitrate::from_mbps(24)), "24 Mbit/s");
}

#[test]
fn the_folders_head_counts_its_exports() {
    assert_eq!(folder_words(FolderRead::Reading), "Reading the folder.");
    assert_eq!(folder_words(FolderRead::Failed), "The folder could not be read.");
    assert_eq!(
        folder_words(FolderRead::Read(FolderUse::default())),
        "No exports in the folder yet."
    );
    let use_ = FolderUse { files: 14, bytes: ByteSize::from_bytes(312_000_000) };
    assert_eq!(folder_words(FolderRead::Read(use_)), "14 files, 312 MB in the folder.");
    assert!(is_export(std::path::Path::new("a - Discord.MP4")));
    assert!(!is_export(std::path::Path::new("a - Discord.mp4.part")));
}

#[test]
fn an_empty_that_left_files_says_why() {
    let done = |deleted, kept| Emptied { deleted, kept };
    assert_eq!(emptied_words(done(3, 0)), None, "all went: no line");
    assert_eq!(
        emptied_words(done(0, 1)).unwrap(),
        "1 export stayed: open in another program, or Windows could not delete it."
    );
    assert_eq!(
        emptied_words(done(1, 2)).unwrap(),
        "2 exports stayed: open in another program, or Windows could not delete them."
    );
}
