//! What the GPU the app decodes on plays in 4:4:4, asked of its decoder itself.
//!
//! A clip plays only on the GPU (`bsp_decode`). So the recorder may record 4:4:4 only where this
//! decoder takes it, and the app asks here, through the same driver call an open makes (NVDEC's
//! `cuvidGetDecoderCaps`, per codec at 8 and at 10 bits, for the 4:4:4 chroma format and a 4:4:4
//! output surface). The answer is the driver's, never a table of GPU names.
//!
//! The question needs the decoder's context, which costs what a clip's does while it lives and
//! goes the same way. The app therefore asks once per GPU and driver version and keeps the answer
//! (`bsp_model::settings::Settings::playback`).

use bsp_model::control::FullChroma;

/// The name of the device the app decodes on and what its decoder plays in 4:4:4, or why the
/// decoder could not be asked, in the user's words. Call it off the UI thread: it loads the driver
/// and makes a context.
pub fn full_chroma() -> Result<(String, FullChroma), String> {
    bsp_decode::process()
        .and_then(|gpu| bsp_decode::full_chroma(&gpu))
        .map_err(|error| error.sentence().to_owned())
}
