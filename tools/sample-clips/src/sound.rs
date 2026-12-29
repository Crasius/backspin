//! The two tracks of a clip, made of waves and noise: a quiet chord with steps, shots and a chime
//! for the game, and somebody who mumbles near a fan for the microphone, so that an add-on that
//! cleans a voice has something to do.

use std::f32::consts::TAU;

use crate::Ask;
use crate::brush::{Kind, chance, ease};

const RATE: f32 = 48_000.0;

/// Interleaved stereo of the length of `ask`, `wave` giving left and right at a time; `noise` is a
/// new number from -1 to 1 for each sample.
fn track(ask: &Ask, mut wave: impl FnMut(f32, f32) -> [f32; 2]) -> Vec<f32> {
    let count = (ask.seconds.clamp(1.0, 60.0) * RATE) as u32;
    let samples = (0..count).flat_map(|at| {
        let time = at as f32 / RATE;
        let noise = chance(ask.seed ^ 0x5EED, at) * 2.0 - 1.0;
        // In at the start and out at the end, so nothing clicks.
        let edge = (time / 0.05).min((ask.seconds - time) / 0.05).clamp(0.0, 1.0);
        wave(time, noise).map(|side| (side * edge).clamp(-0.9, 0.9))
    });
    samples.collect()
}

fn tone(time: f32, pitch: f32) -> f32 {
    (TAU * (time * pitch).fract()).sin()
}

pub fn game(ask: &Ask, kind: Kind) -> Vec<f32> {
    let root = 55.0 * 2.0_f32.powf((chance(ask.seed, 40) * 7.0).floor() / 12.0);
    let chord = [1.0, 1.5, 2.0, 2.378];
    let mut low = 0.0_f32;
    track(ask, move |time, noise| {
        // Noise without its sharp part, for steps and wind.
        low += (noise - low) * 0.06;
        let swell = 0.6 + 0.4 * tone(time, 0.13);
        let pad = |by: f32| -> f32 {
            let all = chord.iter().map(|step| tone(time, root * step * by));
            all.sum::<f32>() * 0.022 * swell
        };
        let beat = (time * 3.0).fract() / 3.0;
        let step = match kind {
            Kind::Shooter => low * 1.1 * (-beat * 26.0).exp(),
            Kind::Arena | Kind::Range => low * 0.25,
        };
        let mut hit = 0.0;
        for at in &ask.moments {
            for (before, force) in [(0.32, 0.55), (0.2, 0.55), (0.08, 0.6), (0.0, 0.8)] {
                let since = time - at + before;
                if (0.0..0.6).contains(&since) {
                    hit += (noise * 0.5 + low * 2.2) * force * (-since * 21.0).exp();
                    hit += tone(since, 92.0 - 60.0 * since) * 0.4 * force * (-since * 11.0).exp();
                }
            }
            let since = time - at;
            if (0.0..1.4).contains(&since) {
                let chime = tone(since, root * 12.0) + 0.6 * tone(since, root * 18.0);
                hit += chime * 0.12 * (-since * 3.2).exp();
            }
        }
        [pad(1.0) + step + hit, pad(1.004) + step * 0.8 + hit]
    })
}

pub fn microphone(ask: &Ask) -> Vec<f32> {
    let pitch = 105.0 + 70.0 * chance(ask.seed, 50);
    let mut low = 0.0_f32;
    track(ask, move |time, noise| {
        low += (noise - low) * 0.2;
        let fan = low * 0.035 + tone(time, 100.0) * 0.008;
        // Syllables for a while after each moment.
        let speaks = ask.moments.iter().map(|at| time - at);
        let speaks = speaks.map(|ago| ease(ago, 0.25, 0.35) * (1.0 - ease(ago, 1.5, 1.7)));
        let speaks = speaks.fold(0.0, f32::max);
        let syllable = (time * 4.6).floor();
        let own = chance(ask.seed, 2_000 + syllable as u32);
        let shape = (std::f32::consts::PI * (time * 4.6).fract()).sin().powf(0.7);
        let voice = pitch * (1.0 + 0.16 * (own - 0.5) + 0.01 * tone(time, 5.0));
        // The overtones near a vowel's two places are the loud ones.
        let vowel = [380.0 + 420.0 * own, 1_100.0 + 1_100.0 * (1.0 - own)];
        let overtones = (1..18_u8).map(|step| {
            let own = voice * f32::from(step);
            let near = vowel.map(|place| (-((own - place) / 230.0).powi(2)).exp());
            tone(time, own) * (0.12 / f32::from(step) + near[0] + 0.45 * near[1])
        });
        let said = overtones.sum::<f32>() * 0.13 * shape * speaks;
        [fan + said; 2]
    })
}
