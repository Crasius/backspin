//! The replay ring of a session, shared by its two writers and the control thread, and the
//! routes that take each encoded packet into it and into a running recording's feed.
//!
//! - **Concurrency.** The ring needs `&mut` for every push, and two threads write it: the video
//!   thread (video) and the audio encoder thread (audio). It sits in one `Mutex`, held for one
//!   push (the copy into the arena, its record and any eviction) or one clip's read (its tracks and
//!   two references per block of its window, no packet). PL-01 allows a lock held for a copy. A
//!   single-writer hand-over would add a queue of packet bytes in front of the ring, a second copy
//!   of every packet; a ring per writer would split the index a clip must merge. A push under the
//!   lock allocates nothing
//!   (`encoder_drain_and_audio_packets_into_the_ring_and_the_feed_allocate_nothing`).
//! - **Poisoning.** A panic while the lock is held aborts the process in release builds
//!   (`panic = "abort"`), so a poisoned lock is only seen in tests and is taken over as is.
//! - **Storage** ([`spill`]). The ring keeps its packets in RAM, or in SSD mode its
//!   closed blocks in a file on the SSD, written by a spill thread the session starts and joins.
//!   Neither mode does file I/O under the lock: a push hands a closed block over with a
//!   non-blocking send and takes finished writes with a non-blocking receive.
//! - **Packet bytes.** A video packet goes into the ring and into a recording's feed as the MP4
//!   sample it becomes (`bsp_media::codec::sample_of`): AV1 without its leading temporal
//!   delimiters, HEVC and H.264 with a length before each NAL unit and without the parameter
//!   sets, which live in the track's sample entry. So a clip knows every sample's size before
//!   it reads one (`clips::disk`).
//! - **Routes.** [`VideoRoute`] and [`AudioRoute`] push each packet into the ring and, while a
//!   recording runs, append it to the recording's feed. A recording's start and end, a cut and a
//!   new format each take effect at their boundary in the order of submission ([`order`]): a feed
//!   gets every packet of what was submitted between its start and its end and no other, and a
//!   clip is cut once everything submitted before it is in the ring. A video feed starts at the
//!   first keyframe after its boundary (the encoder forces one); a feed that overflows is dropped,
//!   which ends the recording (`recording::feed`). A packet's way allocates nothing (RS-ENG-02,
//!   tests below).
//! - **Generations.** An MP4 track takes one sequence header (one AV1 sample entry; a second
//!   one is a second `stsd` entry few players read), so a file holds one video format. When the
//!   encoder reopens with another sequence header (a larger output, `frame::pacing`, Output
//!   size; a rebuilt device that encodes differently), its first keyframe begins a generation:
//!   the ring starts over and the session's video spec becomes the new one, both under the
//!   ring's lock ([`SharedRing::start_over`]: the ring is cleared, keeping its blocks and its
//!   file). A clip reads its tracks and its packets under the
//!   same lock ([`Hold::cut`]), so it never pairs one generation's spec with the other's
//!   packets. A clip over the change is cut at it: it starts at the new generation's first
//!   keyframe, and the replay buffer before the change is gone. A clip that was asked for before
//!   and still waits for its last moment ([`Hold`]) is cut from the old generation as that ends,
//!   when everything of it is in the ring. The encoder takes a larger size
//!   only while no recording runs, so a recording's feed sees no generation then; one installed
//!   after the size was taken waits for the new generation's keyframe
//!   ([`VideoRoute::expect_generation`]), and one that already holds frames when a generation
//!   begins anyway (after a rebuild) is cut (`recording::feed::Cut::FormatChanged`): its file ends
//!   at its last frame.

pub(crate) mod order;
mod route;
pub(crate) mod spill;

pub(crate) use route::{AudioRoute, VideoRoute};

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use bsp_media::TrackSpec;
use bsp_media::codec::FrameSample;
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::ByteSize;
use bsp_ring::{CutGap, FrameKind, ReplayRing, Snapshot};

use crate::clips::timeline::{SessionSpecs, Tracks};
use crate::stats::OuterStats;

