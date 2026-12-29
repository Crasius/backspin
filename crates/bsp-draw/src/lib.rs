//! Draws an add-on's view as a picture, without a window and without the graphics card: the cover
//! of a video, a title card; and the layers add-ons draw over a clip, as pixels over the frames of
//! an export ([`layer`], [`reel`]). A drawing's shapes are triangles ([`mesh`]), the same on the
//! screen and in a picture; [`raster`] turns them into pixels.
//!
//! - **One size of page.** A picture is always [`HIGH`] points high, whatever its pixels: a view
//!   made for 1280 by 720 looks the same at 2560 by 1440, only sharper.
//! - **As the app shows it.** Spaces, type and arrangement are those of the app's own views
//!   (`ui-view`), in the dark colours: a cover stands among videos, whatever theme is picked.
//! - **What is left out.** Controls, lists that load and codes to scan have no place in a
//!   picture and take none. What does not fit is cut at the picture's edge.
//!
//! Nothing is kept between two pictures of a view.

#![forbid(unsafe_code)]

mod canvas;
pub mod layer;
mod layout;
pub mod mesh;
mod plain;
pub mod raster;
pub mod reel;
mod shapes;
mod text;

use backspin_contract::view::{Node, Picture};

use crate::canvas::{Canvas, Rect};

/// How high every picture is in points (module doc).
pub const HIGH: f32 = 360.0;

/// The least and the most pixels a side of a picture has. The most is the widest picture the
/// H.264 encoders take.
const SIDES: std::ops::RangeInclusive<u32> = 16..=4_096;

/// A picture's pixels: rows from the top, red, green, blue and alpha of each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Where the pictures of a view come from. Asked once for every place a picture stands at, also
/// for letters, which have none.
pub trait Pictures {
    /// The picture, or nothing when there is none; its place then holds its name's first letters.
    fn picture(&self, picture: &Picture) -> Option<Image>;
}

/// Draws `view` over a picture of `size` pixels; `None` for a size no picture has.
#[expect(clippy::cast_precision_loss, reason = "a side of a few thousand pixels")]
pub fn draw(view: &Node, size: [u32; 2], pictures: &dyn Pictures) -> Option<Image> {
    if !size.iter().all(|side| SIDES.contains(side)) {
        return None;
    }
    let scale = size[1] as f32 / HIGH;
    let canvas = Canvas::new(size, scale)?;
    let page = Rect::new([0.0; 2], [size[0] as f32 / scale, HIGH]);
    let mut drawer = layout::Drawer::new(canvas, pictures);
    if let Some(view) = plain::plain(view) {
        drawer.draw(&view, page, 0.0);
    }
    Some(drawer.finish())
}
