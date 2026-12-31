//! New clips: the job for the worker, then the sidecar and the picture beside the video it wrote.
//!
//! **A video from parts** ([`compose`]) belongs to the game it is given, else to its first
//! part's. Its title is the add-on's. The moments inside the parts come with them, each at its
//! place in the new video, with the words their own clips have for them. What the clips say about
//! one match (its facts, its rounds) and what add-ons know about them stay behind, but for the
//! facets all of them share: the new video is of no single match, and it began at no one time. Tags,
//! collections and a favourite's star are the user's and are not copied.
//!
//! **The cover** is the first part and, when the add-on says so, the picture the library shows.
//! That picture carries the stamp of the new clip as the app would write it
//! ([`picture`]), so nothing makes another one from the video.
//!
//! **A copy with other sound** ([`copied`]) is its clip again: the same moments, facts,
//! tags, films and mouse and key track, under a new id and title.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use backspin_contract::clip::{ClipId, Span};
use backspin_contract::op::{Compose, Cover, FaultKind, Track};
use bsp_ipc::{Asked, MEDIA_WHOLE, MediaNotice};
use bsp_model::clip::{AudioTrackInfo, ClipKind, ClipMarker, MarkerKind, SIDECAR_VERSION, Sidecar};
use bsp_model::game::GameId;
use bsp_model::ids;
use bsp_model::media_job::{ComposeCover, ComposeJob, ComposePart, MediaJob, MediaMade};
use bsp_model::time::TimeSpan;
use bsp_store::library::picture::{self, Stamp};
use bsp_store::library::{ClipEntry, ClipName, films, input, write_new};

use crate::pictures;
use crate::worker;
use crate::{Result, Scratch, Studio, Work, failed, fault, is_of};

/// What the worker writes every sound track as.
const SOUND: (u32, u8) = (48_000, 2);

/// No cover is wider: the widest video the encoders write.
const WIDEST: u32 = 4_096;

pub(crate) fn time(span: Span) -> TimeSpan {
    TimeSpan::from_millis(span.0)
}

/// `source` as the start of a new clip made from it: nothing that is said about its file.
fn anew(source: &Sidecar, title: &str, id: ids::ClipId, studio: &Studio) -> Sidecar {
    let title = title.trim();
    Sidecar {
        version: source.version.max(SIDECAR_VERSION),
        id,
        kind: ClipKind::Export,
        created: studio.clock.wall_now(),
        title: (!title.is_empty()).then(|| title.to_owned()),
        favourite: false,
        trim: None,
        labels: Vec::new(),
        source_clip: Some(source.id),
        copies: Vec::new(),
        brought_back: false,
        moved_from: Vec::new(),
        ..source.clone()
    }
}

/// `sidecar` with what the worker wrote.
fn measured(sidecar: &mut Sidecar, made: &MediaMade) {
    sidecar.duration = made.duration;
    sidecar.video = made.video;
    let info = |kind| AudioTrackInfo { kind, sample_rate: SOUND.0, channels: SOUND.1 };
    sidecar.audio = made.tracks.iter().map(|kind| info(*kind)).collect();
}

/// The moments of the parts of `clips` at their places in the new video.
fn moments(clips: &[ClipEntry], made: &MediaMade) -> Vec<ClipMarker> {
    let mut markers = Vec::new();
    for (clip, part) in clips.iter().zip(&made.parts) {
        let Some(part) = part else { continue };
        let inside = |marker: &&ClipMarker| part.from <= marker.at && marker.at < part.to;
        markers.extend(
            clip.sidecar
                .markers
                .iter()
                .filter(inside)
                .map(|marker| ClipMarker { at: marker.at - part.from + part.at, ..marker.clone() }),
        );
    }
    markers.sort_by_key(|marker| marker.at);
    markers
}

/// How the clips describe the kinds of their moments; the first word for a kind holds.
fn kinds(clips: &[ClipEntry]) -> Vec<MarkerKind> {
    let mut known: Vec<MarkerKind> = Vec::new();
    for kind in clips.iter().flat_map(|clip| &clip.sidecar.kinds) {
        if known.iter().all(|own| own.id != kind.id) {
            known.push(kind.clone());
        }
    }
    known
}

