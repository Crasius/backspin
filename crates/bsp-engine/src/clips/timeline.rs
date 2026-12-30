//! The tracks of a session and the common pts timeline of each file (PL-04; crate doc, Time).
//!
//! - **Specs.** The video thread publishes the video spec once it has the sequence header; the
//!   audio encoder thread publishes one spec per track when it creates its encoders. A clip or a
//!   recording takes them as they stand ([`SessionSpecs::tracks`]); a track without a spec yet
//!   is left out.
//! - **One audio spec per kind**. A parked replay buffer starts its
//!   audio anew at every resume (`control::live`, Park and resume), and each start publishes its
//!   specs again, so [`SessionSpecs::add_audio`] replaces the spec of the same
//!   `AudioTrackKind`: appended, a run's clips would carry a track per resume and a recording
//!   refuses more than three audio tracks (`bsp_media::write`). A track that fails to reopen
//!   publishes nothing and keeps its old spec, which the older stretches' packets need. A spec
//!   that differs from the kept one of its kind ([`AudioPublished::Differs`]) begins a
//!   generation, as another video header does (`crate::audio`, Specs): the ring is cleared
//!   before the spec is replaced ([`SessionSpecs::publish_audio`]).
//! - **Timeline.** A file's origin is its first video keyframe. QPC time becomes track ticks only
//!   here, through `TrackSpec::ticks_between`: the first packet of a track at the rounded ticks
//!   from the origin, every later one at the first's ticks plus the rounded ticks from the first
//!   packet. Rounding each packet against the origin could make a contiguous AAC track jitter
//!   between 1023 and 1025 ticks per packet; anchored on the first packet it stays at 1024, and
//!   video at whole frame durations.
//! - A packet whose pts does not rise above its track's last is dropped (writers require rising
//!   pts; the ring already drops out-of-order packets, so this does not happen in practice).
//! - **Samples** ([`clip_samples`]). A clip's samples are known before a byte of them is read:
//!   their sizes and timing from the snapshot's packet records (the ring holds each packet as the
//!   sample it becomes, `crate::ring`, Packet bytes), so the clip writer lays out its `moov` first
//!   and reads the bytes in file order (`clips::disk`).

use std::sync::{Mutex, PoisonError};

use bsp_audio::AAC_FRAME;
use bsp_media::{SampleMeta, TrackSpec};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::Timestamp;
use bsp_ring::{FrameKind, PacketKind, Snapshot, SnapshotPacket};

/// The specs the session's encoders published (module doc).
#[derive(Debug, Default)]
pub(crate) struct SessionSpecs {
    video: Mutex<Option<TrackSpec>>,
    audio: Mutex<Vec<TrackSpec>>,
}

/// How a published audio spec stood to the kept one of its kind ([`SessionSpecs::add_audio`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AudioPublished {
    /// The session's first spec of its kind.
    First,
    /// The kept one again.
    Same,
    /// Another one than the kept one, which it replaced: a generation begins.
    Differs,
}

/// The tracks of one file: video first, then the audio tracks in [`AudioTrackKind::ALL`] order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tracks {
    pub(crate) video: TrackSpec,
    pub(crate) audio: Vec<TrackSpec>,
}

impl SessionSpecs {
    pub(crate) fn set_video(&self, spec: TrackSpec) {
        *self.video.lock().unwrap_or_else(PoisonError::into_inner) = Some(spec);
    }

    /// Publishes an audio track's spec from the audio encoder thread (module doc, One audio spec
    /// per kind). One that differs from the kept spec of its kind begins a generation:
    /// `start_over` clears the ring with the session's video spec first, and the spec is replaced
    /// after it. A clip between the two steps finds the old spec over no packet of the kind,
    /// since the thread that publishes the spec encodes the track's packets only after it; the
    /// other order would let a clip pair the new spec with the old packets. Without a video spec
    /// there is no clip and nothing to clear.
    pub(crate) fn publish_audio(
        &self,
        spec: TrackSpec,
        start_over: impl FnOnce(&Self, TrackSpec),
    ) -> AudioPublished {
        if self.differs(&spec)
            && let Some(tracks) = self.tracks()
        {
            start_over(self, tracks.video);
        }
        self.add_audio(spec)
    }

    /// Whether `spec` differs from the kept spec of its kind.
    fn differs(&self, spec: &TrackSpec) -> bool {
        let kind = spec.as_audio().map(|a| a.kind);
        let audio = self.audio.lock().unwrap_or_else(PoisonError::into_inner);
        audio.iter().any(|kept| kept.as_audio().map(|a| a.kind) == kind && kept != spec)
    }

