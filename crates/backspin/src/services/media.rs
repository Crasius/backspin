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

use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::rc::{Rc, Weak};

use backspin_contract::clip::{Clip, ClipId, Span};
use backspin_contract::op::{Compose, Cover, Media, MediaOp, Op, Part, Samples, Track};
use backspin_contract::view::Picture;
use backspin_contract::{Blob, answer};

use crate::error::{Error, Result};
use crate::jobs::Progress;
use crate::run::{self, Runtime};
use crate::view::IntoView;
use crate::words::t;

/// Two seconds of sound at a time: the add-on's other work gets its turn between two.
const STRETCH: usize = 96_000;

/// A picture this add-on keeps, by its name.
pub fn kept(name: impl Into<String>) -> Picture {
    Picture::Kept(name.into())
}

/// Keeps a picture (PNG or JPEG) under a name, for [`kept`].
pub async fn keep_picture(name: impl Into<String>, data: Vec<u8>) -> Result {
    run::work_only(Op::KeepPicture { name: name.into(), data: Blob(data) }).await
}

/// Draws a view as a picture and keeps it under a name; it is always 360 points high, whatever its
/// pixels.
///
/// Lay a cover out for 640 by 360 points and draw it with 2560 by 1440 pixels, so it is sharp in any
/// video. A `stack` puts words
/// over a clip's picture. It has the app's dark colours, and controls are left out.
pub async fn draw(name: impl Into<String>, size: (u32, u32), view: impl IntoView) -> Result {
    let view = Box::new(view.into_view().into_node(&mut Vec::new()));
    let (name, size) = (name.into(), [size.0, size.1]);
    run::work_only(Op::Media(MediaOp::Draw { name, view, size })).await
}

/// A new video from parts of clips; it lands in the library.
pub fn compose(title: impl Into<String>) -> Video {
    Video { compose: Compose { title: title.into(), ..Compose::default() }, shown: None }
}

/// A video on its way ([`compose`]).
#[must_use = "`.make()` makes it"]
pub struct Video {
    compose: Compose,
    shown: Option<Progress>,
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

    /// Only these tracks of the sound; none of them is a video without sound. All tracks stay when
    /// this is not said.
    pub fn tracks(mut self, tracks: &[Track]) -> Self {
        self.compose.tracks = Some(tracks.to_vec());
        self
    }

    /// Goes dark at the end.
    pub fn fade_out(mut self, length: Span) -> Self {
        self.compose.fade_out = length;
        self
    }

    /// Shows how far it is: in a `&job`, in a view by its `&State<f32>`, or in both, `(&job, &self.part)`.
    pub fn progress(mut self, shown: impl Into<Progress>) -> Self {
        self.shown = Some(shown.into());
        self
    }

    /// Makes it; the new clip's id.
    pub async fn make(self) -> Result<ClipId> {
        if self.compose.parts.is_empty() {
            return Err(Error::new(t!("no.parts")));
        }
        let made = run::work(Op::Media(MediaOp::Compose(self.compose)), answer::CLIP);
        made.with_progress(self.shown).await
    }
}

/// A file the app holds for the add-on, to send it or to offer it: a clip's own video
/// (`clip.video()`), or a copy made for it ([`portable`]). The copy is there as long as this or a
/// clone of it is; a request or an offer that has it keeps it too.
#[derive(Clone, Debug)]
pub struct File {
    pub(crate) media: Media,
    _made: Option<Rc<Made>>,
}

impl From<Media> for File {
    fn from(media: Media) -> Self {
        Self { media, _made: None }
    }
}

/// A copy that goes when this does.
struct Made {
    name: String,
    /// Another add-on can be the current one by then, and the runtime can be gone.
    runtime: Weak<Runtime>,
}

impl std::fmt::Debug for Made {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        let Some(own) = self.runtime.upgrade() else { return };
        let _entered = run::enter(&own);
        run::order_even_now(Op::Media(MediaOp::GiveBack { name: std::mem::take(&mut self.name) }));
    }
}

/// A copy any phone and any site can play: H.264 with one stereo track, at most 1080 lines high.
///
/// ```ignore
/// let copy = media::portable(&clip).at_most(10_000_000).progress(&job).await?;
/// ```
///
/// A clip's id does too, as [`Video::make`] says it.
pub fn portable(clip: impl Into<ClipId>) -> Portable {
    Portable { clip: clip.into(), max_height: 1080, max_bytes: None, shown: None }
}

