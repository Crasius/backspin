//! What the graphics card that records plays in 4:4:4, asked of the card itself.
//!
//! A clip plays only on a graphics card, and what the window's refuses on the one that recorded it
//! (`bsp_decode::open`). So the recorder may record 4:4:4 only where that card decodes it. The app asks
//! here, once per card and driver version, and keeps the answer
//! (`bsp_model::settings::Settings::playback`). The answer is the driver's, never a table of names.

use bsp_model::control::FullChroma;

/// The name of the card that records and what it plays in 4:4:4, or why it could not be asked, in the
/// user's words. Call it off the UI thread: it may open the card's device.
pub fn full_chroma() -> Result<(String, FullChroma), String> {
    let asked = bsp_decode::recording()
        .and_then(|gpu| Ok((gpu.name().to_owned(), bsp_decode::full_chroma(&gpu)?)));
    asked.map_err(|error| error.sentence().to_owned())
}
