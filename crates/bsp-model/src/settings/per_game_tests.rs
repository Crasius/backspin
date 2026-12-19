//! Per-game settings: what a game runs on, what an entry keeps, what the file holds and how own
//! values are clamped.

use super::*;
use crate::settings::AutoClipSettings;

fn cs2() -> GameId {
    GameId::new("cs2")
}

fn finals() -> GameId {
    GameId::new("the-finals")
}

fn mbps(rate: u32) -> RateControl {
    RateControl::Bitrate(Bitrate::from_mbps(rate))
}

/// The table names every field of both sections: a field added to the settings without a
/// [`GameField`] could not be set per game.
#[test]
fn every_recording_and_audio_field_is_a_game_field() {
    let keys = |value: serde_json::Value| value.as_object().map_or(0, serde_json::Map::len);
    let recording = keys(serde_json::to_value(RecordingSettings::default()).unwrap());
    let audio = keys(serde_json::to_value(AudioSettings::default()).unwrap());
    assert_eq!(GameField::ALL.len(), recording + audio);
    // Each field reads and writes its own value: setting it from changed settings makes exactly
    // that field differ.
    let all_games = Settings::default();
    let mut other = all_games.clone();
    other.recording = RecordingSettings {
        codec: VideoCodec::Hevc,
        frame_rate: 60,
        resolution: OutputResolution::Height(1080),
        rate_control: mbps(40),
        replay_buffer: TimeSpan::from_secs(300),
        buffer_with_game: false,
        // The default is the SSD.
        buffer_storage: BufferStorage::Memory,
        clip_length: TimeSpan::from_secs(45),
        short_clip_length: TimeSpan::from_secs(10),
        hdr: true,
        full_chroma: true,
        capture: CaptureSource::Monitor,
        cursor: true,
        sharp_regions: crate::settings::SharpRegions::from_slice(&[
            crate::settings::SharpRegion::CENTRE,
        ]),
        input: false,
        input_keys: KeySet::EMPTY,
        input_depth: false,
    };
    other.audio = AudioSettings {
        system: true,
        microphone: true,
        microphone_device: Some("usb".to_owned()),
        bitrate: Bitrate::from_kbps(128),
    };
    for &field in GameField::ALL {
        let mut settings = all_games.clone();
        settings.per_game.set(&cs2(), field, &other);
        let own = settings.for_game(&cs2());
        let differing: Vec<GameField> =
            GameField::ALL.iter().copied().filter(|f| f.differs(&all_games, &own)).collect();
        assert_eq!(differing, [field], "{field:?}");
        assert!(!field.differs(&other, &own), "{field:?} took the value");
    }
}

#[test]
fn a_game_runs_on_its_own_values_and_follows_the_rest_also_when_that_changes_later() {
    let mut settings = Settings::default();
    let mut edited = settings.clone();
    edited.recording.rate_control = mbps(60);
    settings.per_game.set(&cs2(), GameField::RateControl, &edited);

    let own = settings.for_game(&cs2());
    assert_eq!(own.recording.rate_control, mbps(60));
    assert_eq!(own.recording.frame_rate, 144, "follows");
    assert_eq!(settings.for_game(&finals()), settings, "a game without an entry: all games");
    assert_eq!(settings.recording_for(&cs2()), own.recording);

    // The all-games values change later: the game follows them, but for its own bitrate.
    settings.recording.frame_rate = 60;
    settings.recording.rate_control = mbps(20);
    settings.audio.system = true;
    let own = settings.for_game(&cs2());
    assert_eq!((own.recording.frame_rate, own.audio.system), (60, true));
    assert_eq!(own.recording.rate_control, mbps(60), "its own value stays");

    // An own value equal to the all-games one is still the game's own.
    settings.recording.rate_control = mbps(60);
    assert!(settings.per_game.is_overridden(&cs2(), GameField::RateControl));
    settings.recording.rate_control = mbps(100);
    assert_eq!(settings.for_game(&cs2()).recording.rate_control, mbps(60));

    settings.per_game.reset(&cs2(), GameField::RateControl);
    assert_eq!(settings.for_game(&cs2()).recording.rate_control, mbps(100));
    assert!(!settings.per_game.is_overridden(&cs2(), GameField::RateControl));
}

