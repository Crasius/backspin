//! Takes fans, keys and hum out of your voice, in a copy of the clip. It happens on this PC, with
//! the RNNoise network.

use backspin::prelude::*;
use nnnoiseless::DenoiseState;

#[derive(Default)]
struct CleanMicrophone;

#[derive(Settings)]
struct Prefs {
    /// Strength
    /// Less keeps some of the room around you.
    #[setting(range = 10..=100, step = 10, default = 100, unit = "%")]
    strength: u8,
}

impl Addon for CleanMicrophone {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.clip_menu("Clean the microphone in a copy", Self::clean)
            .icon(Icon::MICROPHONE)
            .needs_video()
            .needs_track(Track::Microphone);
        app.works_in_background();
        app.may(Permission::Sound, "to take the noise out of your voice, on this PC");
        app.may(Permission::MakeClips, "to put the copy beside the clip");
    }
}

impl CleanMicrophone {
    async fn clean(&self, clip: Clip) -> Result {
        let voice = media::sound(&clip, Track::Microphone);
        if voice.is_silent().await? {
            bail!("The microphone is silent in this clip");
        }
        let job = jobs::start("Cleaning the microphone");
        let mut filter = Filter::new(f32::from(settings::<Prefs>().strength) / 100.0);
        let copy = voice
            .blocks_of(BLOCK)
            .comes_late(BLOCK)
            .progress(&job)
            .through(move |block| filter.clean(block))
            .into_copy(format!("{} (clean microphone)", clip.title).trim_start())
            .await?;
        app::tell_and_open("The copy is ready", Target::Clip { clip: copy, at: None });
        Ok(())
    }
}

/// What the network takes at once: 10 ms.
const BLOCK: usize = DenoiseState::FRAME_SIZE;
/// Its samples go as far as 16 bits do, ours from -1 to 1.
const RANGE: f32 = 32_768.0;

/// The network answers one block late, so the block before is kept to mix the two.
struct Filter {
    network: Box<DenoiseState<'static>>,
    before: [f32; BLOCK],
    strength: f32,
}

impl Filter {
    fn new(strength: f32) -> Self {
        Self { network: DenoiseState::new(), before: [0.0; BLOCK], strength }
    }

    fn clean(&mut self, block: &mut [f32]) {
        let (mut heard, mut clean) = ([0.0; BLOCK], [0.0; BLOCK]);
        for (heard, sample) in heard.iter_mut().zip(&*block) {
            *heard = sample * RANGE;
        }
        self.network.process_frame(&mut clean, &heard);
        for ((sample, before), clean) in block.iter_mut().zip(&mut self.before).zip(clean) {
            let noisy = std::mem::replace(before, *sample);
            *sample = (noisy + (clean / RANGE - noisy) * self.strength).clamp(-1.0, 1.0);
        }
    }
}

backspin::export!(CleanMicrophone);

#[cfg(test)]
#[expect(clippy::cast_precision_loss, reason = "a test's few seconds of noise")]
mod tests {
    use backspin::test::{TestApp, clip};

    use super::*;

    const SECOND: usize = 48_000;

    /// Three seconds of steady noise, the same in every run.
    fn noise() -> Vec<f32> {
        let mut seed = 0x2545_F491_u32;
        let next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f32 / u32::MAX as f32 - 0.5) * 0.1
        };
        std::iter::repeat_with(next).take(3 * SECOND).collect()
    }

    fn loudness(samples: &[f32]) -> f32 {
        let squares: f32 = samples.iter().map(|sample| sample * sample).sum();
        (squares / samples.len() as f32).sqrt()
    }

    /// The loudness of the last second before and after a cleaning of this strength.
    fn cleaned(strength: u8) -> (f32, f32) {
        let mut app = TestApp::<CleanMicrophone>::new();
        app.settings(&Prefs { strength });
        let own = app.clip(Clip { title: "Ace".into(), ..clip("cs2") });
        app.sound(own, Track::Microphone, noise());

        app.pick("Clean the microphone in a copy", [own]);

        assert_eq!(app.failed(), [""; 0]);
        assert_eq!(app.sound_of(own, Track::Microphone), noise(), "the clip stays as it is");
        let copy = app.titled("Ace (clean microphone)");
        let clean = app.sound_of(copy, Track::Microphone);
        assert_eq!(clean.len(), 3 * SECOND);
        (loudness(&noise()[2 * SECOND..]), loudness(&clean[2 * SECOND..]))
    }

    #[test]
    fn steady_noise_goes_from_a_copy() {
        let (before, after) = cleaned(100);
        assert!(after < before / 10.0, "{before} to {after}");
    }

    #[test]
    fn half_the_strength_keeps_half_of_the_room() {
        let (before, after) = cleaned(50);
        assert!((0.4..0.6).contains(&(after / before)), "{before} to {after}");
    }

    #[test]
    fn a_silent_microphone_makes_no_copy() {
        let mut app = TestApp::<CleanMicrophone>::new();
        let own = app.clip(clip("cs2"));
        app.sound(own, Track::Microphone, vec![0.0; SECOND]);
        app.pick("Clean the microphone in a copy", [own]);
        assert_eq!(app.failed(), ["The microphone is silent in this clip"]);
    }
}