/// A copy of a clip on its way ([`portable`]): `.await` makes the file.
#[must_use = "`.await` makes it"]
pub struct Portable {
    clip: ClipId,
    max_height: u32,
    max_bytes: Option<u64>,
    shown: Option<Progress>,
}

impl Portable {
    /// The most lines of its picture.
    pub fn max_height(mut self, lines: u32) -> Self {
        self.max_height = lines;
        self
    }

    /// The most bytes it takes; the picture gets as good as fits.
    pub fn at_most(mut self, bytes: u64) -> Self {
        self.max_bytes = Some(bytes);
        self
    }

    /// Shows how far it is: in a `&job`, in a view by its `&State<f32>`, or in both, `(&job, &self.part)`.
    pub fn progress(mut self, shown: impl Into<Progress>) -> Self {
        self.shown = Some(shown.into());
        self
    }
}

impl IntoFuture for Portable {
    type Output = Result<File>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output>>>;

    fn into_future(self) -> Self::IntoFuture {
        let Self { clip, max_height, max_bytes, shown } = self;
        let made = MediaOp::Portable { clip, max_height, max_bytes };
        let made = run::work(Op::Media(made), answer::MEDIA);
        Box::pin(async move {
            let media = made.with_progress(shown).await?;
            let held = match &media {
                Media::Temp(name) => {
                    Some(Rc::new(Made { name: name.clone(), runtime: run::current() }))
                }
                Media::Clip(_) | Media::Picture(_) => None,
            };
            Ok(File { media, _made: held })
        })
    }
}

/// A track of a clip's sound, to change it. The clip stays as it is; what comes out is a copy. The
/// user reads that the add-on hears it: `app.may(Permission::Sound, "to clean your voice")`.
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
    Sound { clip: clip.id, track, block: 480, delay: 0, shown: None }
}

/// The sound of a clip to work on ([`sound`]).
#[must_use = "`.through(..).into_copy(..)` does the work"]
pub struct Sound {
    clip: ClipId,
    track: Track,
    block: usize,
    delay: u64,
    shown: Option<Progress>,
}

impl Sound {
    /// How many samples the function gets at once, 48 kHz mono; the last block is filled up with
    /// silence.
    pub fn blocks_of(mut self, samples: usize) -> Self {
        self.block = samples.max(1);
        self
    }

    /// By how many samples the function answers late; the copy is shifted back by them.
    pub fn comes_late(mut self, samples: usize) -> Self {
        self.delay = samples as u64;
        self
    }

    /// Shows how far it is: in a `&job`, in a view by its `&State<f32>`, or in both, `(&job, &self.part)`.
    pub fn progress(mut self, shown: impl Into<Progress>) -> Self {
        self.shown = Some(shown.into());
        self
    }

    /// Whether nothing is heard in it, as when the microphone was off. It listens only up to the
    /// first sound.
    pub async fn is_silent(&self) -> Result<bool> {
        // 60 dB below the loudest there is.
        const QUIET: f32 = 0.001;
        let mut from = 0;
        loop {
            let read = self.read(from, STRETCH).await?;
            if floats(&read.data.0).iter().any(|sample| sample.abs() > QUIET) {
                return Ok(false);
            }
            from += STRETCH as u64;
            if from >= read.total {
                return Ok(true);
            }
        }
    }

    /// The function that changes each block in place.
    pub fn through<F: FnMut(&mut [f32])>(self, change: F) -> Changed<F> {
        Changed { sound: self, change }
    }

    async fn read(&self, from: u64, count: usize) -> Result<Samples> {
        let count = u32::try_from(count).unwrap_or(u32::MAX);
        let read = MediaOp::ReadSound { clip: self.clip, track: self.track, from, count };
        run::work(Op::Media(read), answer::SOUND).await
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
        let count = (STRETCH / own.block).max(1) * own.block;
        let (mut from, mut total) = (0, u64::MAX);
        while from < total.saturating_add(own.delay) {
            let read = own.read(from, count).await?;
            total = read.total;
            if total == 0 {
                return Err(Error::new(t!("no.track")));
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
            if let Some(shown) = &own.shown {
                #[expect(clippy::cast_precision_loss, reason = "a part of a bar")]
                shown.part((from as f32 / total as f32).min(1.0));
            }
        }
        let title = title.into();
        let copy = MediaOp::CopyWithSound { clip: own.clip, track: own.track, title };
        run::work(Op::Media(copy), answer::CLIP).await
    }
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    let (samples, _) = bytes.as_chunks::<4>();
    samples.iter().map(|sample| f32::from_le_bytes(*sample)).collect()
}
