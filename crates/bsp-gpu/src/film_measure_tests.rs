//! What a film's pass takes of the card: a video laid over another at two fifths of its height.
//! `cargo test --release -p bsp-gpu --lib drawing_a_film -- --ignored --nocapture`.

use std::sync::Arc;
use std::time::Instant;

use crate::compose::Colour;
use crate::film::{FilmPass, FilmPicture, Stands};
use crate::platform::{
    AdapterChoice, GpuDevice, PictureFormat, PictureLease, Sheet, Still, list_adapters,
};
use bsp_model::units::FrameSize;

const PASSES: u16 = 200;

/// The interface draws one for every picture of the film, an export one for every frame it is new on.
#[test]
#[ignore = "measure: the film pass; D3D11 devices on every card"]
#[expect(clippy::disallowed_methods, reason = "a measurement reads the clock")]
fn drawing_a_film() {
    let frame = FrameSize::new(2560, 1440);
    let grey =
        |size: FrameSize, bytes: u32| vec![120; (size.width * size.height * bytes / 2) as usize];
    for card in list_adapters().unwrap() {
        let device = Arc::new(GpuDevice::new(AdapterChoice::Luid(card.luid)).unwrap());
        let video = |lines: u32, format: PictureFormat, bytes: u32| {
            let size = FrameSize::new(lines * 16 / 9, lines);
            PictureLease::of_samples(&device, format, size, &grey(size, bytes)).unwrap()
        };
        let full_hd = video(1080, PictureFormat::Nv12, 3);
        let ten_bits = video(1080, PictureFormat::P010, 6);
        let quad_hd = video(1440, PictureFormat::Nv12, 3);
        let photo = FrameSize::new(4096, 2304);
        let photo = Still::new(&device, photo, &grey(photo, 8)).unwrap();
        let films = [
            ("1080p", FilmPicture::Video(&full_hd, Colour::RECORDED)),
            ("1080p of ten bits", FilmPicture::Video(&ten_bits, Colour::RECORDED)),
            ("1440p", FilmPicture::Video(&quad_hd, Colour::RECORDED)),
            ("a picture of 4096 by 2304", FilmPicture::Still(&photo)),
        ];
        let mut pass = FilmPass::new(&device).unwrap();
        for (name, film) in films {
            for lines in [1440.0_f32, 432.0, 144.0] {
                let stands =
                    Stands { corner: [0.0; 2], size: [lines * 16.0 / 9.0, lines], radius: 24.0 };
                let place = stands.on(frame).unwrap();
                let sheet = Sheet::new(&device, place.size).unwrap();
                pass.draw(&device, film, (&stands, place), &sheet).unwrap();
                device.finish();
                let began = Instant::now();
                for number in 1..=PASSES {
                    pass.draw(&device, film, (&stands, place), &sheet).unwrap();
                    device.flush();
                    if number % 8 == 0 {
                        device.finish();
                    }
                }
                device.finish();
                let each = began.elapsed().as_secs_f64() * 1e6 / f64::from(PASSES);
                println!(
                    "a film on {}, {name} on {lines} lines: {each:.0} us a picture",
                    card.name
                );
            }
        }
    }
}
