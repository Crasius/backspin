//! The Win32, COM, WASAPI and Media Foundation calls of the crate, each behind a safe function
//! (RS-DONT-03). COM interfaces and raw pointers stay in this module; the rest of the crate sees
//! byte slices, [`crate::SourceFormat`]s and [`crate::AudioError`]s.
//!
//! - `com`: the COM apartment guard every thread that calls COM holds.
//! - `event`: Win32 events for the event-driven streams and the stop signal.
//! - `mmcss`: the MMCSS "Audio" task of the capture threads.
//! - `activation`: process-loopback activation and the lifetime of its parameters.
//! - `wasapi`: loopback and endpoint streams, packet reads.
//! - `devices`: the capture endpoint list for the settings.
//! - `mf`: the Media Foundation AAC encoder MFT.
#![expect(
    unsafe_code,
    reason = "WASAPI, Media Foundation, COM and Win32 event calls; each block is one documented call"
)]

mod activation;
pub(crate) mod com;
pub(crate) mod devices;
pub(crate) mod event;
pub(crate) mod mf;
pub(crate) mod mmcss;
#[cfg(test)]
pub(crate) mod tone;
pub(crate) mod wasapi;

use windows::Win32::Media::Audio::{
    AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_RESOURCES_INVALIDATED, AUDCLNT_E_SERVICE_NOT_RUNNING,
};

use crate::error::AudioError;

/// Maps a failed call to the crate's error: device loss becomes [`AudioError::DeviceLost`].
fn os_error(call: &'static str) -> impl Fn(windows_core::Error) -> AudioError {
    move |error| {
        let code = error.code();
        let lost = [
            AUDCLNT_E_DEVICE_INVALIDATED,
            AUDCLNT_E_SERVICE_NOT_RUNNING,
            AUDCLNT_E_RESOURCES_INVALIDATED,
        ];
        if lost.contains(&code) {
            return AudioError::DeviceLost;
        }
        AudioError::Os { call, hresult: u32::from_ne_bytes(code.0.to_ne_bytes()) }
    }
}
