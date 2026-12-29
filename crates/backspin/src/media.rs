//! Pictures, sound and videos. The app does the work with its own export; the add-on says what.
//!
//! ```ignore
//! media::draw("cover", (2560, 1440), self.cover(&run)).await?;
//! let made = media::compose("Highlights")
//!     .game(&run.game)
//!     .cover(kept("cover"), secs(3))
//!     .part(clip.id, moment.at - secs(4), moment.at + secs(2))
//!     .progress(&job)
//!     .make().await?;
//! ```

use backspin_contract::Blob;
use backspin_contract::clip::{Clip, ClipId, Span};
use backspin_contract::op::{Compose, Cover, Media, MediaOp, Op, Part, Samples, Track};
use backspin_contract::view::Picture;

use crate::error::{Error, Result};
use crate::jobs::Job;
use crate::run;
use crate::view::IntoView;

/// A picture this add-on keeps, by its name.
pub fn kept(name: impl Into<String>) -> Picture {
    Picture::Kept(name.into())
}

/// Keeps a picture (PNG or JPEG) under a name, for [`kept`].
pub async fn keep_picture(name: impl Into<String>, data: Vec<u8>) -> Result {
    run::work_only(Op::KeepPicture { name: name.into(), data: Blob(data) }).await
}

/// Draws a view as a picture and keeps it under a name.
///
/// The picture is always 360 points high, whatever its pixels: lay a cover out for 640 by 360
/// points and draw it with 2560 by 1440 pixels, so it is sharp in any video. A `stack` puts words
/// over a clip's picture. It has the app's dark colours, and controls are left out.
pub async fn draw(name: impl Into<String>, size: (u32, u32), view: impl IntoView) -> Result {
    let view = Box::new(view.into_view().into_node(&mut Vec::new()));
    let (name, size) = (name.into(), [size.0, size.1]);
    run::work_only(Op::Media(MediaOp::Draw { name, view, size })).await
}

/// A new video from parts of clips; it lands in the library.
pub fn compose(title: impl Into<String>) -> Video {
    Video { compose: Compose { title: title.into(), ..Compose::default() }, job: None }
}

/// A video on its way ([`compose`]).
#[must_use = "`.make()` makes it"]
pub struct Video {
    compose: Compose,
    job: Option<Job>,
}

impl Video {
    pub fn game(mut self, game: &str) -> Self {
        game.clone_into(&mut self.compose.game);
        self
    }

    /// A stretch of a clip; what lies before its start or behind its end is left out.
    pub fn part(mut self, clip: ClipId, from: Span, to: Span) -> Self {
        self.compose.parts.push(Part { clip, from: from.max(Span(0)), to });
        self
    }

    /// A whole clip.
    pub fn clip(self, clip: &Clip) -> Self {
        self.part(clip.id, Span(0), clip.length)
    }

    /// A picture before the first part, which is also what the library shows.
    pub fn cover(mut self, picture: Picture, length: Span) -> Self {
        self.compose.cover = Some(Cover { picture, length, is_clip_picture: true });
        self
    }

    /// Only these tracks of the sound.
    pub fn tracks(mut self, tracks: &[Track]) -> Self {
        self.compose.tracks = tracks.to_vec();
        self
    }

    /// Goes dark at the end.
    pub fn fade_out(mut self, length: Span) -> Self {
        self.compose.fade_out = length;
        self
    }

    pub fn progress(mut self, job: &Job) -> Self {
        self.job = Some(job.clone());
        self
    }

    /// Makes it; the new clip's id.
    pub async fn make(self) -> Result<ClipId> {
        if self.compose.parts.is_empty() {
            return Err(Error::new("There is nothing to put into the video"));
        }
        let mut made = run::work(Op::Media(MediaOp::Compose(self.compose)));
        if let Some(job) = self.job {
            while let Some(part) = made.progress::<f32>().await {
                job.part(part);
            }
        }
        made.await
    }
}

/// A copy any phone and any site can play: H.264 with one stereo track.
pub async fn portable(
    clip: &Clip,
    max_height: u32,
    max_bytes: Option<u64>,
    job: &Job,
) -> Result<Media> {
    let op = MediaOp::Portable { clip: clip.id, max_height, max_bytes };
    let mut made = run::work(Op::Media(op));
    while let Some(part) = made.progress::<f32>().await {
        job.part(part);
    }
    made.await
}

