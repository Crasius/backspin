//! A view that moves, as a picture that does: an animated PNG, which every browser plays.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use backspin_contract::view::{Gesture, Node};
use egui_kittest::Harness;

use super::{does, flash, middle};
use crate::Result;
use crate::stand::Stand;

/// How long one of its frames lasts, in seconds: 25 of them a second.
pub(super) const FRAME: f32 = 0.04;
const FRAMES: u16 = 25;
/// The hand comes after so many frames, so the view is seen at rest first.
const BEFORE: usize = 5;

/// Draws `ms` milliseconds of what `harness` shows into `file`, from its first frame on. After a
/// moment the hand does what it is said to do, to what is called so in `tree`.
pub(super) fn draw(
    mut harness: Harness<'static, Stand>,
    (ms, hand): (u32, Option<&(String, Gesture)>),
    tree: &Node,
    file: &Path,
) -> Result {
    let wrong = |error: &dyn std::fmt::Display| format!("{}: {error}", file.display());
    harness.set_render_cursor(false);
    let mut frames = Vec::new();
    let mut frame = |harness: &mut Harness<'static, Stand>| -> Result {
        frames.push(harness.render().map_err(|error| wrong(&error))?);
        Ok(())
    };
    let mut start = Ok(());
    flash(&mut harness, tree, |harness| {
        start = (0..BEFORE).try_for_each(|_| {
            harness.step();
            frame(harness)
        });
    });
    start?;
    if let Some((name, gesture)) = hand {
        let at = middle(&mut harness, name, tree)?;
        does(&mut harness, at, gesture)?;
        frame(&mut harness)?;
    }
    for _ in BEFORE + usize::from(hand.is_some())..(ms * u32::from(FRAMES)).div_ceil(1000) as usize
    {
        harness.step();
        frame(&mut harness)?;
    }
    let (width, height) = frames[0].dimensions();
    let out = BufWriter::new(File::create(file).map_err(|error| wrong(&error))?);
    let mut encoder = png::Encoder::new(out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let count = u32::try_from(frames.len()).unwrap_or(u32::MAX);
    encoder.set_animated(count, 0).map_err(|error| wrong(&error))?;
    encoder.set_frame_delay(1, FRAMES).map_err(|error| wrong(&error))?;
    let mut writer = encoder.write_header().map_err(|error| wrong(&error))?;
    for own in &frames {
        writer.write_image_data(own).map_err(|error| wrong(&error))?;
    }
    writer.finish().map_err(|error| wrong(&error))
}
