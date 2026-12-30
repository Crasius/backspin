//! What a frame of the mouse pad costs an export while the mouse moves (ignored: `measure`; run alone
//! and in release, `--nocapture`), with a sum over the pictures: a faster way draws the same ones. The
//! drawing's way through the file of layers is told beside it, as the bytes and the time to pack and
//! unpack them.

use std::hash::{DefaultHasher, Hasher};

use backspin_contract::drawing::Drawing;
use backspin_contract::{decode, encode};
use bsp_draw::layer::Painter;
use bsp_draw::reel::Stands;
use bsp_input::synthetic;
use bsp_model::time::{Clock, QpcClock, TimeSpan};
use mouse_overlay::look::{Look, MousePreset, TrailMode, counts_per_pad};
use mouse_overlay::pad::{self, PadSize};
use mouse_overlay::trail::{self, Trail};

use crate::{all_of, at, file_of};

/// The pad on a 1440p picture at its first size, and the pictures of a second at 144 a second.
const PAD: PadSize = PadSize { px: 317.0, scale: 1440.0 / 1080.0 };
const FRAMES: u32 = 144;

fn looks() -> Vec<(String, Look)> {
    let own = MousePreset::ALL.iter().map(|preset| (format!("{preset:?}"), preset.look()));
    let long = [TrailMode::Wrap, TrailMode::Pan, TrailMode::Spring].map(|mode| {
        (format!("{mode:?}, 5 s"), Look { mode, trail_ms: 5_000, ..MousePreset::Plate.look() })
    });
    own.chain(long).collect()
}

#[test]
#[ignore = "measure: a moving mouse pad's share of a frame; run in release"]
fn a_moving_mouse_pads_model_drawing_and_raster_per_frame() {
    let clock = QpcClock;
    let track = synthetic::track(12, 8);
    let (auto, input) = (file_of(&track).about().reach, all_of(&track));
    let stands = Stands { middle: [0.5; 2], size: [PAD.px; 2] };
    for (name, look) in looks() {
        let counts = counts_per_pad(&look, auto);
        let (mut trail, mut painter, mut hash) =
            (Trail::default(), Painter::default(), DefaultHasher::new());
        let (mut spent, mut points, mut size): ([Vec<TimeSpan>; 4], usize, usize) =
            Default::default();
        for frame in 0..FRAMES {
            let now = at(7_000 + frame * 1_000 / FRAMES);
            let started = clock.now();
            trail::build(&mut trail, &input, &look, counts, now);
            let built = clock.now();
            let drawing = pad::draw(&trail, &look, PAD);
            let drawn = clock.now();
            let layer = painter.paint((&drawing, stands), [2560.0, 1440.0], [2560, 1440]).unwrap();
            let ended = clock.now();
            hash.write(layer.pixels);
            points += trail.points.len();
            let before = clock.now();
            let packed = encode(&drawing);
            assert!(decode::<Drawing>(&packed).is_ok_and(|read| read == drawing));
            let carried = clock.now().since(before);
            size += packed.len();
            let own = [built.since(started), drawn.since(built), ended.since(drawn), carried];
            for (spent, own) in spent.iter_mut().zip(own) {
                spent.push(own);
            }
        }
        // The frame in the middle: what else runs on the PC takes its time from a few of them.
        let [build, draw, paint, carried] = spent.map(|mut own| {
            own.sort_unstable();
            own[own.len() / 2].as_hns() / 10
        });
        println!(
            "{name}: build {build} us, draw {draw} us, paint {paint} us a frame, {} points, packed \
             {} bytes in {carried} us, pictures {:016x}",
            points / FRAMES as usize,
            size / FRAMES as usize,
            hash.finish()
        );
    }
}
