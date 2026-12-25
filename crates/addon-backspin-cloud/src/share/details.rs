//! What the page of a link shows, as the service takes it ([`body`]): the file it plays
//! ([`Played`], fixed once the link is made) and the clip's words as its sidecar says them now,
//! so a rename or a moment that was removed reaches the page with the next copy of the link.
//! Nothing else of the user or this PC goes along: no path, no account, no kind of clip.

use bsp_media::codec::names::codecs_of;
use bsp_media::{Mp4File, VideoSpec};
use bsp_model::clip::facets::FacetKind;
use bsp_model::clip::kinds;
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use ring::digest;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Quality;

/// The service's own bounds, in characters and moments.
const TITLE: usize = 120;
const WORD: usize = 80;
const MOMENTS: usize = 500;

/// The service's own two words for what a link plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Plays {
    /// The picture as recorded.
    Raw,
    /// A copy in H.264.
    Everywhere,
}

impl Plays {
    pub(super) fn of(quality: Quality) -> Self {
        if quality == Quality::Original { Self::Raw } else { Self::Everywhere }
    }
}

/// The file a link plays and the pictures beside it, by the service's ids.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Played {
    pub(super) object_id: String,
    pub(super) poster_id: Option<String>,
    pub(super) preview_id: Option<String>,
    pub(super) preview_count: u32,
    pub(super) quality: Plays,
    #[serde(flatten)]
    pub(super) shape: Shape,
}

/// What a browser has to know of the file before it loads it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Shape {
    pub(super) length_ms: i64,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) fps: f64,
    pub(super) codecs: String,
}

/// The video of `file`.
pub(super) fn video_of(file: &Mp4File) -> Option<&VideoSpec> {
    file.video_track().and_then(|at| file.track(at))?.spec.as_video()
}

impl Shape {
    /// The shape of `file`; `None` for one without a picture, or with a stream no browser could
    /// be told of.
    pub(super) fn of(file: &Mp4File) -> Option<Self> {
        let video = video_of(file)?;
        Some(Self {
            length_ms: file.duration().as_millis(),
            width: video.width,
            height: video.height,
            fps: f64::from(video.frame_rate.num) / f64::from(video.frame_rate.den.max(1)),
            codecs: codecs_of(file)?,
        })
    }
}

/// `text` without what is around it, cut to `most` characters.
fn cut(text: &str, most: usize) -> String {
    text.trim().chars().take(most).collect()
}

/// The clip's title as the library shows it.
fn title(entry: &ClipEntry) -> String {
    let sidecar = &entry.sidecar;
    let own = sidecar.title.as_deref().map(str::trim).filter(|title| !title.is_empty());
    let title = own.map(str::to_owned).or_else(|| sidecar.event_title());
    cut(&title.unwrap_or_else(|| sidecar.kind.label().to_owned()), TITLE)
}

/// The moments of the clip in time order: the markers the editor lists, so no count of a streak.
fn moments(entry: &ClipEntry, length_ms: i64) -> Vec<Value> {
    let kinds = &entry.sidecar.kinds;
    let mut found: Vec<_> = entry
        .sidecar
        .markers
        .iter()
        .filter(|marker| kinds::is_moment(kinds, &marker.kind))
        .filter(|marker| {
            marker.at >= TimeSpan::ZERO && marker.at <= TimeSpan::from_millis(length_ms)
        })
        .collect();
    found.sort_by_key(|marker| marker.at);
    let moment = |marker: &bsp_model::clip::ClipMarker| {
        json!({
            "atMs": marker.at.as_millis(),
            "name": cut(&kinds::label_of(kinds, marker), WORD),
            "mark": kinds::mark_of(kinds, &marker.kind),
        })
    };
    found.into_iter().take(MOMENTS).map(moment).collect()
}

/// The JSON of a link that plays `played` for the clip of `entry` (module doc). Its words are
/// English, as the page is, so a switch of the language leaves a link's page as it stands.
pub(super) fn body(played: &Played, entry: &ClipEntry) -> Value {
    let facet = |kind| entry.sidecar.facet(kind, &entry.video_path).map(|value| cut(value, WORD));
    let (title, moments) =
        bsp_i18n::in_english(|| (title(entry), moments(entry, played.shape.length_ms)));
    let words = json!({
        "title": title,
        "game": cut(&entry.sidecar.game_name, WORD),
        "map": facet(FacetKind::Map),
        "mode": facet(FacetKind::Mode).or_else(|| facet(FacetKind::Scenario)),
        "moments": moments,
    });
    let mut body = json!(played);
    if let (Some(body), Value::Object(words)) = (body.as_object_mut(), words) {
        body.extend(words);
    }
    body
}

