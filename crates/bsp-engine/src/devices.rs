//! The devices the settings offer: capture endpoints for the microphone and GPUs with the codecs
//! their encoder offers.
//!
//! - **Microphones** come from bsp-audio's endpoint list, the communications default marked.
//! - **GPUs** come from bsp-gpu's adapter list, the one the recorder takes when the settings name
//!   none marked (`GpuInfo::is_default`). Which backend records on one and which codecs it
//!   encodes is asked once per adapter (`bsp_encode::encode_support`, the vendor's native SDK;
//!   for NVENC a session that is opened, asked and closed without an encoder) and cached
//!   for the engine's life. The adapter a session runs on is not asked again (encoder sessions
//!   are a shared resource the game's stream may need): it reports what the session asked at its
//!   start ([`EncoderHealth::support`]).
//! - **The codec test**'s verdicts are the recorder's ([`Devices::set_tested`]); they are laid over
//!   each answer when it is given, so a new one counts for the list and for the next session.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use bsp_gpu::{Adapter, AdapterChoice, AdapterInfo, GpuDevice, GpuError};
use bsp_model::control::codec_test::TestedGpu;
use bsp_model::control::{DeviceInfo, EncodeSupport, GpuInfo};
use bsp_model::settings::GpuChoice;

use crate::frame::encode::EncoderHealth;

#[derive(Default)]
pub(crate) struct Devices {
    encode: Mutex<HashMap<u64, EncodeSupport>>,
    /// The adapter of the running session and its encoder's state.
    active: Mutex<Option<(u64, Arc<EncoderHealth>)>>,
    /// Bounded by the GPUs this PC ever had, one entry each.
    tested: Mutex<Vec<TestedGpu>>,
}

/// The name and the driver version of the GPU the recorder records on with the settings' `gpu`,
/// without opening a device on it.
///
/// # Errors
///
/// When Windows names no such hardware adapter.
pub fn recording_gpu(gpu: Option<&GpuChoice>) -> Result<(String, u64), GpuError> {
    let adapter = Adapter::find(AdapterChoice::of_setting(gpu))?;
    Ok((adapter.info().name.clone(), adapter.info().driver))
}

/// The capture endpoints the microphone setting can choose.
pub(crate) fn audio() -> Vec<DeviceInfo> {
    bsp_audio::list_capture_devices().unwrap_or_else(|error| {
        tracing::warn!("the capture endpoints could not be listed: {error}");
        Vec::new()
    })
}

impl Devices {
    pub(crate) fn gpus(&self) -> Vec<GpuInfo> {
        let adapters = bsp_gpu::list_adapters().unwrap_or_else(|error| {
            tracing::warn!("the GPUs could not be listed: {error}");
            Vec::new()
        });
        let default = Adapter::find(AdapterChoice::of_setting(None))
            .map(|adapter| adapter.info().luid)
            .map_err(|error| tracing::warn!("the high-performance GPU is not known: {error}"))
            .ok();
        let active = self.active.lock().unwrap_or_else(PoisonError::into_inner).clone();
        adapters
            .into_iter()
            .map(|adapter| {
                let asked = match &active {
                    Some((luid, health)) if *luid == adapter.luid => health.support(),
                    _ => self.probe(adapter.luid),
                };
                let encode = self.with_tests(asked, &adapter);
                GpuInfo {
                    luid: adapter.luid,
                    name: adapter.name,
                    dedicated_memory: adapter.dedicated_memory,
                    driver: adapter.driver,
                    encode,
                    is_default: default == Some(adapter.luid),
                }
            })
            .collect()
    }

    /// The session on `luid` started (`Some`) or stopped (`None`).
    pub(crate) fn set_active(&self, active: Option<(u64, Arc<EncoderHealth>)>) {
        *self.active.lock().unwrap_or_else(PoisonError::into_inner) = active;
    }

    /// What the recorder's codec test found so far.
    pub(crate) fn set_tested(&self, tested: &[TestedGpu]) {
        tested.clone_into(&mut self.tested.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// `asked`, the answer of `adapter`'s encoder, with what the codec test found there.
    pub(crate) fn with_tests(&self, asked: EncodeSupport, adapter: &AdapterInfo) -> EncodeSupport {
        let known = self.tested.lock().unwrap_or_else(PoisonError::into_inner);
        let tests = TestedGpu::tests_of(&known, &adapter.name, adapter.driver);
        EncodeSupport { tests, ..asked }
    }

    fn probe(&self, luid: u64) -> EncodeSupport {
        // Held across the probe: a second caller waits for the answer instead of probing again.
        let mut known = self.encode.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(support) = known.get(&luid) {
            return *support;
        }
        let asked = GpuDevice::new(AdapterChoice::Luid(luid))
            .map_err(|error| error.to_string())
            .and_then(|device| asked_of(&device).map_err(|error| error.to_string()));
        let support = asked.unwrap_or_else(|error| {
            tracing::info!("no hardware encoder on adapter {luid:#x}: {error:?}");
            EncodeSupport::default()
        });
        known.insert(luid, support);
        support
    }
}

/// What the encoder of `device` offers, through its vendor's native SDK.
pub(crate) fn asked_of(device: &GpuDevice) -> Result<EncodeSupport, bsp_encode::EncodeError> {
    bsp_encode::encode_support(device.device())
}