/// The user adds a game and sets nothing yet: the entry is there until they remove it.
#[test]
fn an_entry_stays_without_an_own_value_until_the_owner_removes_it() {
    let mut settings = Settings::default();
    assert!(settings.per_game.add(&cs2()).is_empty());
    settings.per_game.set(&finals(), GameField::Cursor, &Settings::default());
    settings.per_game.reset(&finals(), GameField::Cursor);
    let settings = settings.normalized();
    let listed: Vec<&str> = settings.per_game.games().map(GameId::as_str).collect();
    assert_eq!(listed, ["cs2", "the-finals"], "both stay, with no own value");
    assert!(settings.per_game.contains(&cs2()));

    let json = serde_json::to_string(&settings).unwrap();
    assert!(json.contains(r#""per_game":{"cs2":{},"the-finals":{}}"#), "{json}");
    let mut loaded: Settings = serde_json::from_str(&json).unwrap();
    assert_eq!(loaded, settings);

    assert!(loaded.per_game.remove(&cs2()));
    assert!(!loaded.per_game.remove(&cs2()), "it had no entry any more");
    assert_eq!(loaded.per_game.games().count(), 1);
    // A reset or a question about a game without an entry adds none.
    loaded.per_game.reset(&cs2(), GameField::Cursor);
    assert!(!loaded.per_game.is_overridden(&cs2(), GameField::Cursor));
    assert!(!loaded.per_game.contains(&cs2()));
}

#[test]
fn a_file_without_the_section_loads_as_before_and_a_file_holds_only_the_own_values() {
    let old = r#"{"version":2,"recording":{"frame_rate":240},"audio":{"system":true}}"#;
    let settings: Settings = serde_json::from_str(old).unwrap();
    assert_eq!(settings.per_game, PerGameSettings::default());
    assert_eq!((settings.recording.frame_rate, settings.audio.system), (240, true));
    assert_eq!(settings.for_game(&cs2()), settings);

    let file = r#"{"per_game":{"cs2":{"recording":{"frame_rate":60,"rate_control":{"quality":30}},
                  "audio":{"microphone":true,"microphone_device":null}},
                  "the-finals":{"audio":{"microphone_device":"usb"}}}}"#;
    let settings: Settings = serde_json::from_str(file).unwrap();
    let own = settings.per_game.get(&cs2()).unwrap();
    assert_eq!(own.recording.frame_rate, Some(60));
    assert_eq!(own.recording.rate_control, Some(RateControl::Quality(30)));
    assert_eq!(own.recording.cursor, None);
    assert_eq!(own.audio.microphone_device, Some(None), "its own choice of the default device");
    assert_eq!(own.audio.bitrate, None);
    let finals_own = settings.per_game.get(&finals()).unwrap();
    assert_eq!(finals_own.audio.microphone_device, Some(Some("usb".to_owned())));
    assert_eq!(finals_own.audio.microphone, None, "a missing key follows");

    let saved = serde_json::to_value(&settings.per_game).unwrap();
    let expected: serde_json::Value = serde_json::from_str(
        r#"{"cs2":{"recording":{"frame_rate":60,"rate_control":{"quality":30}},
            "audio":{"microphone":true,"microphone_device":null}},
            "the-finals":{"audio":{"microphone_device":"usb"}}}"#,
    )
    .unwrap();
    assert_eq!(saved, expected, "only the own values, the null device among them");
    let again: PerGameSettings = serde_json::from_value(saved).unwrap();
    assert_eq!(again, settings.per_game);
}

/// The default device as a game's own choice wins over a device all games use.
#[test]
fn a_games_own_default_microphone_wins_over_the_all_games_device() {
    let mut settings = Settings::default();
    settings.audio.microphone_device = Some("headset".to_owned());
    let mut edited = settings.clone();
    edited.audio.microphone_device = None;
    settings.per_game.set(&cs2(), GameField::MicrophoneDevice, &edited);
    assert_eq!(settings.for_game(&cs2()).audio.microphone_device, None);
    assert_eq!(settings.for_game(&finals()).audio.microphone_device.as_deref(), Some("headset"));
}

