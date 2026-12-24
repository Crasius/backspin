//! The adapter of the engine's GPU tests, from one variable of the test run; no shipped
//! code reads it. The adapter's vendor decides the encoder (`bsp_encode::encode_support`).
//!
//! - `BSP_E2E_GPU`: `nvidia`, `amd` or `intel`, the first adapter of that vendor. Unset, every
//!   check runs on the high-performance adapter, the engine's without a chosen GPU as the
//!   recorder does.
//!
//! A value the module does not know fails the test at once, so a typo never runs the default.

use bsp_gpu::AdapterChoice;
use bsp_model::settings::Settings;

const GPU: &str = "BSP_E2E_GPU";

/// The PCI vendor id `BSP_E2E_GPU` names, `None` when it is unset.
fn vendor() -> Option<u32> {
    let name = std::env::var(GPU).ok()?;
    Some(match name.as_str() {
        "nvidia" => 0x10de,
        "amd" => 0x1002,
        "intel" => 0x8086,
        other => panic!("{GPU}={other}: expected nvidia, amd or intel"),
    })
}

/// The LUID of the first adapter of the vendor `BSP_E2E_GPU` names, `None` when it is unset.
fn luid() -> Option<u64> {
    let vendor = vendor()?;
    let adapters = bsp_gpu::list_adapters().expect("the adapters list");
    let adapter = adapters.iter().find(|adapter| adapter.vendor == vendor);
    Some(adapter.unwrap_or_else(|| panic!("{GPU}: no adapter of vendor {vendor:#06x}")).luid)
}

/// The LUID of the adapter `BSP_E2E_GPU` names, else `default`: the adapter whose counters a
/// check reads is the one its engine records on.
pub(crate) fn luid_or(default: u64) -> u64 {
    luid().unwrap_or(default)
}

/// The LUID of the adapter an engine without a chosen GPU records on.
pub(crate) fn default_luid() -> u64 {
    let adapter = bsp_gpu::Adapter::find(AdapterChoice::of_setting(None));
    adapter.expect("the high-performance adapter").info().luid
}

/// The adapter a test that makes its own device uses: the one `BSP_E2E_GPU` names, else the
/// high-performance adapter.
pub(crate) fn adapter() -> AdapterChoice {
    luid().map_or(AdapterChoice::HighPerformance, AdapterChoice::Luid)
}

/// Sets the run's adapter in an engine check's settings (`general.gpu`); unset, it leaves them as
/// they are.
pub(crate) fn apply(settings: &mut Settings) {
    if let Some(luid) = luid() {
        settings.general.gpu = Some(luid.into());
    }
}
