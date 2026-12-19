//! The microphone's level for the Audio page's "Test your microphone" bar: an [`AudioSink`] that
//! hands on the peak sample magnitude of every twentieth of a second ([`METER_FRAMES`]) and keeps
//! nothing else. It runs on the capture thread, so it neither blocks nor allocates (PL-01,
//! PL-03); what it reports to must not either (the engine's control channel takes it with
//! `try_send`). A gap in the capture is silence on the timeline (`timeline`), so it reads as an
//! empty bar, never as a stale level.

use crate::{AudioBlock, AudioSink, CHANNELS, SAMPLE_RATE};

/// Frames per reported level: a twentieth of a second at [`SAMPLE_RATE`], so at most 20 levels
/// a second (`bsp_model::control::MIC_LEVELS_PER_SEC`).
pub const METER_FRAMES: usize = SAMPLE_RATE as usize / 20;

/// Reports the peak of each [`METER_FRAMES`] frames to `report` (module doc).
pub struct LevelMeter<F> {
    report: F,
    peak: f32,
    frames: usize,
}

impl<F: FnMut(f32) + Send> LevelMeter<F> {
    pub fn new(report: F) -> Self {
        Self { report, peak: 0.0, frames: 0 }
    }
}

impl<F: FnMut(f32) + Send> AudioSink for LevelMeter<F> {
    fn push(&mut self, block: AudioBlock<'_>) {
        for frame in block.frames.as_chunks::<CHANNELS>().0 {
            for sample in frame {
                self.peak = self.peak.max(sample.abs());
            }
            self.frames += 1;
            if self.frames == METER_FRAMES {
                (self.report)(self.peak);
                self.peak = 0.0;
                self.frames = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::AudioTrackKind;
    use bsp_model::time::Timestamp;

    use super::*;

    fn block(frames: &[f32]) -> AudioBlock<'_> {
        AudioBlock { track: AudioTrackKind::Microphone, time: Timestamp::from_hns(0), frames }
    }

    #[test]
    fn each_twentieth_of_a_second_reports_its_own_peak_whatever_the_block_sizes() {
        let mut levels = Vec::new();
        let mut meter = LevelMeter::new(|peak| levels.push(peak));
        let loud = vec![0.5_f32, -0.75];
        let quiet = vec![0.1_f32; METER_FRAMES * CHANNELS];
        // One and a half windows of a loud frame among quiet ones, in odd-sized blocks.
        meter.push(block(&quiet[..30 * CHANNELS]));
        meter.push(block(&loud));
        meter.push(block(&quiet[..(METER_FRAMES - 31) * CHANNELS]));
        meter.push(block(&quiet[..(METER_FRAMES / 2) * CHANNELS]));
        meter.push(block(&quiet[..(METER_FRAMES / 2) * CHANNELS]));
        assert_eq!(levels, [0.75, 0.1], "a window's peak, then the next window's own");
    }
}
