//! The adapter a process decodes on and its vendor's backend.
//!
//! - **The adapter rule:** the settings' `general.gpu` when set and there, else DXGI's
//!   high-performance adapter (`bsp_gpu::AdapterChoice::of_setting`): the adapter that records,
//!   so "this GPU records it and plays it" is one adapter's answer. Each binary names its choice
//!   with [`select`] at its start and whenever the settings' GPU changes; every [`process`] after
//!   that decodes there. The adapter is looked up at the first [`process`] after a [`select`], off
//!   the UI thread, and kept until the next [`select`]. No second adapter is tried when the first
//!   refuses a clip.
//! - **The backend follows the vendor id alone:** `0x10de` NVDEC, `0x1002` AMF, `0x8086`
//!   oneVPL, every other vendor [`DecodeError::NoBackend`]. Nothing stands in.
//! - **Tests** (feature `test-support`): [`process`] answers the pattern backend, which decodes
//!   nothing (`pattern`), unless a test holds `test_support::hardware`, so every walkthrough
//!   stays hermetic without a GPU and no test opens a decoder it did not ask for.

use std::sync::{Arc, Mutex, PoisonError};

use bsp_gpu::{Adapter, AdapterChoice};
use bsp_model::control::FullChroma;
use bsp_model::settings::GpuChoice;

use crate::error::DecodeError;

/// NVIDIA's, AMD's and Intel's PCI vendor ids.
const NVIDIA: u32 = 0x10de;
const AMD: u32 = 0x1002;
const INTEL: u32 = 0x8086;

/// Whose decoder a [`Gpu`] runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// NVIDIA's NVDEC through `nvcuvid.dll`.
    Nvdec,
    /// AMD's AMF decoder component.
    Amf,
    /// Intel's oneVPL decoder.
    Vpl,
    /// The test backend: decodes nothing and draws each sample's index (`test_support`).
    #[cfg(any(test, feature = "test-support"))]
    Pattern,
}

impl Backend {
    /// The backend of a GPU with PCI vendor id `vendor`, if we have one.
    pub fn of_vendor(vendor: u32) -> Option<Self> {
        match vendor {
            NVIDIA => Some(Self::Nvdec),
            AMD => Some(Self::Amf),
            INTEL => Some(Self::Vpl),
            _ => None,
        }
    }
}

/// The adapter a process decodes on, and its vendor's backend. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Gpu(Arc<Facts>);

#[derive(Debug)]
struct Facts {
    name: String,
    luid: u64,
    driver: u64,
    backend: Backend,
    /// The pattern backend's own answer (`test_support`).
    #[cfg(any(test, feature = "test-support"))]
    pattern: crate::pattern::Plan,
}

impl Gpu {
    /// The adapter `choice` names and its backend.
    pub fn of(choice: AdapterChoice) -> Result<Self, DecodeError> {
        let adapter = Adapter::find(choice).map_err(|error| {
            tracing::warn!(%error, "decode: no adapter");
            DecodeError::NoAdapter
        })?;
        let info = adapter.info();
        let vendor = info.vendor;
        let backend = Backend::of_vendor(vendor).ok_or(DecodeError::NoBackend { vendor })?;
        Ok(Self(Arc::new(Facts {
            name: info.name.clone(),
            luid: info.luid,
            driver: info.driver,
            backend,
            #[cfg(any(test, feature = "test-support"))]
            pattern: crate::pattern::Plan::default(),
        })))
    }

    /// The pattern backend's GPU (`test_support`).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn pattern(plan: crate::pattern::Plan) -> Self {
        let name = "Pattern decoder".to_owned();
        Self(Arc::new(Facts { name, luid: 0, driver: 0, backend: Backend::Pattern, pattern: plan }))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn plan(&self) -> &crate::pattern::Plan {
        &self.0.pattern
    }

    pub fn backend(&self) -> Backend {
        self.0.backend
    }

    /// The adapter's name as DXGI gives it.
    pub fn name(&self) -> &str {
        &self.0.name
    }

    pub fn luid(&self) -> u64 {
        self.0.luid
    }

    /// The version of the adapter's user-mode driver (`bsp_gpu::AdapterInfo::driver`).
    pub fn driver(&self) -> u64 {
        self.0.driver
    }
}

/// The process's choice and the adapter it was looked up to (module doc).
struct Selection {
    choice: AdapterChoice,
    found: Option<Result<Gpu, DecodeError>>,
}

static SELECTION: Mutex<Selection> =
    Mutex::new(Selection { choice: AdapterChoice::HighPerformance, found: None });

/// Decode on the settings' `gpu`, or the high-performance adapter without one (module doc).
pub fn select(gpu: Option<&GpuChoice>) {
    let choice = AdapterChoice::of_setting(gpu);
    let mut selection = SELECTION.lock().unwrap_or_else(PoisonError::into_inner);
    if selection.choice != choice {
        *selection = Selection { choice, found: None };
    }
}

/// The adapter the process decodes on (module doc); the first call after a [`select`] looks it up.
pub fn process() -> Result<Gpu, DecodeError> {
    #[cfg(any(test, feature = "test-support"))]
    if !crate::pattern::hardware_held() {
        return Ok(Gpu::pattern(crate::pattern::Plan::default()));
    }
    let mut selection = SELECTION.lock().unwrap_or_else(PoisonError::into_inner);
    let Selection { choice, found } = &mut *selection;
    found.get_or_insert_with(|| Gpu::of(choice.clone())).clone()
}

/// What `gpu`'s decoder plays in 4:4:4, per codec, and the device's name: the recorder
/// records 4:4:4 only where this answer says the app plays it. Asked of the decoder itself, never
/// a table of GPU names; the app asks once per GPU and driver and keeps the answer
/// (`bsp_model::settings::Settings::playback`). Call it off the UI thread.
pub fn full_chroma(gpu: &Gpu) -> Result<(String, FullChroma), DecodeError> {
    match gpu.backend() {
        Backend::Nvdec => crate::platform::nvdec::full_chroma(gpu),
        Backend::Amf => crate::platform::amf::full_chroma(gpu),
        Backend::Vpl => crate::platform::vpl::full_chroma(gpu),
        #[cfg(any(test, feature = "test-support"))]
        Backend::Pattern => {
            let all = bsp_model::control::CodecSupport::TenBit;
            Ok((gpu.name().to_owned(), FullChroma { av1: all, hevc: all, h264: all }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_backend_follows_the_vendor_id_alone() {
        assert_eq!(Backend::of_vendor(0x10de), Some(Backend::Nvdec));
        assert_eq!(Backend::of_vendor(0x1002), Some(Backend::Amf));
        assert_eq!(Backend::of_vendor(0x8086), Some(Backend::Vpl));
        for other in [0x1414, 0x5143, 0x0000, 0x1ae0] {
            assert_eq!(Backend::of_vendor(other), None, "{other:#06x}");
        }
    }

    #[test]
    fn a_test_decodes_on_the_pattern_backend_unless_it_holds_the_hardware() {
        assert_eq!(process().map(|gpu| gpu.backend()), Ok(Backend::Pattern));
    }
}
