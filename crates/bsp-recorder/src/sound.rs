//! The clip-saved sound (`GeneralSettings::clip_sound`): the only feedback while a game runs
//! besides the tray icon (AC-05).
//!
//! A short tone synthesised once into a WAV in memory: a sine at 880 Hz for 120 ms with a 10 ms
//! raised-cosine attack and a 70 ms raised-cosine release, at -12 dBFS, 48 kHz mono 16-bit PCM
//! (our own choice: audible over game audio, gone before the next shot). It is played with
//! `PlaySoundW(SND_MEMORY | SND_ASYNC | SND_NODEFAULT)` from its own thread: `SND_ASYNC` returns
//! once the sound has started, but the first call of a process opens the audio device first,
//! which can take long \[untested\], and the control thread never waits for that. The WAV lives in
//! a static, so the asynchronous playback can never outlive its buffer.
//!
//! Requests: a channel of one; a request while another waits is dropped, so two clips saved in
//! the same moment play one sound.

use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::{self, JoinHandle};

use crate::platform;

pub const SAMPLE_RATE: u32 = 48_000;
const TONE_HZ: f64 = 880.0;
const DURATION_MS: u32 = 120;
const ATTACK_MS: u32 = 10;
const RELEASE_MS: u32 = 70;
/// -12 dBFS.
const AMPLITUDE: f64 = 0.25;
const SOUND_STACK_BYTES: usize = 64 * 1024;

/// The tone as a complete RIFF/WAVE file in memory.
pub fn clip_tone_wav() -> Vec<u8> {
    let samples = SAMPLE_RATE * DURATION_MS / 1000;
    let attack = SAMPLE_RATE * ATTACK_MS / 1000;
    let release = SAMPLE_RATE * RELEASE_MS / 1000;
    let data_bytes = samples * 2;
    let mut wav = Vec::with_capacity(usize::try_from(44 + data_bytes).unwrap_or(0));
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1_u16.to_le_bytes()); // mono
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // bytes per second
    wav.extend_from_slice(&2_u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16_u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for n in 0..samples {
        let envelope = if n < attack {
            raised_cosine(n, attack)
        } else if n >= samples - release {
            raised_cosine(samples - 1 - n, release)
        } else {
            1.0
        };
        let phase = std::f64::consts::TAU * TONE_HZ * f64::from(n) / f64::from(SAMPLE_RATE);
        wav.extend_from_slice(&pcm16(phase.sin() * envelope * AMPLITUDE).to_le_bytes());
    }
    wav
}

/// 0 at `n = 0`, rising smoothly to 1 at `n = len`.
fn raised_cosine(n: u32, len: u32) -> f64 {
    0.5 - 0.5 * (std::f64::consts::PI * f64::from(n) / f64::from(len.max(1))).cos()
}

#[expect(clippy::cast_possible_truncation, reason = "clamped to the i16 range first")]
fn pcm16(value: f64) -> i16 {
    (value.clamp(-1.0, 1.0) * f64::from(i16::MAX)).round() as i16
}

fn tone() -> &'static [u8] {
    static TONE: OnceLock<Vec<u8>> = OnceLock::new();
    TONE.get_or_init(clip_tone_wav)
}

/// Plays the clip sound on its own thread, started at the first request.
#[derive(Default)]
pub struct ClipSound {
    player: Option<(SyncSender<()>, JoinHandle<()>)>,
}

impl ClipSound {
    pub fn new() -> Self {
        Self::default()
    }

    /// Plays the sound once; never waits.
    pub fn play(&mut self) {
        if self.player.is_none() {
            let (requests, queued) = sync_channel(1);
            let spawned = thread::Builder::new()
                .name("bsp-sound".to_owned())
                .stack_size(SOUND_STACK_BYTES)
                .spawn(move || play_requests(&queued));
            match spawned {
                Ok(thread) => self.player = Some((requests, thread)),
                Err(e) => {
                    tracing::warn!("the clip sound thread did not start: {e}");
                    return;
                }
            }
        }
        if let Some((requests, _)) = &self.player {
            // Full: a sound is already waiting and covers this one; gone: the thread ended.
            let _merged_or_gone = requests.try_send(());
        }
    }
}

impl Drop for ClipSound {
    fn drop(&mut self) {
        if let Some((requests, thread)) = self.player.take() {
            drop(requests);
            if thread.join().is_err() {
                tracing::warn!("the clip sound thread panicked");
            }
        }
    }
}

fn play_requests(queued: &Receiver<()>) {
    while queued.recv().is_ok() {
        if !platform::play_wav_async(tone()) {
            tracing::warn!("the clip sound did not play (no audio device?)");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le_u32(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn the_tone_is_a_valid_short_pcm_wav_that_starts_and_ends_silent() {
        let wav = clip_tone_wav();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(le_u32(&wav, 4), u32::try_from(wav.len() - 8).unwrap());
        assert_eq!(le_u32(&wav, 24), SAMPLE_RATE);
        assert_eq!(&wav[36..40], b"data");
        let data = le_u32(&wav, 40);
        assert_eq!(usize::try_from(data).unwrap(), wav.len() - 44);
        assert_eq!(data / 2 * 1000 / SAMPLE_RATE, DURATION_MS);
        let samples: Vec<i16> =
            wav[44..].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
        let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!(peak > 7000 && peak <= 8192, "about -12 dBFS, got {peak}");
        assert!(samples[0] == 0 && samples[samples.len() - 1].unsigned_abs() < 50, "no click");
        let first_ms = &samples[..48];
        assert!(first_ms.iter().all(|s| s.unsigned_abs() < 500), "a gentle attack");
    }
}
