//! The sidecar of a clip or recording the engine wrote (`bsp_model::clip::Sidecar`): drafted before
//! the write, for the file name, and completed from the writer's summary.
//!
//! - **Video.** Size and rate from the session's `VideoSpec`. The bitrate is the configured one
//!   for a constant bitrate; for constant quality, the file's own average (bytes over duration).
//!   HDR stays off: the engine encodes 8-bit SDR only, an HDR capture tone-mapped to SDR on the
//!   GPU; bsp-gpu has no P010 conversion.
//! - **Audio.** One entry per audio track the file holds samples of, in file order.
//! - **Markers.** One per event from `clips::window::markers`, at offsets from the file's first
//!   frame, each described by its event's own definition, with the chain it counts as and the
//!   streak over it from the kinds the file's game declares ([`mark`]): the sidecar
//!   holds each kind's words, mark and weight itself, so the library reads no declaration.
//! - **Facets.** The draft's, which the control thread reads from its log when it cuts the clip
//!   or starts the recording (`crate::clips::facets`).
//! - **What add-ons know.** The draft's, as facets (`crate::clips::known`).
//! - **When it began.** The wall time of the file's first picture, whose own time is the engine's:
//!   the draft holds one moment on both clocks ([`Draft::moment`]).

use bsp_media::TrackSpec;
use bsp_model::clip::{
    AudioTrackInfo, ClipKind, Facet, Films, SIDECAR_VERSION, Sidecar, VideoCodec, VideoInfo,
};
use bsp_model::event::{BOOKMARK, Event, EventDef, EventKind};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::time::{HNS_PER_SEC, TimeSpan, Timestamp, WallTime};
use bsp_model::units::{Bitrate, ByteSize};

use crate::clips::known::Ext;
use crate::clips::timeline::Tracks;
use crate::clips::window::Label;

/// Who and what a new file is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Draft {
    pub(crate) id: ClipId,
    pub(crate) game: GameId,
    pub(crate) game_name: String,
    pub(crate) kind: ClipKind,
    pub(crate) created: WallTime,
    /// One moment by the engine's clock and by the wall clock, taken together.
    pub(crate) moment: (Timestamp, WallTime),
    /// `Some` for a constant bitrate.
    pub(crate) bitrate: Option<Bitrate>,
    /// The title a source gave the clip (`crate::clips::window`, Titles); it names the file.
    pub(crate) title: Option<String>,
    /// The facts of the game session the file is filed under (`crate::clips::facets`).
    pub(crate) facets: Vec<Facet>,
    /// What the add-ons said was true at the cut (`crate::clips::known`).
    pub(crate) known: Ext,
    /// The event kinds the game declares (`bsp_integration::Game::events`): what a marker's kind
    /// counts as and the streaks over it ([`mark`]); empty for a game without declarations.
    pub(crate) events: &'static [&'static EventDef],
}

/// What the writer reports about the finished file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Written<'a> {
    pub(crate) duration: TimeSpan,
    pub(crate) bytes: ByteSize,
    /// Samples written per track, in file order (video first).
    pub(crate) samples: &'a [u64],
}

/// The sidecar before the write of a file whose first picture was taken at `first`: names the
/// file, holds no duration yet.
pub(crate) fn draft(draft: &Draft, tracks: &Tracks, first: Timestamp) -> Sidecar {
    let video = tracks.video.as_video();
    let (width, height, frame_rate) = video
        .map_or((0, 0, bsp_model::units::FrameRate::default()), |v| {
            (v.width, v.height, v.frame_rate)
        });
    let codec = video.map_or(VideoCodec::default(), |v| v.config.codec());
    let (at, wall) = draft.moment;
    Sidecar {
        overlay: None,
        films: Films::default(),
        version: SIDECAR_VERSION,
        id: draft.id,
        game: draft.game.clone(),
        game_name: draft.game_name.clone(),
        kind: draft.kind,
        created: draft.created,
        began: Some(wall + first.since(at)),
        duration: TimeSpan::ZERO,
        video: VideoInfo {
            codec,
            width,
            height,
            frame_rate,
            bitrate: draft.bitrate.unwrap_or(Bitrate::from_bps(0)),
            hdr: false,
        },
        audio: Vec::new(),
        markers: Vec::new(),
        kinds: Vec::new(),
        title: draft.title.clone(),
        favourite: false,
        trim: None,
        labels: Vec::new(),
        tags: Vec::new(),
        source_clip: None,
        facets: draft.facets.clone(),
        copies: Vec::new(),
        brought_back: false,
        moved_from: Vec::new(),
        input_removed: false,
        ext: draft.known.clone(),
        collections: Vec::new(),
        rounds: Vec::new(),
        matches: Vec::new(),
    }
}

