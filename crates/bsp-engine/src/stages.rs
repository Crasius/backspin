//! Test-only: the stages of the pipeline threads whose CPU the end-to-end check times when
//! `BSP_E2E_STAGES` is set (`e2e_tests` module doc, CPU). Each times the calling thread's cycles,
//! inner stages included (`bsp_testkit::cpu::Stage`); off, a timing is one atomic load.

use bsp_testkit::cpu::Stage;

/// The engine's sink in the WGC callback: the copy and the hand-off.
pub(crate) static CAPTURE_SINK: Stage = Stage::new("capture: sink");
/// The capture copy (`CaptureTexture::copy_from_surface`).
pub(crate) static CAPTURE_COPY: Stage = Stage::new("capture: copy");
/// The black-capture check's read and submit (`ContentCheck::on_frame`).
pub(crate) static CONVERT_CONTENT: Stage = Stage::new("convert: content check");
/// The detector's frame step on the conversion thread: region pass, poll and tick.
pub(crate) static CONVERT_DETECTOR: Stage = Stage::new("convert: detector");
/// An arrival into the pacer, the conversions and hand-overs it decides included.
pub(crate) static CONVERT_ARRIVE: Stage = Stage::new("convert: arrival");
/// The pacer's tick, the conversions and hand-overs it decides included.
pub(crate) static CONVERT_TICK: Stage = Stage::new("convert: tick");
/// One NV12 conversion (`Converter::convert`).
pub(crate) static CONVERT_NV12: Stage = Stage::new("convert: NV12 conversion");
/// One NVENC submit (`Encoder::submit`: map and `nvEncEncodePicture`).
pub(crate) static ENCODE_SUBMIT: Stage = Stage::new("encode: submit");
/// One drain (`Encoder::drain`: wait, lock, route, unlock, unmap), routes included.
pub(crate) static ENCODE_DRAIN: Stage = Stage::new("encode: drain");
/// One video packet into the ring and a recording's feed (`VideoRoute::packet`).
pub(crate) static ENCODE_ROUTE: Stage = Stage::new("encode: route");
/// One block through the AAC encoder (`AacEncoder::encode`), its routes included.
pub(crate) static AUDIO_ENCODE: Stage = Stage::new("audio: AAC encode");
/// One AAC packet into the ring and a recording's feed (`AudioRoute::packet`).
pub(crate) static AUDIO_ROUTE: Stage = Stage::new("audio: route");
