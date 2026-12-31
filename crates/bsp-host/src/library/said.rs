//! A clip as the contract says it, from the sidecar beside its video.

use std::sync::Arc;

use backspin_contract::Blob;
use backspin_contract::clip::{
    Clip, ClipId, Described, Moment, MomentKind, Origin, SessionWords, Span, Time,
};
use backspin_contract::op::Track;
use backspin_contract::view::Icon;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bsp_model::clip::words::facet as said;
use bsp_model::clip::{AudioTrackKind, ClipKind, FacetKind, Sidecar, kinds};
use bsp_store::library::ClipEntry;

use super::Held;
use crate::collections;

/// The names of what a game says of a session ([`Clip::session`]).
const fn session_name(kind: FacetKind) -> &'static str {
    match kind {
        FacetKind::Mode => "mode",
        FacetKind::Map => "map",
        FacetKind::Scenario => "scenario",
    }
}

/// What the file of a clip describes its moments and its session by.
pub(super) fn described(own: &Sidecar) -> Described {
    let kinds = own.kinds.iter().map(|kind| MomentKind {
        id: kind.id.clone(),
        one: kind.one().to_owned(),
        many: kind.many().to_owned(),
        is_sum: kind.is_streak(),
    });
    let session = own.facets.iter().filter_map(|facet| {
        let words = said(facet.kind, &facet.value);
        (words != facet.value).then(|| SessionWords {
            name: session_name(facet.kind).to_owned(),
            value: facet.value.clone(),
            words: words.to_owned(),
        })
    });
    Described { kinds: kinds.collect(), session: session.collect() }
}

pub(super) fn held(entry: &ClipEntry, is_here: bool, described: Arc<Described>) -> Held {
    Held::known_by(Held {
        clip: clip_of(entry, is_here),
        video: entry.video_path.clone(),
        has_input: !entry.sidecar.input_removed,
        described,
        version: 0,
    })
}

/// The clip as the contract says it, in the words of the language in use.
pub(crate) fn clip_of(entry: &ClipEntry, is_here: bool) -> Clip {
    let own = &entry.sidecar;
    let moments = own.markers.iter().map(|marker| {
        let kind = kinds::find(&own.kinds, &marker.kind);
        let counted = kind.into_iter().flat_map(|kind| kinds::counted_for(&own.kinds, kind));
        let counts_as = counted.map(|kind| &kind.id).filter(|id| **id != marker.kind);
        let is_streak = kind.is_some_and(kinds::MarkerKind::is_streak);
        Moment {
            kind: marker.kind.clone(),
            counts_as: counts_as.cloned().collect(),
            count: if is_streak { marker.value } else { 0 },
            label: kinds::label_of(&own.kinds, marker),
            at: Span(marker.at.as_millis()),
            weight: kind.map_or(0, |kind| kind.weight),
            icon: Some(Icon(kinds::mark_of(&own.kinds, &marker.kind).icon_name().into())),
            ..Moment::default()
        }
    });
    let facts = own.ext.iter().filter_map(|(name, fact)| {
        let bytes = BASE64.decode(fact).ok()?;
        Some((name.clone(), Blob(bytes)))
    });
    let length = own.duration.as_millis();
    let created = own.created.as_unix_millis();
    let created = match (own.kind, own.began) {
        // An export is dated by when it was made, as in the library.
        (ClipKind::Export, _) | (ClipKind::Recording, None) => created,
        (_, Some(began)) => began.as_unix_millis(),
        // Before the recorder kept that, it wrote down when it saved such a clip, which is its end.
        (ClipKind::Manual | ClipKind::Auto, None) => created - length,
    };
    // An older clip says it in its moments and its file's name.
    let session = FacetKind::ALL.into_iter().filter_map(|kind| {
        let value = own.facet(kind, &entry.video_path)?;
        Some((session_name(kind).to_owned(), value.to_owned()))
    });
    let tracks = own.audio.iter().map(|track| match track.kind {
        AudioTrackKind::Game => Track::Game,
        AudioTrackKind::System => Track::Others,
        AudioTrackKind::Microphone => Track::Microphone,
    });
    Clip {
        id: ClipId(entry.id.as_u128()),
        game: own.game.as_str().to_owned(),
        game_name: own.game_name.clone(),
        title: own.shown_title(),
        created: Time(created),
        length: Span(length),
        origin: match own.kind {
            ClipKind::Manual => Origin::Hotkey,
            ClipKind::Auto => Origin::Auto,
            ClipKind::Recording => Origin::Recording,
            ClipKind::Export => Origin::Export,
        },
        favourite: own.favourite,
        bytes: entry.size.as_bytes(),
        is_here,
        tracks: tracks.collect(),
        has_copy: own.standing_copy().is_some(),
        session: session.collect(),
        tags: own.tags.clone(),
        moments: moments.collect(),
        facts: facts.chain(collections::filed(&own.collections)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bsp_model::time::WallTime;
    use bsp_model::units::ByteSize;
    use bsp_store::library::ClipFiles;

    use super::*;

    /// Regression: a clip whose end was cut off began, by its length, as much later as was gone, and
    /// one cut out of a recording began just before that was done.
    #[test]
    fn a_clip_began_when_its_first_picture_was_taken_where_its_file_says_so() {
        let json = include_str!("../../tests/clip.json");
        let own: Sidecar = serde_json::from_str(json).unwrap();
        let (saved, length) = (own.created.as_unix_millis(), own.duration.as_millis());
        let first = saved - 60_000;
        let began = Some(WallTime::from_unix_millis(first));
        for (kind, began, created) in [
            (ClipKind::Auto, began, first),
            (ClipKind::Manual, began, first),
            (ClipKind::Recording, began, first),
            (ClipKind::Export, began, saved),
            (ClipKind::Auto, None, saved - length),
            (ClipKind::Manual, None, saved - length),
            (ClipKind::Recording, None, saved),
        ] {
            let entry = ClipEntry {
                id: own.id,
                sidecar: Sidecar { kind, began, ..own.clone() },
                video_path: PathBuf::from("1.mp4"),
                sidecar_path: PathBuf::from("1.json"),
                size: ByteSize::from_bytes(1),
                modified: WallTime::default(),
                files: ClipFiles::default(),
            };
            assert_eq!(clip_of(&entry, true).created, Time(created), "{kind:?} {began:?}");
        }
    }
}