    /// Publishes an audio track's spec in place of the kept one of its kind (module doc, One
    /// audio spec per kind) and says how it stood to that one. Private: only
    /// [`Self::publish_audio`] replaces a spec, so no caller can replace one before the ring is
    /// cleared.
    fn add_audio(&self, spec: TrackSpec) -> AudioPublished {
        let kind = spec.as_audio().map(|a| a.kind);
        let mut audio = self.audio.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = audio.iter_mut().find(|s| s.as_audio().map(|a| a.kind) == kind);
        let published = match kept {
            Some(kept) if *kept == spec => AudioPublished::Same,
            Some(kept) => {
                *kept = spec;
                AudioPublished::Differs
            }
            None => {
                audio.push(spec);
                AudioPublished::First
            }
        };
        audio.sort_by_key(|s| s.as_audio().map(|a| track_order(a.kind)));
        published
    }

    /// The tracks as they stand; `None` before the video spec.
    pub(crate) fn tracks(&self) -> Option<Tracks> {
        let video = self.video.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
        let audio = self.audio.lock().unwrap_or_else(PoisonError::into_inner).clone();
        Some(Tracks { video, audio })
    }
}

impl Tracks {
    /// The file's track index of an audio track kind.
    pub(crate) fn audio_index(&self, kind: AudioTrackKind) -> Option<usize> {
        let at = self.audio.iter().position(|s| s.as_audio().is_some_and(|a| a.kind == kind))?;
        Some(at + 1)
    }

    /// The kinds of the sound tracks.
    pub(crate) fn audio_kinds(&self) -> impl Iterator<Item = AudioTrackKind> {
        self.audio.iter().filter_map(|spec| spec.as_audio().map(|audio| audio.kind))
    }

    /// Every spec in file order.
    pub(crate) fn all(&self) -> Vec<TrackSpec> {
        std::iter::once(&self.video).chain(&self.audio).cloned().collect()
    }
}

fn track_order(kind: AudioTrackKind) -> usize {
    AudioTrackKind::ALL.iter().position(|k| *k == kind).unwrap_or(usize::MAX)
}

/// One track's pts on a file's timeline (module doc).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TrackTimeline {
    origin: Timestamp,
    anchor: Option<(Timestamp, i64)>,
    last: Option<i64>,
}

impl TrackTimeline {
    pub(crate) fn new(origin: Timestamp) -> Self {
        Self { origin, anchor: None, last: None }
    }

    /// The pts of the packet at `at`; `None` when it does not rise or is out of range.
    pub(crate) fn pts(&mut self, spec: &TrackSpec, at: Timestamp) -> Option<i64> {
        let pts = match self.anchor {
            None => {
                let ticks = spec.ticks_between(self.origin, at).ok()?;
                self.anchor = Some((at, ticks));
                ticks
            }
            Some((first, ticks)) => ticks.checked_add(spec.ticks_between(first, at).ok()?)?,
        };
        if self.last.is_some_and(|last| pts <= last) {
            return None;
        }
        self.last = Some(pts);
        Some(pts)
    }
}

/// The duration of one sample of `spec`: a frame or an AAC packet. The writers take the pts gaps
/// and keep this only for the last sample.
pub(crate) fn sample_duration(spec: &TrackSpec) -> u32 {
    spec.as_video().map_or(AAC_FRAME, bsp_media::VideoSpec::frame_duration)
}

/// The samples of a clip per track of its file, in file order (module doc, Samples).
#[derive(Debug, Default)]
pub(crate) struct ClipSamples {
    /// Each sample's size and timing.
    pub(crate) metas: Vec<Vec<SampleMeta>>,
    /// The snapshot packet each sample's bytes come from, at the same places.
    pub(crate) packets: Vec<Vec<SnapshotPacket>>,
}

/// The samples of `snapshot` per track of `tracks` (file order), on the timeline whose origin is
/// the snapshot's first keyframe.
pub(crate) fn clip_samples(snapshot: &Snapshot, tracks: &Tracks) -> ClipSamples {
    let specs: Vec<&TrackSpec> = std::iter::once(&tracks.video).chain(&tracks.audio).collect();
    let mut timelines = vec![TrackTimeline::new(snapshot.start()); specs.len()];
    let mut samples = ClipSamples {
        metas: vec![Vec::new(); specs.len()],
        packets: vec![Vec::new(); specs.len()],
    };
    for packet in snapshot {
        let (index, keyframe) = match packet.kind {
            PacketKind::Video(kind) => (Some(0), kind == FrameKind::Key),
            PacketKind::Audio(track) => (tracks.audio_index(track), true),
        };
        let Some(index) = index else { continue };
        let (Some(spec), Some(timeline)) = (specs.get(index), timelines.get_mut(index)) else {
            continue;
        };
        let Some(pts) = timeline.pts(spec, packet.pts) else { continue };
        let meta = SampleMeta { size: packet.len, pts, duration: sample_duration(spec), keyframe };
        if let (Some(metas), Some(packets)) =
            (samples.metas.get_mut(index), samples.packets.get_mut(index))
        {
            metas.push(meta);
            packets.push(packet);
        }
    }
    samples
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
pub(crate) mod tests;
