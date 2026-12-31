//! What a link plays in each quality: whether the clip does as it lies, else what the exporter is
//! asked for, and what a browser is told of the file (`super`, Whether a file is made).

use backspin_contract::clip::Span;
use backspin_contract::storage::{ComesTo, Plays, Published, Quality};
use bsp_cloud::{CloudCopy, TargetId};
use bsp_ipc::VideoAsk;
use bsp_media::codec::av1::Chroma;
use bsp_media::codec::names::codecs_of;
use bsp_media::{Mp4File, VideoSpec};
use bsp_model::clip::VideoCodec;
use bsp_model::clip::overlay::films::Film;
use bsp_model::clip::{Films, InputOverlay};
use bsp_model::settings::{
    ClipFacts, Limit, Picture, RateCap, RateControl, Recode, RecordingSettings, Template,
    clip_facts,
};
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use bsp_store::library::input::track_of;
use bsp_store::packages::Choices;
use bsp_store::{AppPaths, settings_file};

/// What a smaller copy makes of a clip: the Re-encode menu's own template, in H.264 whatever the
/// user records in, the one codec every browser plays. `None` for the clip as recorded.
pub(super) fn recode_of(quality: Quality) -> Option<Recode> {
    let template = match quality {
        Quality::Original => return None,
        Quality::High => Template::High,
        Quality::Balanced => Template::Balanced,
        Quality::Small => Template::Small,
    };
    let browsers = RecordingSettings { codec: VideoCodec::H264, ..RecordingSettings::default() };
    Some(template.recode(&browsers))
}

/// The clip of `entry` as a copy is planned from it, with the one sound track a link has.
fn facts_of(entry: &ClipEntry) -> ClipFacts {
    clip_facts(&entry.sidecar, entry.sidecar.duration, 1)
}

fn video_of(file: &Mp4File) -> Option<&VideoSpec> {
    file.video_track().and_then(|at| file.track(at))?.spec.as_video()
}

/// Whether the clip of `entry` is already what `recode` would make of it, in a picture every
/// browser plays (8 bits and 4:2:0).
pub(super) fn is_already(entry: &ClipEntry, file: &Mp4File, recode: &Recode) -> bool {
    let Some(video) = video_of(file) else { return false };
    let info = video.config.info();
    info.bit_depth == 8
        && info.chroma == Chroma::Yuv420
        && recode.gains_nothing(video.config.codec(), &facts_of(entry))
}

/// Whether a browser gets all of `file` (module doc, Whether a file is made).
pub(super) fn is_for_browsers(file: &Mp4File) -> bool {
    file.audio_tracks().count() <= 1 && !file.is_fragmented()
}

/// Whether `file` is in a chroma layout browsers play (module doc, 4:4:4).
pub(super) fn has_browser_chroma(file: &Mp4File) -> bool {
    video_of(file)
        .is_none_or(|video| matches!(video.config.info().chroma, Chroma::Yuv420 | Chroma::Mono))
}

/// What the exporter is asked for a copy by `recode`: a preset's values, because a re-encode is
/// for a library clip and refuses 4:4:4, which a copy for a browser gives up.
fn ask_of(recode: &Recode) -> VideoAsk {
    let Recode { codec, rate, lines, fps } = *recode;
    let RateControl::Bitrate(rate) = rate else {
        return VideoAsk::Recode { codec, rate, lines, fps };
    };
    let picture =
        Picture::ALL.into_iter().find(|picture| lines.is_some() && picture.lines() == lines);
    let frame_rate = RateCap::ALL.into_iter().find(|cap| fps.is_some() && cap.fps() == fps);
    VideoAsk::Preset {
        codec,
        limit: Limit::Bitrate(rate),
        picture: picture.unwrap_or(Picture::Source),
        frame_rate: frame_rate.unwrap_or(RateCap::Source),
    }
}

/// What the exporter makes for `quality` of the clip of `entry`; `is_encoded` for an Original whose
/// picture cannot stay as it is (module doc, 4:4:4 and What add-ons draw).
pub(super) fn video_ask(quality: Quality, entry: &ClipEntry, is_encoded: bool) -> VideoAsk {
    match recode_of(quality) {
        Some(recode) => ask_of(&recode),
        None if is_encoded => VideoAsk::Preset {
            codec: VideoCodec::H264,
            limit: Limit::Bitrate(facts_of(entry).bitrate),
            picture: Picture::Source,
            frame_rate: RateCap::Source,
        },
        None => VideoAsk::Keep,
    }
}

/// What a browser has to know of `file`; `None` for one without a picture, or with a stream no
/// browser could be told of.
pub(super) fn shape_of(file: &Mp4File) -> Option<Published> {
    let video = video_of(file)?;
    Some(Published {
        length: Span(file.duration().as_millis()),
        width: video.width,
        height: video.height,
        fps: f64::from(video.frame_rate.num) / f64::from(video.frame_rate.den.max(1)),
        codecs: codecs_of(file)?,
        ..Published::default()
    })
}

/// The films of `look` a link to the clip of `entry` shows.
pub(super) fn films_over<'a>(
    paths: &AppPaths,
    look: &'a InputOverlay,
    entry: &ClipEntry,
) -> impl Iterator<Item = &'a Film> {
    let (choices, _) = Choices::load(paths, false);
    let is_off = move |addon: &str| choices.is_switched_off(addon);
    look.films.shown([TimeSpan::ZERO, entry.sidecar.duration], is_off)
}

/// What public links to the clip of `entry` play, for the add-on `addon` and its `account`.
pub fn plays(paths: &AppPaths, entry: &ClipEntry, (addon, account): (&str, &str)) -> Plays {
    let has_copy = || {
        let copy = CloudCopy::on_addon(&entry.sidecar, addon, &TargetId::new(account)?)?;
        copy.verified.then_some(())
    };
    let settings = settings_file::load(paths).settings;
    let layers = settings.overlay.of_clip(&entry.sidecar);
    let shows = layers.on && layers.layers.values().any(|layer| layer.on);
    let is_drawn = shows && track_of(entry).is_some_and(|track| track.is_file());
    let mut name = String::new();
    if is_drawn {
        // Without the films' titles, which are nobody's to read.
        let films = Films { all: Vec::new(), order: layers.films.order.clone() };
        let drawn = InputOverlay { films, ..layers.clone() };
        name = serde_json::to_string(&drawn).unwrap_or_default();
    }
    let mut films = films_over(paths, layers, entry).peekable();
    if films.peek().is_some() {
        name.push_str(&layers.films.mark(films));
    }
    Plays {
        is_reached: entry.video_path.exists() || has_copy().is_some(),
        comes_to: ComesTo {
            original: comes_to(Quality::Original, entry),
            high: comes_to(Quality::High, entry),
            balanced: comes_to(Quality::Balanced, entry),
            small: comes_to(Quality::Small, entry),
        },
        layers: name,
        ..Plays::default()
    }
}

/// What a link of `quality` to the clip of `entry` plays: "1080p60 · 12 MB".
pub(super) fn comes_to(quality: Quality, entry: &ClipEntry) -> String {
    let facts = facts_of(entry);
    let (size, frame_rate, bytes) = match recode_of(quality) {
        None => (facts.size, facts.frame_rate, entry.size),
        Some(recode) => {
            let made = recode.plan(&facts);
            (made.size, made.frame_rate, made.bytes)
        }
    };
    format!("{}p{} · {bytes}", size.height, frame_rate.rounded())
}