/// A name for `body`, to tell whether the service has it already.
pub(super) fn digest_of(body: &Value) -> String {
    use std::fmt::Write as _;
    let hash = digest::digest(&digest::SHA256, body.to_string().as_bytes());
    hash.as_ref().iter().take(16).fold(String::new(), |mut name, byte| {
        let _written = write!(name, "{byte:02x}");
        name
    })
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::Sidecar;
    use bsp_model::units::ByteSize;

    use super::*;

    fn entry(sidecar: Value) -> ClipEntry {
        let sidecar: Sidecar = serde_json::from_value(sidecar).unwrap();
        ClipEntry {
            id: sidecar.id,
            video_path: "C:/Clips/Test Game/a secret name.mp4".into(),
            sidecar_path: "C:/Clips/Test Game/a secret name.json".into(),
            size: ByteSize::from_bytes(9),
            modified: sidecar.created,
            sidecar,
        }
    }

    fn a_clip() -> Value {
        let marker = |kind: &str, tenths: i64| {
            json!({ "at": tenths * 1_000_000, "kind": kind, "value": 2, "source": "game_api",
                "confidence": 100 })
        };
        json!({ "version": 7, "id": "7", "game": "test", "game_name": "Test Game", "kind": "auto",
            "created": 1, "duration": 90_000_000, "tags": ["private"], "title": " An ace ",
            "video": { "codec": "av1", "width": 1, "height": 1,
                "frame_rate": { "num": 60, "den": 1 }, "bitrate": 1 },
            "kinds": [
                { "id": "kill", "one": "Kill", "many": "kills", "title": "kill", "mark": "diamond",
                  "weight": 9 },
                { "id": "multi", "one": "Multi-kill", "many": "multi-kills", "title": "kill",
                  "mark": "trophy", "weight": 9, "streak_of": "kill" }],
            "markers": [marker("kill", 50), marker("kill", 12), marker("multi", 50),
                marker("kill", 99)],
            "facets": [{ "kind": "map", "value": "Nuke" }, { "kind": "scenario", "value": "Run" }] })
    }

    fn played() -> Played {
        Played {
            object_id: "o".to_owned(),
            poster_id: None,
            preview_id: Some("p".to_owned()),
            preview_count: 20,
            quality: Plays::Raw,
            shape: Shape {
                length_ms: 9000,
                width: 2560,
                height: 1440,
                fps: 120.0,
                codecs: "av01.0.13M.08, mp4a.40.2".to_owned(),
            },
        }
    }

    /// The whole of what leaves this PC for a link, as the contract names it.
    #[test]
    fn a_link_tells_the_clips_words_its_file_and_nothing_else() {
        let body = body(&played(), &entry(a_clip()));
        let wanted = json!({ "objectId": "o", "posterId": null, "previewId": "p",
            "previewCount": 20, "quality": "raw", "title": "An ace", "game": "Test Game",
            "map": "Nuke", "mode": "Run", "lengthMs": 9000, "width": 2560, "height": 1440,
            "fps": 120.0, "codecs": "av01.0.13M.08, mp4a.40.2",
            "moments": [{ "atMs": 1200, "name": "Kill", "mark": "diamond" },
                        { "atMs": 5000, "name": "Kill", "mark": "diamond" }] });
        assert_eq!(body, wanted);
    }

    /// The menu beside "Share link" names what each quality makes of this clip: 9 s at 1440p120.
    #[test]
    fn each_quality_says_the_picture_and_the_size_of_its_file() {
        let mut clip = a_clip();
        clip["video"] = json!({ "codec": "av1", "width": 2560, "height": 1440,
            "frame_rate": { "num": 120, "den": 1 }, "bitrate": 60_000_000 });
        let entry = entry(clip);
        let said = Quality::ALL.map(|quality| quality.detail(&entry).replace('\u{a0}', " "));
        assert_eq!(
            said,
            ["1440p120 · 9 B", "1440p120 · 45 MB", "1080p60 · 18 MB", "1080p60 · 9 MB"]
        );
    }

    #[test]
    fn words_past_the_services_bounds_are_cut_and_a_rename_is_another_digest() {
        let mut clip = a_clip();
        let before = digest_of(&body(&played(), &entry(clip.clone())));
        assert_eq!(before, digest_of(&body(&played(), &entry(clip.clone()))));
        clip["title"] = json!("ä".repeat(200));
        clip["game_name"] = json!("G".repeat(200));
        let long = body(&played(), &entry(clip));
        assert_eq!(long["title"].as_str().map(|title| title.chars().count()), Some(120));
        assert_eq!(long["game"].as_str().map(str::len), Some(80));
        assert_ne!(before, digest_of(&long));
    }
}
