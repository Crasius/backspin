//! The list of active capture endpoints, for the microphone choice in the settings.
//!
//! The default is the default capture endpoint of the communications role (`eCommunications`):
//! the headset microphone voice apps use, which is what `CaptureSource::Microphone { device:
//! None }` opens (`super::wasapi`, [`DEFAULT_ROLE`]).

use bsp_model::control::DeviceInfo;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, ERole, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture,
    eCommunications,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::Win32::System::Variant::VT_LPWSTR;

use super::com::Apartment;
use super::os_error;
use crate::error::AudioError;

/// The role whose default capture endpoint a microphone track without a device id opens.
pub(crate) const DEFAULT_ROLE: ERole = eCommunications;

/// The active capture endpoints: id (for `AudioSettings::microphone_device`), name and whether it
/// is the default of the communications role (`DEFAULT_ROLE`). Reads names only; opens no
/// stream.
pub fn list_capture_devices() -> Result<Vec<DeviceInfo>, AudioError> {
    let _apartment = Apartment::enter()?;
    // SAFETY: an in-process CLSID registered by Windows; no aggregation.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(os_error("CoCreateInstance(MMDeviceEnumerator)"))?;
    // SAFETY: a plain query of the default endpoint. Without any capture endpoint it fails, and
    // then no entry is the default.
    let default = unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, DEFAULT_ROLE) }
        .ok()
        .and_then(|device| device_id(&device).ok());
    // SAFETY: a plain enumeration query.
    let collection = unsafe { enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) }
        .map_err(os_error("IMMDeviceEnumerator::EnumAudioEndpoints"))?;
    // SAFETY: a live collection.
    let count =
        unsafe { collection.GetCount() }.map_err(os_error("IMMDeviceCollection::GetCount"))?;
    let mut devices = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
    for index in 0..count {
        // SAFETY: the index is below the count.
        let device =
            unsafe { collection.Item(index) }.map_err(os_error("IMMDeviceCollection::Item"))?;
        let id = device_id(&device)?;
        let name = friendly_name(&device).unwrap_or_else(|| id.clone());
        let is_default = default.as_deref() == Some(id.as_str());
        devices.push(DeviceInfo { id, name, is_default });
    }
    Ok(devices)
}

fn device_id(device: &IMMDevice) -> Result<String, AudioError> {
    // SAFETY: a live device; the string is CoTaskMem memory freed below.
    let raw = unsafe { device.GetId() }.map_err(os_error("IMMDevice::GetId"))?;
    // SAFETY: GetId returned a valid null-terminated wide string.
    let id = unsafe { raw.to_string() };
    // SAFETY: frees the string GetId allocated, once.
    unsafe { CoTaskMemFree(Some(raw.0.cast_const().cast())) };
    id.map_err(|_| AudioError::Os {
        call: "IMMDevice::GetId returned invalid UTF-16",
        hresult: 0x8007_000D,
    })
}

/// The endpoint's friendly name ("Microphone (USB Audio)"); `None` when it has none.
fn friendly_name(device: &IMMDevice) -> Option<String> {
    // SAFETY: a live device, read access only.
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.ok()?;
    // SAFETY: a valid key pointer. `value` owns what GetValue allocated: `windows` implements
    // Drop for PROPVARIANT as PropVariantClear, so it is freed once, when `value` drops.
    let value = unsafe { store.GetValue(&PKEY_Device_FriendlyName) }.ok()?;
    // SAFETY: every PROPVARIANT starts with its tagged part (type tag, then the value union).
    let tagged = unsafe { &value.Anonymous.Anonymous };
    if tagged.vt != VT_LPWSTR {
        return None;
    }
    // SAFETY: the tag says the union holds a wide string pointer.
    let text = unsafe { tagged.Anonymous.pwszVal };
    if text.is_null() {
        return None;
    }
    // SAFETY: a null-terminated wide string owned by `value`, which lives to the end of the fn.
    unsafe { text.to_string() }.ok()
}