#[test]
fn own_values_are_clamped_into_their_ranges_and_against_what_the_game_runs_on() {
    let mut settings = Settings::default();
    let own = settings.per_game.add(&cs2());
    own.recording.frame_rate = Some(1000);
    own.recording.rate_control = Some(RateControl::Quality(0));
    own.recording.clip_length = Some(TimeSpan::from_secs(900));
    own.audio.bitrate = Some(Bitrate::from_kbps(320));
    // Its own buffer is shorter than the clip lengths it follows.
    let short = settings.per_game.add(&finals());
    short.recording.replay_buffer = Some(TimeSpan::from_secs(20));
    short.recording.short_clip_length = Some(TimeSpan::from_secs(1));
    for game in [cs2(), finals()] {
        settings.auto_clips.edit(&game, &[], |rules| rules.fight_span = TimeSpan::from_secs(100));
    }

    let settings = settings.normalized();
    let own = settings.per_game.get(&cs2()).unwrap();
    assert_eq!(own.recording.frame_rate, Some(240));
    assert_eq!(own.recording.rate_control, Some(RateControl::Quality(1)));
    assert_eq!(own.recording.clip_length, Some(TimeSpan::from_secs(120)), "the buffer it follows");
    assert_eq!(own.audio.bitrate, Some(Bitrate::from_kbps(192)));
    assert_eq!(own.recording.replay_buffer, None, "a followed value gets no own one");

    let short = settings.per_game.get(&finals()).unwrap();
    assert_eq!(short.recording.short_clip_length, Some(TimeSpan::from_secs(5)));
    assert_eq!(short.recording.clip_length, None);
    let runs_on = settings.for_game(&finals()).recording;
    assert_eq!(runs_on.replay_buffer, TimeSpan::from_secs(20));
    assert_eq!(runs_on.clip_length, TimeSpan::from_secs(20), "followed, within its own buffer");
    assert_eq!(settings.recording.clip_length, TimeSpan::from_secs(120), "all games keep theirs");

    // Each game's fight span stays within the buffer that game runs with.
    let span = |rules: &AutoClipSettings, game: &GameId| rules.rules_for(game, &[]).fight_span;
    assert_eq!(span(&settings.auto_clips, &cs2()), TimeSpan::from_secs(100));
    assert_eq!(span(&settings.auto_clips, &finals()), TimeSpan::from_secs(20));
    assert_eq!(settings.clone().normalized(), settings, "clamping is stable");
}

/// Sharper regions per game: a game's own list over the all-games one, its own choice
/// of none included, and only an own list in the file.
#[test]
fn a_game_has_its_own_sharper_regions_or_follows_the_all_games_ones() {
    use crate::settings::{SharpRegion, SharpRegions, Sharpness};
    let centre = SharpRegions::from_slice(&[SharpRegion::CENTRE]);
    let mut settings = Settings::default();
    assert!(settings.recording.sharp_regions.is_empty(), "off by default");
    settings.recording.sharp_regions = centre;
    assert_eq!(settings.for_game(&cs2()).recording.sharp_regions, centre, "follows");

    let corner = SharpRegion { x: 0, y: 0, width: 2_000, height: 2_000, strength: Sharpness::High };
    let mut own = Settings::default();
    own.recording.sharp_regions = SharpRegions::from_slice(&[corner]);
    settings.per_game.set(&cs2(), GameField::SharpRegions, &own);
    settings.per_game.set(&finals(), GameField::SharpRegions, &Settings::default());
    assert_eq!(settings.for_game(&cs2()).recording.sharp_regions.as_slice(), [corner]);
    assert!(settings.for_game(&finals()).recording.sharp_regions.is_empty(), "its own none");

    let saved = serde_json::to_value(&settings.per_game).unwrap();
    let expected: serde_json::Value = serde_json::from_str(
        r#"{"cs2":{"recording":{"sharp_regions":[{"x":0,"y":0,"width":2000,"height":2000,
            "strength":"high"}]}},"the-finals":{"recording":{"sharp_regions":[]}}}"#,
    )
    .unwrap();
    assert_eq!(saved, expected);
    let text = serde_json::to_string(&settings).unwrap();
    assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
    settings.per_game.reset(&cs2(), GameField::SharpRegions);
    assert_eq!(settings.for_game(&cs2()).recording.sharp_regions, centre);
}
