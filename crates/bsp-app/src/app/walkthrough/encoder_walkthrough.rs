//! The encoder in the settings (the vendors' native SDKs only), the way the user meets it: a fake
//! recorder reports one GPU, and the Recording page's Graphics card row says in one line which SDK
//! records on it, or why none does (a driver too old, no encoder of ours for the card); a GPU whose
//! encoder takes no regions shows Sharper regions as "Off" with the reason and no board. There is
//! no encoder choice on any GPU. With `BSP_SHOTS` set, the Capture card of NVENC, of a driver too
//! old and of a card without an encoder, at 1440 by 900.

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

/// One GPU of `vendor` whose encoder records through `backend`, with its codecs.
fn gpu(vendor: &str, backend: EncoderBackend, regions: bool) -> GpuInfo {
    let encode = EncodeSupport {
        hevc: CodecSupport::EightBit,
        h264: CodecSupport::EightBit,
        backend,
        regions,
        ..EncodeSupport::default()
    };
    GpuInfo { encode, ..without(vendor, backend, NativeRuntime::Used) }
}

/// One GPU of `vendor` that records nothing: its runtime `native` (`Used` for a vendor without
/// a native SDK of ours, whose answer is no codec).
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
    use EncoderBackend::{Amf, Nvenc, Vpl};
    use NativeRuntime::{Missing, TooOld, Used};

    let none = "No hardware encoder on this graphics card.";
    let cases = [
        ("encoder-nvenc", gpu("NVIDIA", Nvenc, true), "Records through NVENC."),
        ("encoder-amf", gpu("AMD", Amf, true), "Records through AMF."),
        ("encoder-vpl", gpu("Intel", Vpl, false), "Records through oneVPL."),
        ("encoder-too-old", without("AMD", Amf, TooOld), "No encoder: update the graphics driver."),
        ("encoder-missing", without("Intel", Vpl, Missing), none),
        ("encoder-other", without("Qualcomm", Nvenc, Used), none),
    ];
    // Each pair has its own recorder, pipe, settings and app. Exercise the six
    // independent adapters concurrently without sharing the state of a previous one.
    std::thread::scope(|scope| {
        for pair in cases.chunks(2) {
            scope.spawn(move || {
                for (name, gpu, words) in pair {
                    check_adapter(name, gpu.clone(), words);
                }
            });
        }
    });
}

fn check_adapter(name: &str, gpu: GpuInfo, words: &str) {
    let (backend, regions) = (gpu.encode.backend, gpu.encode.regions);
    let records = gpu.encode.offered().next().is_some();
    let mut stage = started(name, gpu);
    assert!(says(&stage, words), "{name}: the Graphics card row says {words:?}");
    // No choice of the encoder anywhere.
    for choice in ["Encoder", "Automatic", "Media Foundation"] {
        assert!(!says(&stage, choice), "{name}: no {choice:?}");
    }
    assert!(!has(&stage, Role::RadioButton, "Automatic"), "{name}: no encoder choice");
    if records {
        assert_eq!(has(&stage, Role::Button, EDIT), regions, "{name}: the board's Edit");
        let reason = format!("Not with {} on this graphics card.", backend.label());
        assert_eq!(says(&stage, &reason), !regions, "{name}: why there is no board");
    }
    let is_shot = matches!(name, "encoder-nvenc" | "encoder-too-old" | "encoder-other");
    if is_shot && let Some(path) = shots::save(&mut stage.harness, name).unwrap() {
        assert!(path.is_file(), "{}", path.display());
    }
    stage.audit(name);
}