/// What a clip found missing in the ring ([`Hold::cut`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipGap {
    /// No encoder published its video spec yet.
    NoVideo,
    /// The ring holds nothing of the clip's span, or no stretch of it serves the clip's anchor
    /// (`bsp_ring`, Stretches).
    Nothing,
    /// The buffer's drive has fallen behind, and the clip would take the RAM the buffer needs
    /// (`spill`, A drive that falls behind).
    DriveBehind,
    /// Its moment was given up while the drive had fallen behind (`bsp_ring`'s `spill`, The limit).
    Lost,
}

/// A clip's tracks and packets, or what the ring lacks of it.
type Clip = Result<(Tracks, Snapshot), ClipGap>;

/// A clip's window: its start, its end and the moment it must show ([`clip_of`]).
type Window = (Timestamp, Timestamp, Timestamp);

/// What the end of a generation cuts of a clip that waits ([`Hold`]).
type Early = Mutex<Option<Clip>>;

/// A clip's window in the ring from when it was asked for until it is cut (module doc,
/// Generations). The ring stays that long, also when its session ends.
pub(crate) struct Hold {
    window: Window,
    ring: Arc<SharedRing>,
    specs: Arc<SessionSpecs>,
    /// Cut before its time, because its generation ended.
    cut: Arc<Early>,
}

impl Hold {
    /// The clip of the window from the generation it was asked for in.
    pub(crate) fn cut(self) -> Clip {
        // Under the ring's lock, as the end of a generation cuts it.
        let mut ring = self.ring.lock();
        let early = self.cut.lock().unwrap_or_else(PoisonError::into_inner).take();
        early.unwrap_or_else(|| clip_of(&mut ring, &self.specs, self.window))
    }
}

/// A clip's tracks and its packets from the keyframe at or before its window's start up to its end
/// (bsp-ring's GOP rule), cut to the one stretch that serves the moment the clip must show
/// (`bsp_ring`, Stretches), read together under the ring's lock, so both come from one generation
/// (module doc, Generations). [`ClipGap::Nothing`] when no stretch serves that moment.
fn clip_of(ring: &mut ReplayRing, specs: &SessionSpecs, (start, end, anchor): Window) -> Clip {
    let tracks = specs.tracks().ok_or(ClipGap::NoVideo)?;
    #[cfg(test)]
    tests::between_reads();
    let snapshot = ring.snapshot(start, end, anchor).map_err(|gap| match gap {
        CutGap::Nothing => ClipGap::Nothing,
        CutGap::NoRam => ClipGap::DriveBehind,
        CutGap::GivenUp => ClipGap::Lost,
    })?;
    Ok((tracks, snapshot))
}

pub(crate) struct SharedRing {
    ring: Mutex<ReplayRing>,
    /// The clips that wait, each until its [`Hold`] goes; at most as many as `control::cuts` lets
    /// wait. Locked inside `ring`.
    held: Mutex<Vec<(Window, Weak<Early>)>>,
}

impl SharedRing {
    /// A ring in RAM (memory mode), for the tests that make one.
    #[cfg(test)]
    pub(crate) fn new(budget: ByteSize, max_span: TimeSpan) -> Self {
        Self::of(ReplayRing::new(budget, max_span))
    }

    /// `ring` in either mode (module doc, Storage).
    pub(crate) fn of(ring: ReplayRing) -> Self {
        Self { ring: Mutex::new(ring), held: Mutex::default() }
    }

    /// Holds `window` for a clip that is cut later (module doc, Generations).
    pub(crate) fn hold(this: &Arc<Self>, specs: &Arc<SessionSpecs>, window: Window) -> Hold {
        let cut = Arc::new(Mutex::new(None));
        {
            let _ring = this.lock();
            let mut held = this.held.lock().unwrap_or_else(PoisonError::into_inner);
            held.retain(|(_, cut)| cut.strong_count() > 0);
            held.push((window, Arc::downgrade(&cut)));
        }
        Hold { window, ring: Arc::clone(this), specs: Arc::clone(specs), cut }
    }

