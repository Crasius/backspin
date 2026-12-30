//! The system output through cpal: WASAPI shared mode on the default output device, opened at the
//! clip's sample rate as stereo `f32`. cpal initialises output streams with `AUTOCONVERTPCM`
//! (cpal 0.18.2, `host/wasapi/device.rs`), so the Windows mixer converts rate and channel count
//! for any device and the player needs no resampler.
//!
//! - **The callback** runs [`FeedLease::fill`] on the stream's thread, which cpal's `realtime`
//!   feature registers with MMCSS. The latency it passes on is cpal's prediction for this buffer:
//!   from the callback to the moment the device plays it. When the mix says that the decode thread
//!   has work, the callback unparks it, which neither locks nor allocates.
//! - **Errors.** Every stream error except the informational ones (a followed route change, an
//!   underrun, a refused realtime priority) asks for a reopen: the error callback flags it and
//!   wakes the decode thread, which reopens on whatever the default output is by then. On Windows
//!   a new default arrives as `StreamInvalidated` (cpal 0.18.2, `host/wasapi/stream.rs`).
//! - **The lease.** The stream's closure owns the feed through a [`FeedLease`]; dropping the stream
//!   drops the closure, and the lease sends the feed home, so the next stream goes on with the same
//!   rings, frame counts and fade.
//!
//! - **Rest.** A stream that runs asks for a buffer about a hundred times a second, also of silence,
//!   and keeps the PC awake. While the clip is paused it is stopped ([`OutputStream::rest`]); a play
//!   starts it again ([`OutputStream::wake`]) with what it had. A stream that does not take the word
//!   has ended, with its device for one, and the decode thread opens another.
//!
//! Opening asks the system's audio service and may take tens of milliseconds: it runs on the decode
//! thread, never on the UI thread (RS-DONT-06).
//!
//! - **The null output** (feature `test-support`, `Sound::Null`): a thread of its own takes the mix
//!   at the pace of the injected clock and drops it, so a test runs the whole sound path, the clock
//!   that follows the sound included, without a device and without a sound from the user's
//!   speakers. It has no period: it blocks until the player looked at its clock, a segment began,
//!   or a ring was filled or ended (`audio::shared`, The tests' null output), so the segment of a
//!   play is taken on before the clock moves, and `Player::sound_taken_at` (feature `test-support`)
//!   tells a test that drives the clock when the output has taken the mix of the clock's moment. It
//!   takes a playing mix only once the decode thread wrote it to the rings, as a decoder that
//!   always keeps up would have: a test that moves the clock faster than the real time the decode
//!   thread takes hears no silence it did not ask for, and the position follows the clock exactly.
//!   A take of a new moment wakes the player, and so does one that took on a segment: the play it
//!   belongs to waits for it, and the clock may stand. It rests like a device's stream: it takes nothing
//!   until it is woken, and what the clock did meanwhile is not made up for.

use std::sync::mpsc::Sender;
use std::thread::Thread;
use std::time::Duration;

use bsp_model::time::TimeSpan;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, OutputCallbackInfo, StreamConfig};

use crate::audio::mixer::MixFeed;

/// What plays the mix: the device's stream, or the tests' null output (module doc).
pub(crate) enum OutputStream {
    Device(cpal::Stream),
    #[cfg(feature = "test-support")]
    Null(NullOutput),
}

impl OutputStream {
    /// Stops the stream until [`Self::wake`] (module doc, Rest).
    pub(crate) fn rest(&self) -> Result<(), String> {
        match self {
            Self::Device(stream) => stream.pause().map_err(|error| error.to_string()),
            #[cfg(feature = "test-support")]
            Self::Null(null) => null.set_resting(true),
        }
    }

    pub(crate) fn wake(&self) -> Result<(), String> {
        match self {
            Self::Device(stream) => stream.play().map_err(|error| error.to_string()),
            #[cfg(feature = "test-support")]
            Self::Null(null) => null.set_resting(false),
        }
    }
}

/// The feed lent to one stream; dropping it sends the feed home.
pub(crate) struct FeedLease {
    /// `None` only inside `drop`.
    feed: Option<MixFeed>,
    home: Sender<MixFeed>,
    /// The decode thread, unparked when the mix has work for it (module doc, The callback).
    decode: Thread,
}

impl FeedLease {
    pub(crate) fn new(feed: MixFeed, home: Sender<MixFeed>, decode: Thread) -> Self {
        Self { feed: Some(feed), home, decode }
    }

    /// [`MixFeed::new_segment`].
    #[cfg(feature = "test-support")]
    fn new_segment(&self) -> bool {
        self.feed.as_ref().is_some_and(MixFeed::new_segment)
    }

    /// [`MixFeed::holds`].
    #[cfg(feature = "test-support")]
    fn holds(&self, frames: usize) -> bool {
        self.feed.as_ref().is_none_or(|feed| feed.holds(frames))
    }

    /// [`MixFeed::fill`], and the decode thread's wake; realtime-safe like it.
    fn fill(&mut self, out: &mut [f32], latency: TimeSpan) {
        match &mut self.feed {
            Some(feed) => {
                if feed.fill(out, latency) {
                    self.decode.unpark();
                }
            }
            None => out.fill(0.0),
        }
    }
}

impl Drop for FeedLease {
    fn drop(&mut self) {
        if let Some(feed) = self.feed.take() {
            // The decode thread is gone only while the player closes; the feed goes with it.
            let _thread_gone = self.home.send(feed).is_err();
        }
    }
}