/// A track of a clip's sound, to change it. The clip stays as it is; what comes out is a copy.
///
/// ```ignore
/// let mut filter = Denoise::new();                          // it may remember what it heard
/// media::sound(&clip, Track::Microphone)
///     .blocks_of(480)                                       // 10 ms at 48 kHz
///     .comes_late(480)                                      // it answers one block later
///     .progress(&job)
///     .through(|block| filter.clean(block))
///     .into_copy(format!("{} (clean microphone)", clip.title))
///     .await?;
/// ```
pub fn sound(clip: &Clip, track: Track) -> Sound {
    Sound { clip: clip.id, track, block: 480, delay: 0, job: None }
}

/// See [`sound`].
#[must_use = "`.through(..).into_copy(..)` does the work"]
pub struct Sound {
    clip: ClipId,
    track: Track,
    block: usize,
    delay: u64,
    job: Option<Job>,
}

impl Sound {
    /// How many samples the function gets at once, 48 kHz mono; the last block is filled up with
    /// silence.
    pub fn blocks_of(mut self, samples: usize) -> Self {
        self.block = samples.max(1);
        self
    }

    /// By how many samples the function answers late; the copy is shifted back by them.
    pub fn comes_late(mut self, samples: u32) -> Self {
        self.delay = u64::from(samples);
        self
    }

    pub fn progress(mut self, job: &Job) -> Self {
        self.job = Some(job.clone());
        self
    }

    /// The function that changes each block in place.
    pub fn through<F: FnMut(&mut [f32])>(self, change: F) -> Changed<F> {
        Changed { sound: self, change }
    }

    async fn read(&self, from: u64, count: usize) -> Result<Samples> {
        let count = u32::try_from(count).unwrap_or(u32::MAX);
        let read = MediaOp::ReadSound { clip: self.clip, track: self.track, from, count };
        run::work(Op::Media(read)).await
    }
}

/// See [`sound`].
#[must_use = "`.into_copy(..)` does the work"]
pub struct Changed<F> {
    sound: Sound,
    change: F,
}

impl<F: FnMut(&mut [f32])> Changed<F> {
    /// Makes the copy; its id.
    pub async fn into_copy(self, title: impl Into<String>) -> Result<ClipId> {
        let Self { sound: own, mut change } = self;
        // Two seconds at a time: the add-on's other work gets its turn between two.
        let count = (96_000 / own.block).max(1) * own.block;
        let (mut from, mut total) = (0, u64::MAX);
        while from < total.saturating_add(own.delay) {
            let read = own.read(from, count).await?;
            total = read.total;
            if total == 0 {
                return Err(Error::new("The clip has no such track"));
            }
            let mut heard = floats(&read.data.0);
            heard.resize(count, 0.0);
            for block in heard.chunks_mut(own.block) {
                change(block);
            }
            // What came out before the first real sample is dropped, what is behind the last too.
            let early = usize::try_from(own.delay.saturating_sub(from)).unwrap_or(count).min(count);
            let at = (from + early as u64) - own.delay;
            let left = usize::try_from(total.saturating_sub(at)).unwrap_or(count);
            let out: Vec<f32> = heard.into_iter().skip(early).take(left).collect();
            let data = Blob(out.iter().flat_map(|sample| sample.to_le_bytes()).collect());
            let samples = Samples { data, total };
            let write = MediaOp::WriteSound { clip: own.clip, track: own.track, from: at, samples };
            run::work_only(Op::Media(write)).await?;
            from += count as u64;
            if let Some(job) = &own.job {
                #[expect(clippy::cast_precision_loss, reason = "a part of a bar")]
                job.part((from as f32 / total as f32).min(1.0));
            }
        }
        let title = title.into();
        run::work(Op::Media(MediaOp::CopyWithSound { clip: own.clip, track: own.track, title }))
            .await
    }
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    let (samples, _) = bytes.as_chunks::<4>();
    samples.iter().map(|sample| f32::from_le_bytes(*sample)).collect()
}