/// Makes the video `compose` asks for; its id (module doc).
pub(crate) fn compose(studio: &Studio, compose: &Compose, work: Work<'_>) -> Result<ClipId> {
    let clips: Vec<ClipEntry> =
        compose.parts.iter().map(|part| studio.library.clip(part.clip)).collect::<Result<_>>()?;
    let Some(first) = clips.first() else {
        return Err(fault(FaultKind::Failed, "A video needs a part"));
    };
    let id = ids::ClipId::new(&*studio.clock);
    let mut sidecar = Sidecar {
        began: None,
        tags: Vec::new(),
        overlay: None,
        interrupted: None,
        input_removed: false,
        collections: Vec::new(),
        rounds: Vec::new(),
        matches: Vec::new(),
        ext: BTreeMap::new(),
        markers: Vec::new(),
        ..anew(&first.sidecar, &compose.title, id, studio)
    };
    sidecar.facets.retain(|facet| clips.iter().all(|clip| clip.sidecar.facets.contains(facet)));
    if !compose.game.is_empty() && compose.game != sidecar.game.as_str() {
        sidecar.game = GameId::new(&compose.game);
        let known = clips.iter().find(|clip| clip.sidecar.game == sidecar.game);
        sidecar.game_name =
            known.map_or_else(|| compose.game.clone(), |clip| clip.sidecar.game_name.clone());
    }
    let cover = compose.cover.as_ref().map(|cover| cover_file(studio, cover, work)).transpose()?;
    let name = studio.library.place(&sidecar);
    let name = name.map_err(|error| failed("The new clip has no place", &error))?;
    let destination = name.video();
    let part = |(clip, part): (&ClipEntry, &backspin_contract::op::Part)| ComposePart {
        video: clip.video_path.clone(),
        from: time(part.from),
        to: time(part.to),
    };
    let kind = |track: &Track| crate::sound::kind(*track).ok_or_else(crate::sound::no_track);
    let tracks = compose.tracks.as_ref();
    let tracks = tracks.map(|kept| kept.iter().map(kind).collect::<Result<_>>()).transpose()?;
    let job = MediaJob::Compose(ComposeJob {
        destination: destination.to_owned(),
        parts: clips.iter().zip(&compose.parts).map(part).collect(),
        cover: cover.as_ref().zip(compose.cover.as_ref()).map(|((_, file), cover)| ComposeCover {
            picture: file.0.clone(),
            length: time(cover.length),
        }),
        tracks,
        fade_out: time(compose.fade_out),
    });
    let made = media(studio, (job, Some(&name)), &clips, work)?;
    measured(&mut sidecar, &made);
    sidecar.kinds = kinds(&clips);
    sidecar.keep_markers(moments(&clips, &made));
    let shown = compose.cover.as_ref().is_some_and(|cover| cover.is_clip_picture);
    let shown = cover.filter(|_| shown).map(|(bytes, _)| bytes);
    add(studio, &sidecar, (destination, &made), shown.as_deref(), None)
}

/// The cover's picture: its bytes, and a file of them for the worker.
fn cover_file(studio: &Studio, cover: &Cover, work: Work<'_>) -> Result<(Vec<u8>, Scratch)> {
    let bytes = pictures::bytes(studio, (&cover.picture, WIDEST), work)?;
    let bytes = bytes.ok_or_else(|| fault(FaultKind::Missing, "The cover is not there"))?;
    let file = studio.scratch(work.addon, "cover")?;
    std::fs::write(&file.0, &bytes).map_err(|error| failed("The cover", &error))?;
    Ok((bytes, file))
}

