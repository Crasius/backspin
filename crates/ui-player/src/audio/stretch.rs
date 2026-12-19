//! The time-stretch: the mix at another speed with its pitch kept, WSOLA (waveform similarity
//! overlap-add; Verhelst and Roelands, 1993). Our own code, realtime-safe: every buffer is
//! allocated in [`Stretch::new`] and the callback only copies and sums.
//!
//! - **The idea.** The output is built from windows of [`WINDOW`] that overlap by half. Each next
//!   window is cut from the input [`Stretch::percent`] / 100 half windows further on, so the
//!   output runs that many times faster or slower, while inside a window the samples play at
//!   their own rate: the pitch stays. Where exactly the window is cut is searched within
//!   [`SEEK`] of that nominal place: the cut whose start looks most like the natural continuation
//!   of the window before (normalised cross-correlation of the mono sum), so the two overlap in
//!   phase and the joint does not click or beat.
//! - **The window** is a periodic Hann, whose halves sum to one, so aligned windows add up to the
//!   input's own level. The first window after a reset is taken as if the input itself came
//!   before it: a segment starts at full level, and the mixer's fade does the rest.
//! - **Cost.** The search steps by [`COARSE`] frames over the whole range, then by one frame
//!   around the best; at 48 kHz about 60 thousand multiply-adds per 10 ms hop \[computed\].
//! - **The clock.** Output frame `n` stands for input frame `n` times the speed, to within the
//!   search range; the mixer counts the input it hands out that way (`mixer` module doc).
//! - **The end.** Once the input has ended, the missing input reads as silence until the last
//!   real frame has passed through a whole window; then the stretch is exhausted.

use bsp_model::time::{HNS_PER_SEC, TimeSpan};

/// One window. Our budget: 20 ms, the usual WSOLA frame for speech and game sound.
const WINDOW: TimeSpan = TimeSpan::from_millis(20);
/// How far from its nominal place a window may be cut. Our budget: 5 ms covers two periods of a
/// 440 Hz tone and one of a deep voice.
const SEEK: TimeSpan = TimeSpan::from_millis(5);
/// The coarse search step, in frames.
const COARSE: usize = 4;

/// `span` as frames at `rate`.
fn frames_of(span: TimeSpan, rate: u32) -> usize {
    let hns = u128::try_from(span.as_hns()).unwrap_or(0);
    let frames = hns * u128::from(rate) / u128::from(HNS_PER_SEC.unsigned_abs());
    usize::try_from(frames).unwrap_or(0)
}

/// The WSOLA state of one segment.
pub(crate) struct Stretch {
    /// The periodic Hann window, one weight per frame.
    window: Vec<f32>,
    /// Half a window: the output hop, in frames.
    half: usize,
    seek: usize,
    /// Interleaved stereo input from the oldest frame a next window may still need.
    input: Vec<f32>,
    /// Frames filled in `input`.
    held: usize,
    /// The overlap-add sum: the second half of the last window, then nothing.
    sum: Vec<f32>,
    /// One hop of finished output and how much of it is handed out.
    ready: Vec<f32>,
    ready_from: usize,
    ready_frames: usize,
    /// The next window's nominal start in `input`, in hundredths of a frame.
    nominal: u64,
    /// Where the input continues the last window naturally (its cut plus half a window), in
    /// `input`; `None` before the first window.
    natural: Option<usize>,
    percent: u16,
    /// After the input ended: the hops still to make until the last frame of sound has been
    /// through a whole window.
    tail: Option<usize>,
}

