//! The routes of the encoders' packets into the ring and a running recording's feed
//! (`super`, module doc, Routes).

use std::sync::Arc;

use bsp_media::TrackSpec;
use bsp_media::codec::sample_of;
use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::time::Timestamp;

use super::SharedRing;
use super::order::{Answer, Order};
use crate::clips::timeline::SessionSpecs;
use crate::recording::feed::{Cut, FeedProducer, Stream};

/// What takes effect at a boundary of the video (`super::order`).
enum VideoStep {
    /// A recording starts: its feed takes the packets from here on, from the first keyframe.
    Attach(FeedProducer),
    /// The recording ends here.
    Detach,
    /// Everything before a cut is in the ring.
    Cut(Answer),
    /// The frames from here on are encoded under this spec (`super`, module doc, Generations).
    Format(TrackSpec),
}

/// The video thread's packet route.
pub(crate) struct VideoRoute {
    ring: Arc<SharedRing>,
    specs: Arc<SessionSpecs>,
    order: Order<VideoStep>,
    feed: Option<FeedProducer>,
    /// The attached feed has not seen its first keyframe yet.
    awaiting_key: bool,
    /// The spec the encoder encodes the next frame under, once it opened.
    spec: Option<TrackSpec>,
    /// The spec of the generation the next keyframe begins (`super`, module doc, Generations).
    next: Option<TrackSpec>,
    /// The encoder took another size: a waiting feed starts at the next generation only.
    expecting: bool,
    /// The codec of the encoder that runs.
    codec: VideoCodec,
    /// The MP4 sample of the packet being routed, where it differs from the packet (`super`,
    /// module doc, Packet bytes). Sized at the encoder's open, so routing allocates nothing.
    sample: Vec<u8>,
}

impl VideoRoute {
    pub(crate) fn new(ring: Arc<SharedRing>, specs: Arc<SessionSpecs>) -> Self {
        Self {
            ring,
            specs,
            order: Order::new(),
            feed: None,
            awaiting_key: false,
            spec: None,
            next: None,
            expecting: false,
            codec: VideoCodec::Av1,
            sample: Vec::new(),
        }
    }

    /// The video spec of the encoder that just opened: the session's first is published at
    /// once, the same one changes nothing, another begins a generation at the next keyframe
    /// (`super`, module doc, Generations).
    pub(crate) fn opened(&mut self, spec: TrackSpec) {
        if let Some(video) = spec.as_video() {
            self.codec = video.config.codec();
            if self.codec != VideoCodec::Av1 {
                // Our own bound: no encoded frame is larger than its picture in NV12.
                let picture = u64::from(video.width) * u64::from(video.height) * 3 / 2;
                let wanted = usize::try_from(picture).unwrap_or(0);
                self.sample.reserve(wanted.saturating_sub(self.sample.len()));
            }
        }
        self.reconfigured(spec);
    }

    /// The spec of the running encoder from the next frame on (`frame::encode`, A new rate
    /// control): another one than before begins a generation at the first keyframe submitted from
    /// now on, and `true` says so.
    pub(crate) fn reconfigured(&mut self, spec: TrackSpec) -> bool {
        if self.spec.as_ref() == Some(&spec) {
            return false;
        }
        self.spec = Some(spec.clone());
        self.at_boundary(VideoStep::Format(spec));
        true
    }

    /// The encoder took a larger size: a feed attached from now on waits for the keyframe
    /// that begins the next generation (`super`, module doc, Generations).
    pub(crate) const fn expect_generation(&mut self) {
        self.expecting = true;
    }

    /// A recording's feed is attached, or a step still waits for its boundary.
    pub(crate) fn is_bound(&self) -> bool {
        self.feed.is_some() || self.order.waits()
    }

    /// A step waits for packets the encoder still holds.
    pub(crate) fn waits(&self) -> bool {
        self.order.waits()
    }

    /// A recording starts with the first keyframe submitted from now on.
    pub(crate) fn attach(&mut self, feed: FeedProducer) {
        self.at_boundary(VideoStep::Attach(feed));
    }

    /// The recording ends with the last frame submitted so far.
    pub(crate) fn detach(&mut self) {
        self.at_boundary(VideoStep::Detach);
    }

    /// Answers once every frame submitted so far is in the ring or lost.
    pub(crate) fn cut(&mut self, answer: Answer) {
        self.at_boundary(VideoStep::Cut(answer));
    }

    /// The encoder took a frame.
    pub(crate) const fn submitted(&mut self) {
        self.order.submitted();
    }

    /// The encoder is gone; the frames it still held give no packet.
    pub(crate) fn lose(&mut self) {
        self.order.lose();
        self.run_due();
    }

    /// Takes the recording's feed out, for the video thread's end: a feed that outlives its
    /// thread continues in the next one (`frame::encode`, Device loss).
    pub(crate) fn take_feed(&mut self) -> Option<FeedProducer> {
        self.awaiting_key = false;
        self.feed.take()
    }

    /// Routes the packet of the oldest frame submitted; whether the recording got it.
    pub(crate) fn packet(&mut self, pts: Timestamp, keyframe: bool, data: &[u8]) -> bool {
        let recorded = self.store(pts, keyframe, data);
        self.order.settled();
        self.run_due();
        recorded
    }