/// Makes the events `marked`, each at its offset from the file's first frame, the file's
/// markers, each described by its event's own definition (module doc, Markers), a bookmark also
/// by the words an add-on gave it (`super::window`, Labels).
pub(crate) fn mark(
    sidecar: &mut Sidecar,
    draft: &Draft,
    marked: &[(Event, TimeSpan)],
    labels: &[Label],
) {
    sidecar.mark(marked, draft.events);
    let bookmark = EventKind::of(&BOOKMARK);
    let mut labels: Vec<&Label> = labels.iter().collect();
    for ((event, _), marker) in marked.iter().zip(&mut sidecar.markers) {
        let own = labels.iter().position(|(at, _)| event.kind == bookmark && *at == event.time);
        marker.label = own.map(|own| labels.remove(own).1.clone());
    }
}

/// Completes `sidecar` from the writer's report (module doc).
pub(crate) fn complete(
    sidecar: &mut Sidecar,
    tracks: &Tracks,
    written: &Written<'_>,
    measured_bitrate: bool,
) {
    sidecar.duration = written.duration;
    if measured_bitrate {
        sidecar.video.bitrate = average_bitrate(written.bytes, written.duration);
    }
    sidecar.audio = tracks
        .audio
        .iter()
        .zip(written.samples.iter().skip(1))
        .filter(|(_, samples)| **samples > 0)
        .filter_map(|(spec, _)| audio_info(spec))
        .collect();
}

fn audio_info(spec: &TrackSpec) -> Option<AudioTrackInfo> {
    let audio = spec.as_audio()?;
    Some(AudioTrackInfo {
        kind: audio.kind,
        sample_rate: audio.sample_rate(),
        channels: audio.channels(),
    })
}

