//! Views drawn as pictures an add-on keeps (`bsp_draw`).

use backspin_contract::op::FaultKind;
use backspin_contract::view::{Node, Picture};
use bsp_draw::{Image, Pictures};
use bsp_store::library::picture::{self, PICTURE_WIDTH};
use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;

use crate::{Library, Result, Studio, failed, fault};

/// Of 100 (ours): small words on a dark ground show no ring, and a cover of 2560 by 1440 takes
/// some hundred kilobytes.
const QUALITY: u8 = 92;

/// The pictures of one add-on's view.
struct Seen<'a> {
    library: &'a dyn Library,
    addon: &'a str,
    /// The width of the picture that is drawn: no picture in it needs more.
    width: u32,
}

impl Pictures for Seen<'_> {
    fn picture(&self, picture: &Picture) -> Option<Image> {
        let bytes = self.library.picture(self.addon, picture)?;
        match picture::decode(&bytes, self.width.max(PICTURE_WIDTH)) {
            Ok(own) => Some(Image { width: own.width, height: own.height, pixels: own.pixels }),
            Err(error) => {
                tracing::warn!("studio: a picture of {} does not read: {error}", self.addon);
                None
            }
        }
    }
}

pub(crate) fn draw(
    studio: &Studio,
    addon: &str,
    name: &str,
    (view, size): (&Node, [u32; 2]),
) -> Result {
    let seen = Seen { library: &*studio.library, addon, width: size[0] };
    let drawn = bsp_draw::draw(view, size, &seen)
        .ok_or_else(|| fault(FaultKind::Failed, "A picture has 16 to 4096 pixels on each side"))?;
    let Image { width, height, pixels } = drawn;
    // Nothing of it is clear.
    let colours: Vec<u8> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|[red, green, blue, _]| [*red, *green, *blue])
        .collect();
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, QUALITY)
        .encode(&colours, width, height, ExtendedColorType::Rgb8)
        .map_err(|error| failed("The picture", &error))?;
    studio.library.keep_picture(addon, name, jpeg)
}