    fn store(&mut self, pts: Timestamp, keyframe: bool, data: &[u8]) -> bool {
        if keyframe && let Some(spec) = self.next.take() {
            self.begin_generation(spec);
        }
        // The ring and a recording hold the MP4 sample (`super`, module doc, Packet bytes).
        let data = sample_of(self.codec, data, &mut self.sample);
        self.ring.push_video(pts, keyframe, data);
        let Some(feed) = self.feed.as_mut() else { return false };
        if self.awaiting_key && (!keyframe || self.expecting) {
            return false;
        }
        self.awaiting_key = false;
        let taken = feed.push(Stream::Video, pts, keyframe, data);
        if !taken {
            self.feed = None;
        }
        taken
    }

    fn at_boundary(&mut self, step: VideoStep) {
        self.order.then(step);
        self.run_due();
    }

    fn run_due(&mut self) {
        while let Some((step, lost)) = self.order.due() {
            match step {
                VideoStep::Attach(feed) => {
                    self.awaiting_key = true;
                    self.feed = Some(feed);
                }
                VideoStep::Detach => {
                    if lost > 0 && self.feed.is_some() {
                        tracing::warn!("the recording's last {lost} frames were lost");
                    }
                    self.awaiting_key = false;
                    self.feed = None;
                }
                VideoStep::Cut(answer) => answer.through(lost),
                VideoStep::Format(spec) => self.take_format(spec),
            }
        }
    }

    /// The packets from here on are encoded under `spec` (`super`, module doc, Generations).
    fn take_format(&mut self, spec: TrackSpec) {
        let current = self.specs.tracks().map(|tracks| tracks.video);
        if current.is_none() {
            self.specs.set_video(spec);
        } else if current.as_ref() == Some(&spec) {
            self.next = None;
            self.expecting = false;
        } else {
            self.next = Some(spec);
        }
    }

    /// The keyframe about to be routed begins a generation of `spec` (`super`, module doc,
    /// Generations).
    fn begin_generation(&mut self, spec: TrackSpec) {
        self.ring.start_over(&self.specs, spec);
        self.expecting = false;
        if !self.awaiting_key
            && let Some(feed) = self.feed.take()
        {
            tracing::warn!("the video format changed under a recording; its file ends here");
            feed.cut(Cut::FormatChanged);
        }
    }
}

/// What takes effect at a boundary of a sound track (`super::order`).
enum SoundStep {
    /// A recording starts: its feed takes the packets from here on. The writer leaves out the
    /// ones before its first frame.
    Attach(FeedProducer),
    /// The recording ends here.
    Detach,
    /// Everything before a cut is in the ring.
    Cut(Answer),
}

/// The packet route of one sound track, on the audio encoder thread.
pub(crate) struct AudioRoute {
    ring: Arc<SharedRing>,
    track: AudioTrackKind,
    order: Order<SoundStep>,
    feed: Option<FeedProducer>,
}

impl AudioRoute {
    pub(crate) fn new(ring: Arc<SharedRing>, track: AudioTrackKind) -> Self {
        Self { ring, track, order: Order::new(), feed: None }
    }

    /// A step waits for packets the encoder still holds.
    pub(crate) fn waits(&self) -> bool {
        self.order.waits()
    }

    /// A recording starts at once, or behind the end of the one before.
    pub(crate) fn attach(&mut self, feed: FeedProducer) {
        self.order.behind(SoundStep::Attach(feed));
        self.run_due();
    }

    /// The recording ends with the last chunk submitted so far.
    pub(crate) fn detach(&mut self) {
        self.order.then(SoundStep::Detach);
        self.run_due();
    }

    /// Answers once every chunk submitted so far is in the ring.
    pub(crate) fn cut(&mut self, answer: Answer) {
        self.order.then(SoundStep::Cut(answer));
        self.run_due();
    }

    /// The encoder is handed a chunk.
    pub(crate) const fn submitted(&mut self) {
        self.order.submitted();
    }

    /// The encoder refused the chunk.
    pub(crate) const fn refused(&mut self) {
        self.order.refused();
    }

    /// The encoder ended: what it did not hand out is lost.
    pub(crate) fn lose(&mut self) {
        self.order.lose();
        self.run_due();
    }

    /// Ends the wait of every step; the packets may still come.
    pub(crate) fn give_up(&mut self) {
        self.order.give_up();
        self.run_due();
    }

    /// Routes the packet of the oldest chunk submitted.
    pub(crate) fn packet(&mut self, pts: Timestamp, data: &[u8]) {
        self.ring.push_audio(self.track, pts, data);
        if let Some(feed) = self.feed.as_mut()
            && !feed.push(Stream::Audio(self.track), pts, false, data)
        {
            self.feed = None;
        }
        self.order.settled();
        self.run_due();
    }

    fn run_due(&mut self) {
        while let Some((step, lost)) = self.order.due() {
            match step {
                SoundStep::Attach(feed) => self.feed = Some(feed),
                SoundStep::Detach => self.feed = None,
                SoundStep::Cut(answer) => answer.through(lost),
            }
        }
    }
}