/// Bytes over a duration as bits per second, saturating; 0 for an empty duration.
fn average_bitrate(bytes: ByteSize, duration: TimeSpan) -> Bitrate {
    let hns = u128::try_from(duration.as_hns()).unwrap_or(0);
    if hns == 0 {
        return Bitrate::from_bps(0);
    }
    let bits = u128::from(bytes.as_bytes()) * 8 * u128::from(HNS_PER_SEC.unsigned_abs());
    Bitrate::from_bps(u32::try_from(bits / hns).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::{AudioTrackKind, ClipMarker};
    use bsp_model::event::{Confidence, EventSource};
    use bsp_model::time::Clock;
    use bsp_model::time::ManualClock;

    use super::*;
    use crate::clips::timeline::tests::{audio_spec, video_spec};
    use crate::test_kinds::declared;

    #[test]
    fn a_sidecar_takes_its_video_shape_and_track_info_from_the_writer_summaries() {
        let clock =
            ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(1_750_000_000_000));
        let tracks = Tracks {
            video: video_spec(60),
            audio: vec![audio_spec(AudioTrackKind::Game), audio_spec(AudioTrackKind::Microphone)],
        };
        let info = Draft {
            id: ClipId::new(&clock),
            game: GameId::new("cs2"),
            game_name: "Counter-Strike 2".to_owned(),
            kind: ClipKind::Auto,
            created: clock.wall_now(),
            moment: (clock.now(), clock.wall_now()),
            bitrate: None,
            title: None,
            facets: Vec::new(),
            known: Ext::new(),
            events: cs2_events(),
        };
        let mut sidecar = draft(&info, &tracks, clock.now());
        assert_eq!((sidecar.video.width, sidecar.video.height), (2560, 1440));
        // 10 s, 12.5 MB: 10 Mbit/s; the microphone track came out empty.
        let written = Written {
            duration: TimeSpan::from_secs(10),
            bytes: ByteSize::from_bytes(12_500_000),
            samples: &[600, 469, 0],
        };
        complete(&mut sidecar, &tracks, &written, true);
        assert_eq!(sidecar.game_name, "Counter-Strike 2");
        assert_eq!(sidecar.duration, TimeSpan::from_secs(10));
        assert_eq!(sidecar.video.bitrate, Bitrate::from_mbps(10));
        assert_eq!(sidecar.video.frame_rate, bsp_model::units::FrameRate::fps(60));
        assert_eq!(
            sidecar.audio,
            [AudioTrackInfo { kind: AudioTrackKind::Game, sample_rate: 48_000, channels: 2 }]
        );
    }

    fn cs2_events() -> &'static [&'static EventDef] {
        bsp_games::by_id(&GameId::new("cs2")).expect("a registered game").events
    }

    /// An event of `kind` from the game's API, `millis` into the file.
    fn happened(kind: &'static EventDef, millis: i64) -> (Event, TimeSpan) {
        let event = Event::new(kind, Timestamp::from_hns(0), EventSource::GameApi);
        (event, TimeSpan::from_millis(millis))
    }

    fn marker(kind: &str, millis: i64) -> ClipMarker {
        ClipMarker {
            kind: kind.to_owned(),
            value: 0,
            lead: TimeSpan::ZERO,
            at: TimeSpan::from_millis(millis),
            source: EventSource::GameApi,
            confidence: Confidence::CERTAIN,
            label: None,
        }
    }

    /// The sidecar makes one marker of each event and describes it by the event's own
    /// definition: each kind with its words, the kinds it counts as in one flat list
    /// and the streak over them from the game's declarations; the hotkey's bookmark by the
    /// base's, and an event of a kind the game does not declare by its own definition.
    #[test]
    fn a_sidecar_describes_its_markers_by_the_games_declared_kinds() {
        let tracks = Tracks { video: video_spec(60), audio: Vec::new() };
        let clock = ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(1));
        let info = Draft {
            id: ClipId::new(&clock),
            game: GameId::new("cs2"),
            game_name: "Counter-Strike 2".to_owned(),
            kind: ClipKind::Auto,
            created: clock.wall_now(),
            moment: (clock.now(), clock.wall_now()),
            bitrate: None,
            title: None,
            facets: Vec::new(),
            known: Ext::new(),
            events: cs2_events(),
        };
        let mut sidecar = draft(&info, &tracks, clock.now());
        let finals = bsp_games::by_id(&GameId::new("the-finals")).expect("a registered game");
        let revive = finals.event("revive").expect("a declared kind");
        let marked = [
            happened(declared("cs2", "one_tap"), 12_000),
            happened(declared("cs2", "kill"), 14_000),
            happened(declared("cs2", "round_win"), 20_000),
            happened(&BOOKMARK, 21_000),
            happened(revive, 22_000),
        ];
        mark(&mut sidecar, &info, &marked, &[]);
        let ids = ["one_tap", "kill", "round_win", "bookmark", "revive"];
        let markers: Vec<ClipMarker> =
            ids.iter().zip(&marked).map(|(id, (_, at))| marker(id, at.as_millis())).collect();
        assert_eq!(sidecar.markers, markers, "one marker per event");
        let ids: Vec<&str> = sidecar.kinds.iter().map(|kind| kind.id.as_str()).collect();
        let listed =
            ["one_tap", "kill", "round_win", "bookmark", "revive", "headshot", "multi_kill"];
        assert_eq!(ids, listed);
        let declared = bsp_model::clip::kinds::declared(cs2_events());
        for kind in sidecar.kinds.iter().filter(|kind| kind.id != "revive") {
            let own = declared.iter().find(|own| own.id == kind.id);
            assert_eq!(Some(kind), own, "the game's own entry");
        }
        let tap = &sidecar.kinds[0];
        assert_eq!(tap.counts_as, ["headshot", "kill"]);
        assert_eq!(sidecar.kinds[6].streak_of.as_deref(), Some("kill"));
        let own = bsp_model::clip::kinds::declared(finals.events);
        let finals_revive = own.iter().find(|kind| kind.id == "revive");
        assert_eq!(Some(&sidecar.kinds[4]), finals_revive, "the event's own definition");
        assert_eq!(sidecar.event_title().as_deref(), Some("2 kills, 1 one-tap"));
        // A game without declarations marks by the bookmark alone.
        let plain = Draft { events: &[], ..info };
        mark(&mut sidecar, &plain, &[happened(&BOOKMARK, 1_000)], &[]);
        let ids: Vec<&str> = sidecar.kinds.iter().map(|kind| kind.id.as_str()).collect();
        assert_eq!((ids, sidecar.event_title().as_deref()), (vec!["bookmark"], Some("Bookmark")));
        // Two add-ons named theirs in the same step; the hotkey's, a second later, has no words.
        let at = |second| Timestamp::from_hns(second * HNS_PER_SEC);
        let set = |second| (Event::new(&BOOKMARK, at(second), EventSource::Hotkey), TimeSpan::ZERO);
        let labels = [(at(1), "Ward down".to_owned()), (at(1), "Baron".to_owned())];
        mark(&mut sidecar, &plain, &[set(1), set(1), set(2)], &labels);
        let label = |own| bsp_model::clip::kinds::label_of(&sidecar.kinds, own);
        let labels: Vec<String> = sidecar.markers.iter().map(label).collect();
        assert_eq!(labels, ["Ward down", "Baron", "Bookmark"]);
    }
}