impl Stretch {
    /// A stretch for sound at `rate` frames per second, at normal speed.
    pub(crate) fn new(rate: u32) -> Self {
        let half = (frames_of(WINDOW, rate) / 2).max(COARSE);
        let width = 2 * half;
        let seek = frames_of(SEEK, rate).max(1);
        #[expect(clippy::cast_precision_loss, reason = "a window is a few thousand frames")]
        let window = (0..width)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / width as f32).cos())
            .collect();
        // The oldest frame kept is at most a seek and a hop of 2x before the next window's
        // nominal start, the newest a seek and a window after it; twice that leaves room to feed.
        let capacity = 2 * (2 * seek + 2 * width);
        Self {
            window,
            half,
            seek,
            input: vec![0.0; capacity * 2],
            held: 0,
            sum: vec![0.0; width * 2],
            ready: vec![0.0; half * 2],
            ready_from: 0,
            ready_frames: 0,
            nominal: 0,
            natural: None,
            percent: 100,
            tail: None,
        }
    }

    /// Starts a segment at `percent` of normal speed: nothing held, nothing ready.
    pub(crate) fn reset(&mut self, percent: u16) {
        self.percent = percent.max(1);
        self.held = 0;
        self.sum.fill(0.0);
        self.ready_from = 0;
        self.ready_frames = 0;
        self.nominal = 0;
        self.natural = None;
        self.tail = None;
    }

    fn capacity(&self) -> usize {
        self.input.len() / 2
    }

    fn width(&self) -> usize {
        2 * self.half
    }

    fn nominal_frame(&self) -> usize {
        usize::try_from(self.nominal / 100).unwrap_or(usize::MAX)
    }

    /// Input frames past the held ones that the next window reads.
    fn reach(&self) -> usize {
        self.nominal_frame() + self.seek + self.width()
    }

    /// Input frames the next hop still waits for; 0 when it can run or the input ended.
    pub(crate) fn need(&self) -> usize {
        if self.tail.is_some() { 0 } else { self.reach().saturating_sub(self.held) }
    }

    /// Room for more input now.
    pub(crate) fn room(&self) -> usize {
        self.capacity() - self.held
    }

    /// `frames` more input frames (at most [`Self::room`]), silent; the caller adds the mix into
    /// the returned interleaved slice.
    pub(crate) fn feed(&mut self, frames: usize) -> &mut [f32] {
        let frames = frames.min(self.room());
        let from = self.held * 2;
        self.held += frames;
        let slice = self.input.get_mut(from..from + frames * 2).unwrap_or_default();
        slice.fill(0.0);
        slice
    }

    /// No more input in this segment: what is missing reads as silence, for as many hops as
    /// the held sound and the second half of its last window take.
    pub(crate) fn end(&mut self) {
        if self.tail.is_none() {
            let left = self.held.saturating_sub(self.nominal_frame()) + self.half;
            let hop = self.half * usize::from(self.percent);
            self.tail = Some((left * 100).div_ceil(hop.max(1)));
        }
    }

    /// Whether the input ended and every frame of sound has been through a whole window.
    pub(crate) fn exhausted(&self) -> bool {
        self.tail == Some(0) && self.ready_frames == 0
    }

    /// Writes finished output into interleaved `out`, as much as the input allows; the frames
    /// written.
    pub(crate) fn take(&mut self, out: &mut [f32]) -> usize {
        let frames = out.len() / 2;
        let mut written = 0;
        while written < frames {
            if self.ready_frames == 0 {
                if self.need() > 0 || self.exhausted() {
                    break;
                }
                self.hop();
            }
            let count = self.ready_frames.min(frames - written);
            let from = self.ready_from * 2;
            let source = self.ready.get(from..from + count * 2).unwrap_or_default();
            if let Some(target) = out.get_mut(written * 2..(written + count) * 2) {
                target.copy_from_slice(source);
            }
            self.ready_from += count;
            self.ready_frames -= count;
            written += count;
        }
        written
    }

    /// One hop: cuts the next window, adds it and makes half a window of output ready.
    fn hop(&mut self) {
        let width = self.width();
        if self.tail.is_some() && self.reach() > self.held {
            // Past the end: the frames the window reads are silence.
            let silent = (self.reach() - self.held).min(self.room());
            let _silence = self.feed(silent);
        }
        let start = self.cut();
        for (i, &weight) in self.window.iter().enumerate() {
            let weight = if self.natural.is_none() && i < self.half { 1.0 } else { weight };
            let at = (start + i) * 2;
            if let (Some(sum), Some(input)) =
                (self.sum.get_mut(i * 2..i * 2 + 2), self.input.get(at..at + 2))
            {
                sum[0] += weight * input[0];
                sum[1] += weight * input[1];
            }
        }
        let hop = self.half * 2;
        self.ready.copy_from_slice(self.sum.get(..hop).unwrap_or_default());
        self.sum.copy_within(hop.., 0);
        if let Some(tail) = self.sum.get_mut(width * 2 - hop..) {
            tail.fill(0.0);
        }
        self.ready_from = 0;
        self.ready_frames = self.half;
        self.tail = self.tail.map(|hops| hops.saturating_sub(1));
        self.natural = Some(start + self.half);
        self.nominal += u64::try_from(self.half).unwrap_or(0) * u64::from(self.percent);
        self.discard();
    }

    /// Where the next window starts: its nominal place for the first, else the cut within the
    /// seek range that best continues the last window (module doc).
    fn cut(&self) -> usize {
        let nominal = self.nominal_frame();
        let Some(natural) = self.natural else { return nominal };
        let low = nominal.saturating_sub(self.seek);
        let high = (nominal + self.seek).min(self.capacity().saturating_sub(self.width()));
        let mut best = (f32::MIN, nominal.min(high));
        for start in (low..=high).step_by(COARSE) {
            best = self.better(best, natural, start);
        }
        let around = best.1;
        for start in around.saturating_sub(COARSE - 1)..=(around + COARSE - 1).min(high) {
            best = self.better(best, natural, start);
        }
        best.1
    }

    /// `best` or the cut at `start`, whichever looks more like the input at `natural`.
    fn better(&self, best: (f32, usize), natural: usize, start: usize) -> (f32, usize) {
        let score = self.similarity(natural, start);
        if score > best.0 { (score, start) } else { best }
    }

    /// The normalised cross-correlation of half a window of the mono sum at `natural` and at
    /// `start`.
    fn similarity(&self, natural: usize, start: usize) -> f32 {
        let span = self.half * 2;
        let (Some(a), Some(b)) = (
            self.input.get(natural * 2..natural * 2 + span),
            self.input.get(start * 2..start * 2 + span),
        ) else {
            return f32::MIN;
        };
        let mut cross = 0.0;
        let mut energy = 0.0;
        for (a, b) in a.as_chunks::<2>().0.iter().zip(b.as_chunks::<2>().0) {
            let (a, b) = (a[0] + a[1], b[0] + b[1]);
            cross += a * b;
            energy += b * b;
        }
        cross / (energy.sqrt() + f32::EPSILON)
    }

    /// Drops the input no next window can read (module doc).
    fn discard(&mut self) {
        let natural = self.natural.unwrap_or(usize::MAX);
        let drop = self.nominal_frame().saturating_sub(self.seek).min(natural).min(self.held);
        if drop == 0 {
            return;
        }
        self.input.copy_within(drop * 2..self.held * 2, 0);
        self.held -= drop;
        self.nominal -= u64::try_from(drop).unwrap_or(0) * 100;
        self.natural = self.natural.map(|natural| natural - drop);
    }
}

#[cfg(test)]
#[path = "stretch_tests.rs"]
mod tests;
