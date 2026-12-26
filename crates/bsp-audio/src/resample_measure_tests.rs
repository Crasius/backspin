//! The resampler's cost: `cargo test --release -p bsp-audio --lib resample_cost -- --ignored
//! --nocapture`.

use bsp_model::time::{Clock, QpcClock};

use super::Resampler;
use super::tests::two_tones;

#[test]
#[ignore = "measure: the resampler's cost per second of audio; release mode, --nocapture"]
fn resample_cost() {
    const SECONDS: u32 = 10;
    for rate in [44_100, 16_000, 96_000] {
        let input = two_tones(rate, usize::try_from(rate * SECONDS).unwrap());
        // 10 ms per call, the size of a WASAPI period.
        let piece = usize::try_from(rate / 100).unwrap() * 2;
        let took = (0..5)
            .map(|_| {
                let mut resampler = Resampler::new(rate).unwrap();
                let start = QpcClock.now();
                for chunk in input.chunks(piece) {
                    std::hint::black_box(resampler.process(std::hint::black_box(chunk)));
                }
                QpcClock.now().since(start)
            })
            .min()
            .unwrap();
        let ms = took.as_secs_f64() * 1_000.0 / f64::from(SECONDS);
        println!("resample {rate} Hz to 48 kHz: {ms:.3} ms per second of audio");
    }
}