/// Has the copy of `clip` made that `job` writes to the path it is given; its id (module doc).
pub(crate) fn copied(
    studio: &Studio,
    clip: &ClipEntry,
    title: &str,
    job: impl FnOnce(&Path) -> MediaJob,
    work: Work<'_>,
) -> Result<ClipId> {
    let id = ids::ClipId::new(&*studio.clock);
    let mut sidecar = anew(&clip.sidecar, title, id, studio);
    let name = studio.library.place(&sidecar);
    let name = name.map_err(|error| failed("The new clip has no place", &error))?;
    let destination = name.video();
    let of = std::slice::from_ref(clip);
    let made = media(studio, (job(destination), Some(&name)), of, work)?;
    measured(&mut sidecar, &made);
    let mut track = input::Source::of(studio.library.catalogue(), clip.id, &clip.video_path);
    let copy = copied_track(&mut track, destination).unwrap_or_else(|error| {
        tracing::warn!("studio: a copy has no input track: {error}");
        None
    });
    let from = (clip.id, clip.video_path.as_path());
    let films = films::give(&studio.library.catalogue(), from, (sidecar.films(), destination));
    let films = films.unwrap_or_else(|error| {
        tracing::warn!("studio: a copy has none of its clip's films: {error}");
        films::Given::default()
    });
    let id = add(studio, &sidecar, (destination, &made), None, Some((&mut track, copy)))?;
    films.stay();
    Ok(id)
}

/// A copy of the input track `track` for a clip's copy at `destination`; `None` when it has none.
fn copied_track(track: &mut input::Source, destination: &Path) -> io::Result<Option<input::Part>> {
    let Some(mut track) = track.track()? else { return Ok(None) };
    let part = input::Part::new(destination)?;
    io::copy(&mut track, &mut part.file())?;
    Ok(Some(part))
}

/// Runs `job` of `clips` in the worker, which holds the name of the clip it writes. What it made of
/// another clip goes.
pub(crate) fn media(
    studio: &Studio,
    (job, name): (MediaJob, Option<&ClipName>),
    clips: &[ClipEntry],
    work: Work<'_>,
) -> Result<MediaMade> {
    let job = (Asked::Media(job), name);
    let made = worker::run(&*studio.program, job, work.cancel, &mut |notice| match notice {
        MediaNotice::Progress(done) => {
            #[expect(clippy::cast_precision_loss, reason = "a part of a thousand")]
            (work.told)(done.min(MEDIA_WHOLE) as f32 / MEDIA_WHOLE as f32);
            None
        }
        MediaNotice::Made(made) => Some(Ok(made)),
        MediaNotice::Failed { reason, detail } => Some(Err((reason, detail))),
    })?;
    is_of(clips).inspect_err(|_| drop(name.map(|name| Scratch(name.video().to_path_buf()))))?;
    Ok(made)
}

/// Puts the new clip into the library: `shown` as its picture, then the sidecar, with which it
/// is a clip. A video that gets none goes, with what lies beside it.
fn add(
    studio: &Studio,
    sidecar: &Sidecar,
    (video, made): (&Path, &MediaMade),
    shown: Option<&[u8]>,
    track: Option<(&mut input::Source, Option<input::Part>)>,
) -> Result<ClipId> {
    if let Some(shown) = shown {
        let stamp = Stamp { moment: picture::moment(sidecar), video_bytes: made.bytes.as_bytes() };
        let written = picture::decode(shown, picture::PICTURE_WIDTH)
            .and_then(|own| picture::encode(own.width, own.height, &own.pixels, stamp))
            .and_then(|jpeg| picture::write_first(video, &jpeg));
        if let Err(error) = written {
            // The app then makes one from the video, which starts with the same picture.
            tracing::warn!("studio: the cover is not the clip's picture: {error}");
        }
    }
    let written = match track {
        Some(track) => input::write_new_with(sidecar, video, track),
        None => write_new(&studio.library.catalogue(), sidecar, video),
    };
    match written {
        Ok(entry) => {
            let id = ClipId(entry.id.as_u128());
            studio.library.added(entry);
            Ok(id)
        }
        Err(error) => {
            drop([Scratch(video.to_path_buf()), Scratch(picture::picture_path(video))]);
            Err(failed("The new clip did not get into the library", &error))
        }
    }
}
