//! What the composing pass takes of the card, for a picture that is scaled down with layers over it:
//! `cargo test --release -p bsp-gpu --lib composing -- --ignored --nocapture`.

use std::sync::Arc;
use std::time::Instant;

use super::gpu_tests::{Planes, ink};
use super::*;
use crate::platform::{AdapterChoice, list_adapters};
use crate::pool::PoolTexture as _;

const PASSES: u16 = 100;

/// The pass runs beside the decoder and the encoder: it slows an export down where it takes longer than
/// either, which a fast card's never does.
#[test]
#[ignore = "measure: the composing pass; D3D11 devices on every card"]
#[expect(clippy::disallowed_methods, reason = "a measurement reads the clock")]
fn composing_a_4k_picture_with_layers() {
    let half = [1920, 1080];
    let from = FrameSize::new(3840, 2160);
    let source = Planes::noise(from, 0x2545_F491_4F6C_DD1D);
    for card in list_adapters().unwrap() {
        let device = Arc::new(GpuDevice::new(AdapterChoice::Luid(card.luid)).unwrap());
        let source = source.on(&device);
        for lines in [2160, 1440, 1080, 720, 480] {
            let to = FrameSize::new((lines * 16_u32).div_ceil(9).next_multiple_of(2), lines);
            let target = OutputTexture::create(&device, to, OutputFormat::Nv12).unwrap();
            // Two add-ons with a quarter of the picture each, then with all of it.
            for (name, size, count) in
                [("no layers", half, 0), ("two quarters", half, 2), ("two whole", [3840, 2160], 2)]
            {
                let whole = Composition::whole(from, to, ColourRange::Limited);
                let mut composer = Composer::new(&device, whole).unwrap();
                for index in 0..count {
                    let pixels = ink(size, 7 + index as u64);
                    let layer = Layer { origin: [0; 2], size, pixels: &pixels };
                    composer.set_layer(&device, index, Some(layer)).unwrap();
                }
                composer.compose(&device, Some(&source), None, &target).unwrap();
                device.finish();
                let began = Instant::now();
                for pass in 1..=PASSES {
                    composer.compose(&device, Some(&source), None, &target).unwrap();
                    // As an export does. A second of work in one piece is a card that hangs, to Windows.
                    device.flush();
                    if pass % 8 == 0 {
                        device.finish();
                    }
                }
                device.finish();
                let each = began.elapsed().as_secs_f64() * 1e6 / f64::from(PASSES);
                println!(
                    "composing on {}, {from} to {to}, {name}: {each:.0} us a picture",
                    card.name
                );
            }
        }
    }
}