    /// Begins a generation of `video` (module doc, Generations): drops everything the ring holds
    /// and makes `video` the session's video spec in one step under the ring's lock. The ring
    /// keeps its blocks, pooled, so the step allocates and frees nothing.
    pub(crate) fn start_over(&self, specs: &SessionSpecs, video: TrackSpec) {
        let mut ring = self.lock();
        let held = std::mem::take(&mut *self.held.lock().unwrap_or_else(PoisonError::into_inner));
        for (window, cut) in held {
            if let Some(cut) = cut.upgrade() {
                let clip = clip_of(&mut ring, specs, window);
                cut.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(clip);
            }
        }
        specs.set_video(video);
        ring.clear();
    }

    /// The session's stages stop for a while (`bsp_ring`, Stretches): the next keyframe pushed
    /// begins a stretch. Sets two flags under the lock; allocates nothing.
    pub(crate) fn park(&self) {
        self.lock().park();
    }

    /// What this ring holds of the RAM the rings on the drive share; `None` in memory mode.
    pub(crate) fn owned(&self) -> Option<ByteSize> {
        self.lock().owned()
    }

    /// Another session's ring, which holds `owned`, takes over from this parked one: it gives up
    /// what the running one may need beyond that while their drive has fallen behind (`bsp_ring`'s
    /// `spill`, Several rings).
    pub(crate) fn make_way(&self, owned: ByteSize) {
        self.lock().make_way(owned);
    }

    fn lock(&self) -> MutexGuard<'_, ReplayRing> {
        self.ring.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn push_video(&self, pts: Timestamp, keyframe: bool, sample: FrameSample<'_>) {
        let kind = if keyframe { FrameKind::Key } else { FrameKind::Delta };
        self.lock().push_video_with(pts, kind, sample.len(), |mut place| {
            sample.each(|part| {
                if let Some(here) = place.split_off_mut(..part.len()) {
                    here.copy_from_slice(part);
                }
            });
        });
    }

    pub(crate) fn push_audio(&self, track: AudioTrackKind, pts: Timestamp, data: &[u8]) {
        self.lock().push_audio(track, pts, data);
    }

    /// The clip from `start` to `end` that shows `anchor`, at once.
    #[cfg(test)]
    pub(crate) fn clip(
        &self,
        specs: &SessionSpecs,
        start: Timestamp,
        end: Timestamp,
        anchor: Timestamp,
    ) -> Clip {
        clip_of(&mut self.lock(), specs, (start, end, anchor))
    }

    /// Another byte budget and span for the running ring (`bsp_ring`, New limits while it runs):
    /// it keeps the packets they still hold. What it gave back is freed here, after the lock; the
    /// answer is how much that was. The lock is held for the eviction and the bookkeeping of the
    /// new limits, once per change of the settings.
    pub(crate) fn set_limits(&self, budget: ByteSize, max_span: TimeSpan) -> ByteSize {
        let released = self.lock().set_limits(budget, max_span);
        released.bytes()
    }

    /// The time of the newest frame the ring holds.
    pub(crate) fn newest_video(&self) -> Option<Timestamp> {
        self.lock().newest_video()
    }

    /// Whether the ring holds the sound of every track of `specs` up to `end`.
    pub(crate) fn has_sound_until(&self, specs: &SessionSpecs, end: Timestamp) -> bool {
        let Some(tracks) = specs.tracks() else { return true };
        let ring = self.lock();
        tracks.audio_kinds().all(|kind| ring.newest_audio(kind).is_some_and(|newest| newest >= end))
    }

    /// The time of the newest packet of `track` the ring holds.
    #[cfg(test)]
    pub(crate) fn newest_sound(&self, track: AudioTrackKind) -> Option<Timestamp> {
        self.lock().newest_audio(track)
    }

    /// The byte budget the ring runs on.
    pub(crate) fn budget(&self) -> ByteSize {
        self.lock().budget()
    }

    /// The time the ring lost to a drive that fell behind, while the holes are in it.
    pub(crate) fn given_up(&self) -> TimeSpan {
        self.lock().given_up()
    }

    /// What the ring holds and its counters, for the statistics. The span is the sum of its
    /// stretches, holes left out (`bsp_ring`, Stretches).
    pub(crate) fn outer(&self) -> OuterStats {
        let ring = self.lock();
        OuterStats { buffer_span: ring.span(), buffer_bytes: ring.bytes(), ring: ring.stats() }
    }
}

#[cfg(test)]
#[path = "ring_tests.rs"]
mod tests;
