//! The thumbnail pass's GPU time: `cargo test --release -p bsp-gpu thumbnail_gpu_time -- --ignored
//! --nocapture`.

use bsp_model::units::HdrLevels;

use super::tests::{device, texture, thumbnail_range};
use super::*;
use crate::{PoolTexture, ToneState};

#[test]
#[ignore = "measure: the thumbnail pass's GPU time; a D3D11 device on the high-performance adapter"]
fn thumbnail_gpu_time_at_1440p_and_2160p() {
    let device = device();
    let levels = HdrLevels { sdr_white_nits: 200, peak_nits: 1000 };
    for size in [FrameSize::new(2560, 1440), FrameSize::new(3840, 2160)] {
        let sdr = texture(&device, size, |x, y| [u8::try_from((x ^ y) % 256).unwrap(), 50, 90]);
        // An HDR frame: every texel is tone-mapped, so the light's values do not matter.
        let hdr =
            CaptureTexture::create(&device, size, CaptureFormat::Rgba16Float(levels)).unwrap();
        let light =
            |x: u32, y: u32| [f32::from(u8::try_from((x ^ y) % 256).unwrap()) / 25.0, 1.0, 2.0];
        let pixels: Vec<[f32; 3]> =
            (0..size.height).flat_map(|y| (0..size.width).map(move |x| light(x, y))).collect();
        hdr.upload_scrgb(&device, &pixels);
        let runs = [
            ("BGRA8", &sdr, ToneState::SDR),
            ("FP16 SDR state", &hdr, ToneState::SDR),
            ("FP16 HDR state", &hdr, ToneState::HDR),
        ];
        for (source, frame, state) in runs {
            let mut pass = Thumbnails::new(&device).unwrap();
            pass.set_tone(state);
            for tag in 0..240 {
                thumbnail_range(&device, &mut pass, frame, tag);
            }
            // The last pass's timer is read at the next submit.
            thumbnail_range(&device, &mut pass, frame, 240);
            let mean = pass.take_mean_gpu_us().expect("timer samples");
            println!("thumbnail pass {source} at {size}, 240 passes: {mean} us mean GPU time");
        }
    }
}
