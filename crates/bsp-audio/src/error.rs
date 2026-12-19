//! The one error type of the crate. Platform failures carry the call that failed and its
//! HRESULT, so a log line names the step without a debugger; device loss has its own variant
//! because the capture thread recovers from it instead of giving up (PL-09).

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AudioError {
    /// A Win32, COM, WASAPI or Media Foundation call failed.
    #[error("{call} failed with HRESULT {hresult:#010x}")]
    Os { call: &'static str, hresult: u32 },
    /// The device was removed, disabled or the audio service restarted
    /// (`AUDCLNT_E_DEVICE_INVALIDATED`, `AUDCLNT_E_SERVICE_NOT_RUNNING`,
    /// `AUDCLNT_E_RESOURCES_INVALIDATED`).
    #[error("the audio device was removed or the audio service restarted")]
    DeviceLost,
    /// The device's capture format is one this crate does not decode.
    #[error(
        "unsupported capture format: tag {tag:#06x}, {bits} bits, {channels} channels, {rate} Hz"
    )]
    UnsupportedFormat { tag: u16, bits: u16, channels: u16, rate: u32 },
    /// No resampler exists for this source rate (zero, or a ratio to 48 kHz with too many
    /// phases).
    #[error("no resampler for {0} Hz")]
    UnsupportedRate(u32),
    /// Process loopback could not be activated: this Windows has no process loopback (before
    /// Windows 10 build 20348) or refuses it. The game track then records the whole PC sound
    /// (`CaptureSource::WholeSystem`).
    #[error("process loopback is not available: {call} failed with HRESULT {hresult:#010x}")]
    LoopbackUnavailable { call: &'static str, hresult: u32 },
    /// `ActivateAudioInterfaceAsync` did not call back in time.
    #[error("process loopback activation did not complete within {0} ms")]
    ActivationTimeout(u32),
    /// The capture thread could not be spawned or ended before it reported its start.
    #[error("the capture thread failed to start: {0}")]
    Thread(String),
}