/// Starts a stream on the default output at `rate`, playing `lease`; `lost` runs on the stream's
/// threads when it needs a reopen. A failed start drops the lease, which sends the feed home.
pub(crate) fn open(
    lease: FeedLease,
    rate: u32,
    lost: impl Fn() + Send + 'static,
) -> Result<OutputStream, String> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or_else(|| "no output device".to_owned())?;
    let config = StreamConfig { channels: 2, sample_rate: rate, buffer_size: BufferSize::Default };
    let mut lease = lease;
    let data = move |out: &mut [f32], info: &OutputCallbackInfo| {
        let stamp = info.timestamp();
        lease.fill(out, to_span(stamp.playback.duration_since(stamp.callback)));
    };
    let on_error = move |error: cpal::Error| {
        if needs_reopen(error.kind()) {
            lost();
        }
    };
    let stream = device
        .build_output_stream::<f32, _, _>(config, data, on_error, None)
        .map_err(|error| format!("{device}: {error}"))?;
    stream.play().map_err(|error| format!("{device}: {error}"))?;
    Ok(OutputStream::Device(stream))
}

/// The null output's thread; dropping it ends the thread and sends the feed home.
#[cfg(feature = "test-support")]
pub(crate) struct NullOutput {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    resting: std::sync::Arc<std::sync::atomic::AtomicBool>,
    shared: std::sync::Arc<crate::audio::shared::Shared>,
    /// Whether the device went while the stream stood: it takes no word any more.
    pub(crate) gone: bool,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(feature = "test-support")]
impl NullOutput {
    fn set_resting(&self, resting: bool) -> Result<(), String> {
        if self.gone {
            return Err("the null output is gone".to_owned());
        }
        self.resting.store(resting, std::sync::atomic::Ordering::Release);
        self.shared.null_notify();
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn is_resting(&self) -> bool {
        self.resting.load(std::sync::atomic::Ordering::Acquire)
    }
}

#[cfg(feature = "test-support")]
impl Drop for NullOutput {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        self.shared.null_notify();
        if let Some(thread) = self.thread.take() {
            // A panic there already failed the test that ran it.
            let _ended = thread.join();
        }
    }
}

/// Starts the null output at `rate` on `clock`, driven by the looks `shared` counts (module doc).
#[cfg(feature = "test-support")]
pub(crate) fn open_null(
    lease: FeedLease,
    rate: u32,
    clock: std::sync::Arc<dyn bsp_model::time::Clock>,
    shared: std::sync::Arc<crate::audio::shared::Shared>,
) -> Result<OutputStream, String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let ending = std::sync::Arc::clone(&stop);
    let resting = std::sync::Arc::new(AtomicBool::new(false));
    let rests = std::sync::Arc::clone(&resting);
    let looks = std::sync::Arc::clone(&shared);
    let mut lease = lease;
    let take = move || {
        let started = clock.now();
        let mut out = vec![0.0_f32; 2 * 4096];
        let (mut handed, mut seen, mut taken_at, mut rested) = (0_u64, 0_u64, None, false);
        while !ending.load(Ordering::Acquire) {
            seen = looks.null_wait(seen);
            let now = clock.now();
            let hns = u64::try_from(now.since(started).as_hns()).unwrap_or(0);
            let due =
                u64::try_from(u128::from(hns) * u128::from(rate) / 10_000_000).unwrap_or(u64::MAX);
            if std::mem::replace(&mut rested, rests.load(Ordering::Acquire)) || rested {
                // A stream that stood goes on from here, not from where it was stopped.
                handed = due;
            }
            if rested {
                continue;
            }
            // Only a new moment or a new segment is stamped: a take of nothing more while the
            // player reads the reading would only collide with its read.
            let waits = lease.new_segment();
            if handed >= due && (taken_at != Some(now) || waits) {
                // An empty take adopts a new segment, also while the clock stands, and stamps the
                // reading with the clock's moment.
                lease.fill(&mut [], TimeSpan::ZERO);
            }
            // The mix it is due, once the decode thread wrote it (module doc).
            let wanted = usize::try_from(due.saturating_sub(handed)).unwrap_or(usize::MAX);
            if !lease.holds(wanted.min(4096)) {
                continue;
            }
            while handed < due {
                let frames = usize::try_from(due - handed).unwrap_or(usize::MAX).min(4096);
                lease.fill(out.get_mut(..frames * 2).unwrap_or_default(), TimeSpan::ZERO);
                handed += u64::try_from(frames).unwrap_or(0);
            }
            let has_adopted = waits && !lease.new_segment();
            if taken_at.replace(now) != Some(now) || has_adopted {
                looks.null_took();
            }
        }
    };
    let thread = std::thread::Builder::new()
        .name("player-null-output".to_owned())
        .spawn(take)
        .map_err(|error| error.to_string())?;
    Ok(OutputStream::Null(NullOutput { stop, resting, shared, gone: false, thread: Some(thread) }))
}

/// Whether a stream error asks for a reopen (module doc).
fn needs_reopen(kind: ErrorKind) -> bool {
    !matches!(kind, ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied)
}

fn to_span(duration: Duration) -> TimeSpan {
    TimeSpan::from_hns(i64::try_from(duration.as_nanos() / 100).unwrap_or(i64::MAX))
}
