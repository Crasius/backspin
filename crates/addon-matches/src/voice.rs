//! A copy of a clip whose microphone track has its background noise taken out, on this PC: the
//! `RNNoise` network (`nnnoiseless`), which keeps speech and drops fans, keys and hum. The clip it
//! is made from stays as it is, and so do the copy's other tracks.

use std::io;
use std::path::Path;

use bsp_audio::{AacEncoder, AudioBlock};
use bsp_media::{Sound, resound, sound};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::Timestamp;
use bsp_model::units::Bitrate;
use nnnoiseless::DenoiseState;

const KIND: AudioTrackKind = AudioTrackKind::Microphone;
/// The network's samples are of a 16-bit range.
const RANGE: f32 = 32_768.0;
/// The loudest sample of a track that holds nothing (our own: 60 dB under full scale).
const SILENT: f32 = 0.001;
/// What the recorder gives a track at most.
const BITRATE: Bitrate = Bitrate::from_kbps(192);

/// Writes the copy of the clip at `src` into `dst`; `progress` hears how much is done.
pub fn clean(src: &Path, dst: &Path, progress: &mut dyn FnMut(u64, u64)) -> io::Result<()> {
    let Sound { mut samples, channels, sample_rate } =
        sound(src, KIND).map_err(io::Error::other)?;
    if (channels, sample_rate) != (2, bsp_audio::SAMPLE_RATE) {
        return Err(io::Error::other("the microphone's track has another shape"));
    }
    if samples.iter().all(|sample| sample.abs() < SILENT) {
        return Err(io::Error::other("the microphone's track of this clip is silent"));
    }
    denoise(&mut samples, progress);
    // One frame more than the track had: the encoder holds the last one back.
    samples.extend([0.0; 2 * 1024]);
    write_voice(src, dst, &samples)
}

/// Writes the clip at `src` into `dst` with `samples` as its microphone track.
fn write_voice(src: &Path, dst: &Path, samples: &[f32]) -> io::Result<()> {
    let mut encoder = AacEncoder::new(BITRATE).map_err(io::Error::other)?;
    let asc = encoder.audio_specific_config().to_vec();
    let mut frames = Vec::new();
    let mut keep = |packet: bsp_audio::AacPacket<'_>| frames.push(packet.data.to_vec());
    let block = AudioBlock { track: KIND, time: Timestamp::default(), frames: samples };
    encoder.encode(block, &mut keep).map_err(io::Error::other)?;
    encoder.finish(&mut keep).map_err(io::Error::other)?;
    resound(src, dst, KIND, (&asc, &frames)).map_err(io::Error::other)?;
    Ok(())
}

/// Takes the noise out of `samples`, interleaved stereo at 48 kHz. A microphone speaks with one
/// voice: both channels get the cleaned middle of the two.
fn denoise(samples: &mut [f32], progress: &mut dyn FnMut(u64, u64)) {
    const FRAME: usize = DenoiseState::FRAME_SIZE;
    let mut network = DenoiseState::new();
    let (mut input, mut output) = ([0.0; FRAME], [0.0; FRAME]);
    let total = samples.len() as u64;
    let middles: Vec<f32> =
        samples.as_chunks::<2>().0.iter().map(|[left, right]| (left + right) / 2.0).collect();
    // The network answers one frame late: its first answer is of nothing, and silence at the end
    // brings out the last.
    let mut frames = middles.chunks(FRAME);
    let mut feed = |network: &mut DenoiseState<'_>, output: &mut [f32; FRAME]| {
        input.fill(0.0);
        let frame = frames.next().unwrap_or_default();
        input.iter_mut().zip(frame).for_each(|(into, sample)| *into = sample * RANGE);
        network.process_frame(output, &input);
    };
    feed(&mut network, &mut output);
    let mut done = 0;
    for piece in samples.chunks_mut(2 * FRAME) {
        feed(&mut network, &mut output);
        for (pair, clean) in piece.chunks_mut(2).zip(&output) {
            pair.fill((clean / RANGE).clamp(-1.0, 1.0));
        }
        done += piece.len() as u64;
        progress(done, total);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loudness(samples: &[f32]) -> f32 {
        let squares: f32 = samples.iter().map(|sample| sample * sample).sum();
        #[expect(clippy::cast_precision_loss, reason = "a test's few seconds")]
        let count = samples.len() as f32;
        (squares / count).sqrt()
    }

    #[test]
    fn steady_noise_goes_and_the_length_stays() {
        let mut seed = 0x2545_F491_u32;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            #[expect(clippy::cast_precision_loss, reason = "noise")]
            let value = seed as f32 / u32::MAX as f32;
            (value - 0.5) * 0.1
        };
        let mut samples: Vec<f32> = (0..3 * 48_000).flat_map(|_| [noise(); 2]).collect();
        let (length, before) = (samples.len(), loudness(&samples));
        let mut heard = Vec::new();
        denoise(&mut samples, &mut |done, total| heard.push((done, total)));
        assert_eq!(samples.len(), length);
        assert_eq!(heard.last(), Some(&(length as u64, length as u64)));
        // The network needs its first moment to learn the noise.
        let after = loudness(&samples[length / 2..]);
        assert!(after < before / 10.0, "{before} to {after}");
    }

    #[test]
    fn a_clips_copy_has_a_quiet_microphone_and_the_same_length() {
        let dir = bsp_media::test_support::TempDir::new("voice");
        let (src, dst) = (dir.join("a.mp4"), dir.join("b.mp4"));
        bsp_media::test_support::write_clip(&src, &[AudioTrackKind::Game, KIND], None);
        let old = sound(&src, KIND).unwrap();
        // The fixture's track with noise in place of its sound.
        let made = (0..old.samples.len() + 2 * 1024).scan(1_u32, |seed, _| {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            Some(f32::from(u8::try_from(*seed >> 24).unwrap_or_default()) / 2550.0 - 0.05)
        });
        let noise: Vec<f32> = made.collect();
        let loud = dir.join("loud.mp4");
        write_voice(&src, &loud, &noise).unwrap();
        clean(&loud, &dst, &mut |_, _| {}).unwrap();
        let (before, after) = (sound(&loud, KIND).unwrap(), sound(&dst, KIND).unwrap());
        assert_eq!(after.samples.len(), old.samples.len());
        let half = old.samples.len() / 2;
        let (before, after) = (loudness(&before.samples[half..]), loudness(&after.samples[half..]));
        assert!(before > 0.01 && after < before / 3.0, "{before} to {after}");
        assert_eq!(
            sound(&dst, AudioTrackKind::Game).unwrap(),
            sound(&src, AudioTrackKind::Game).unwrap()
        );
        let quiet = dir.join("quiet.mp4");
        write_voice(&src, &quiet, &vec![0.0; noise.len()]).unwrap();
        let error = clean(&quiet, &dir.join("none.mp4"), &mut |_, _| {}).unwrap_err();
        assert!(error.to_string().contains("silent"), "{error}");
    }
}
