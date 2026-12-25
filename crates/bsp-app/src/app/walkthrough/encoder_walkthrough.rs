//! The encoder in the settings (the vendors' native SDKs only), the way the user meets it: a fake
//! recorder reports one GPU, and the Recording page's Graphics card row says in one line which SDK
//! records on it, or why none does (a driver too old); an encoder that takes regions has the
//! Sharper regions board's Edit. With `BSP_SHOTS` set, the Capture card of NVENC and of a driver
//! too old, at 1440 by 900.

use bsp_model::control::{CodecSupport, EncodeSupport, EncoderBackend, GpuInfo, NativeRuntime};
use bsp_model::settings::Settings;
use bsp_model::stats::RecorderState;
use bsp_model::units::ByteSize;
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;

use super::{Stage, World};
use crate::app::nav::{Page, Section};

const EDIT: &str = "Edit the sharper regions";

/// One GPU of `vendor` whose encoder records through `backend`, with its codecs and regions.
fn gpu(vendor: &str, backend: EncoderBackend) -> GpuInfo {
    let encode = EncodeSupport {
        hevc: CodecSupport::EightBit,
        h264: CodecSupport::EightBit,
        backend,
        regions: true,
        ..EncodeSupport::default()
    };
    GpuInfo { encode, ..without(vendor, backend, NativeRuntime::Used) }
}

/// One GPU of `vendor` that records nothing, its runtime `native`.
fn without(vendor: &str, backend: EncoderBackend, native: NativeRuntime) -> GpuInfo {
    GpuInfo {
        luid: 7,
        name: format!("{vendor} Graphics"),
        dedicated_memory: ByteSize::from_gib(8),
        driver: 0,
        encode: EncodeSupport { backend, native, regions: false, ..EncodeSupport::default() },
        is_default: true,
    }
}

/// The app on the Recording page with the recorder up, waiting for a game and reporting `gpu`.
fn started(name: &str, gpu: GpuInfo) -> Stage {
    let world = World::new(name);
    world.write_settings(&Settings::default());
    world.recorder.set_gpus(vec![gpu]);
    world.recorder.set_status(RecorderState::WaitingForGame, Vec::new());
    world.recorder.serve();
    let mut stage = world.start();
    stage.harness.set_size(vec2(1440.0, 900.0));
    stage.settle();
    stage.open(Page::Settings(Section::Recording));
    stage.until("the recorder's GPUs", |app| app.settings.gpus().is_some());
    stage.settle();
    stage
}

fn has(stage: &Stage, role: Role, name: &str) -> bool {
    stage.harness.query_by_role_and_label(role, name).is_some()
}

fn says(stage: &Stage, words: &str) -> bool {
    stage.harness.query_by_label(words).is_some()
}

#[test]
fn the_graphics_card_row_names_the_native_sdk_or_why_there_is_none() {
    let nvenc = gpu("NVIDIA", EncoderBackend::Nvenc);
    check_adapter("encoder-nvenc", nvenc, "Records through NVENC.");
    let too_old = without("AMD", EncoderBackend::Amf, NativeRuntime::TooOld);
    check_adapter("encoder-too-old", too_old, "No encoder: update the graphics driver.");
}

fn check_adapter(name: &str, gpu: GpuInfo, words: &str) {
    let records = gpu.encode.offered().next().is_some();
    let mut stage = started(name, gpu);
    assert!(says(&stage, words), "{name}: the Graphics card row says {words:?}");
    if records {
        assert!(has(&stage, Role::Button, EDIT), "{name}: the board's Edit");
    }
    if let Some(path) = shots::save(&mut stage.harness, name).unwrap() {
        assert!(path.is_file(), "{}", path.display());
    }
    stage.audit(name);
}
