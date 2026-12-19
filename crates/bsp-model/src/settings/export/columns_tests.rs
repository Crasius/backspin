use super::{Columns, TRACK_BITRATE, Taken, columns};
use crate::settings::{ClipFacts, ExportPreset, Limit, Picture, RateCap};
use crate::time::TimeSpan;
use crate::units::{Bitrate, FrameRate, FrameSize};

fn clip(secs: i64, tracks: u32) -> ClipFacts {
    ClipFacts {
        size: FrameSize::new(2560, 1440),
        frame_rate: FrameRate::fps(144),
        bitrate: Bitrate::from_mbps(100),
        length: TimeSpan::from_secs(secs),
        tracks,
        track_bitrate: TRACK_BITRATE,
    }
}

fn all(presets: &[ExportPreset], taken: &Taken) -> Vec<Columns> {
    presets.iter().map(|preset| columns(preset, taken)).collect()
}

fn cells(made: &[Columns]) -> Vec<(&str, &str, bool)> {
    made.iter().map(|c| (c.picture.as_str(), c.size.as_str(), c.why.is_some())).collect()
}

/// What the shipped three make of a 0:48 clip and of a 0:28 part; a size preset shows its limit, a
/// bitrate preset its estimate.
#[test]
fn one_clip_shows_what_each_preset_makes_of_it() {
    let shipped = ExportPreset::shipped();
    let made = all(&shipped, &Taken::One(clip(48, 2)));
    assert_eq!(cells(&made)[0], ("720p60", "20\u{a0}MB", false));
    assert_eq!(made[1].picture, "1440p60");
    assert_eq!(made[2].picture, "1080p60");
    assert!(made.iter().all(|c| !c.size.is_empty()), "{made:?}");
    let kept = all(&shipped, &Taken::One(clip(28, 2)));
    assert_eq!(kept[0].picture, "1080p60", "a shorter part fits a larger picture");
}

/// Which entries rest and why: a size preset on a clip too long for it, with the way out; the
/// bitrate presets still run, and a shorter cut fits again.
#[test]
fn a_size_preset_rests_on_a_clip_too_long_for_it_and_says_why() {
    let made = all(&ExportPreset::shipped(), &Taken::One(clip(10 * 60, 2)));
    let why = "Too long for 20\u{a0}MB. Shorten it in Trim or use a larger preset.";
    assert_eq!(made[0].why.as_deref(), Some(why));
    assert_eq!((made[0].picture.as_str(), made[0].size.as_str()), ("", ""));
    assert_eq!((made[1].why.as_ref(), made[2].why.as_ref()), (None, None));
    let shorter = all(&ExportPreset::shipped(), &Taken::One(clip(60, 2)));
    assert_eq!(shorter[0].why, None, "a shorter cut fits again");
}

/// A selection shows each preset's own limit, and nothing rests.
#[test]
fn a_selection_shows_each_presets_own_limit() {
    let mut presets = ExportPreset::shipped().to_vec();
    let mut source = presets[2].clone();
    source.picture = Picture::Source;
    source.frame_rate = RateCap::Source;
    source.limit = Limit::Bitrate(Bitrate::from_mbps(50));
    presets.push(source);
    let shown = all(&presets, &Taken::Many);
    let want = [
        ("", "20\u{a0}MB", false),
        ("1440p60", "", false),
        ("1080p60", "", false),
        ("Source", "", false),
    ];
    assert_eq!(cells(&shown), want);
}
