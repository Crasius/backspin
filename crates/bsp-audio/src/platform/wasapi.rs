//! WASAPI capture streams: process loopback (the game's tree, or everything but it), endpoint
//! loopback (the whole PC sound) and capture endpoints (the microphone), event-driven in shared
//! mode.
//!
//! - **Process loopback** streams get their client from `super::activation`. The virtual
//!   device has no mix format, so the stream asks for 48 kHz float stereo and lets the engine
//!   convert (`AUTOCONVERTPCM`).
//! - **Endpoint loopback** reads the mix of the default render endpoint of the console role
//!   (`eConsole`, the device Windows plays to), asked for the same 48 kHz float stereo: the
//!   engine's channel matrix folds a surround mix down instead of keeping only its front pair
//!   [docs: `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM`]. It follows a change of the default device the
//!   way a microphone without a device id does: each open asks for the default anew, and the old
//!   device's loss reopens the stream.
//! - **Endpoints** are opened by id or as the default capture endpoint of the communications
//!   role (`super::devices::DEFAULT_ROLE`), in their mix format.
//! - **Buffer.** One second (`BUFFER_HNS`): the thread wakes every device period (10 ms
//!   typically), and a late wake-up loses nothing until the second is full.

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient,
    IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, eCapture, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows_core::{GUID, HSTRING};

use super::activation::activate_process_loopback;
use super::devices::DEFAULT_ROLE;
use super::event::{Event, Reset, Wake, wait_either};
use super::os_error;
use crate::convert::{SourceFormat, WAVE_FORMAT_IEEE_FLOAT, WAVE_FORMAT_PCM};
use crate::error::AudioError;

/// The shared-mode buffer: one second in 100 ns units.
const BUFFER_HNS: i64 = 10_000_000;
/// `WAVE_FORMAT_EXTENSIBLE` (mmreg.h; `windows` has it in `Media::KernelStreaming`).
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
/// `KSDATAFORMAT_SUBTYPE_PCM` and `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT` (ksmedia.h): the format tag
/// in the first field of the base GUID.
const SUBTYPE_PCM: GUID = GUID::from_u128(0x0000_0001_0000_0010_8000_00aa_0038_9b71);
const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x0000_0003_0000_0010_8000_00aa_0038_9b71);
/// The extensible part after `WAVEFORMATEX` is 22 bytes.
const EXTENSIBLE_EXTRA: u16 = 22;

/// Which process tree a loopback stream hears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LoopbackTree {
    /// Only the target's tree (the game).
    Include,
    /// Everything except the target's tree (the other apps).
    Exclude,
}

/// One packet as WASAPI hands it out.
pub(crate) struct RawPacket<'a> {
    /// QPC time of the first frame in 100 ns units; 0 when the stream gave none.
    pub qpc_hns: u64,
    pub frames: u32,
    pub silent: bool,
    pub discontinuity: bool,
    pub timestamp_error: bool,
    /// The frames in the stream's format; empty for a silent packet.
    pub bytes: &'a [u8],
}

/// A started, event-driven capture stream. Stops on drop.
pub(crate) struct CaptureStream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    ready: Event,
    format: SourceFormat,
}

impl CaptureStream {
    /// A loopback stream of the process tree of `pid`, or of everything but it.
    pub(crate) fn process_loopback(pid: u32, tree: LoopbackTree) -> Result<Self, AudioError> {
        Self::loopback(activate_process_loopback(pid, tree)?)
    }

    /// A loopback stream of the default render endpoint: everything the PC plays, in one mix.
    pub(crate) fn whole_system() -> Result<Self, AudioError> {
        let enumerator = enumerator()?;
        // SAFETY: plain query of the default endpoint.
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(os_error("IMMDeviceEnumerator::GetDefaultAudioEndpoint(eRender)"))?;
        Self::loopback(activate(&device)?)
    }

    /// Starts a loopback `client` at 48 kHz float stereo, converted by the audio engine.
    fn loopback(client: IAudioClient) -> Result<Self, AudioError> {
        let format = SourceFormat::FLOAT_STEREO_48K;
        let wave = float_stereo_48k();
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        Self::start(client, flags, &raw const wave, format)
    }

    /// A stream of the capture endpoint `device` (an endpoint id), or of the default endpoint of
    /// the communications role (`super::devices::DEFAULT_ROLE`, the headset microphone).
    pub(crate) fn endpoint(device: Option<&str>) -> Result<Self, AudioError> {
        let enumerator = enumerator()?;
        let device = match device {
            // SAFETY: the id is a valid null-terminated wide string for the call.
            Some(id) => unsafe { enumerator.GetDevice(&HSTRING::from(id)) },
            // SAFETY: plain query of the default endpoint.
            None => unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, DEFAULT_ROLE) },
        }
        .map_err(os_error("IMMDeviceEnumerator::GetDevice"))?;
        let client = activate(&device)?;
        let mix = MixFormat::of(&client)?;
        let format = mix.source_format()?;
        Self::start(client, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, mix.0, format)
    }

    fn start(
        client: IAudioClient,
        flags: u32,
        wave: *const WAVEFORMATEX,
        format: SourceFormat,
    ) -> Result<Self, AudioError> {
        // SAFETY: `wave` points to a valid format for the length of the call; shared mode
        // takes a zero periodicity.
        unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER_HNS, 0, wave, None) }
            .map_err(os_error("IAudioClient::Initialize"))?;
        let ready = Event::new(Reset::Auto)?;
        // SAFETY: the event outlives the client (both are fields of `Self`, and Drop stops the
        // stream before either is released).
        unsafe { client.SetEventHandle(ready.handle()) }
            .map_err(os_error("IAudioClient::SetEventHandle"))?;
        // SAFETY: the client is initialised, so the capture service exists.
        let capture: IAudioCaptureClient =
            unsafe { client.GetService() }.map_err(os_error("IAudioClient::GetService"))?;
        // SAFETY: initialised and with its event set.
        unsafe { client.Start() }.map_err(os_error("IAudioClient::Start"))?;
        Ok(Self { client, capture, ready, format })
    }

    pub(crate) fn format(&self) -> SourceFormat {
        self.format
    }

    /// Waits for the next buffer event, the stop signal or the timeout.
    pub(crate) fn wait(&self, stop: &Event, timeout_ms: u32) -> Wake {
        wait_either(stop, &self.ready, timeout_ms)
    }

    /// Hands the next packet to `f`; `false` when none waits.
    pub(crate) fn read(&self, f: impl FnOnce(RawPacket<'_>)) -> Result<bool, AudioError> {
        // SAFETY: a started stream.
        let next = unsafe { self.capture.GetNextPacketSize() }
            .map_err(os_error("IAudioCaptureClient::GetNextPacketSize"))?;
        if next == 0 {
            return Ok(false);
        }
        let mut data = std::ptr::null_mut();
        let (mut frames, mut flags, mut qpc) = (0_u32, 0_u32, 0_u64);
        // SAFETY: valid out pointers; the packet is released below on every path that got one.
        unsafe {
            self.capture.GetBuffer(
                &raw mut data,
                &raw mut frames,
                &raw mut flags,
                None,
                Some(&raw mut qpc),
            )
        }
        .map_err(os_error("IAudioCaptureClient::GetBuffer"))?;
        if frames == 0 {
            return Ok(false);
        }
        let flag = |f: i32| flags & f.cast_unsigned() != 0;
        let silent = flag(AUDCLNT_BUFFERFLAGS_SILENT.0);
        let len = usize::try_from(frames).unwrap_or(0) * self.format.bytes_per_frame();
        let bytes: &[u8] = if silent || data.is_null() {
            &[]
        } else {
            // SAFETY: GetBuffer returned `frames` frames of the stream's format at `data`,
            // readable until ReleaseBuffer below; the slice does not outlive `f`.
            unsafe { std::slice::from_raw_parts(data, len) }
        };
        f(RawPacket {
            qpc_hns: qpc,
            frames,
            silent,
            discontinuity: flag(AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0),
            timestamp_error: flag(AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0),
            bytes,
        });
        // SAFETY: releases exactly the packet GetBuffer handed out.
        unsafe { self.capture.ReleaseBuffer(frames) }
            .map_err(os_error("IAudioCaptureClient::ReleaseBuffer"))?;
        Ok(true)
    }
}

impl Drop for CaptureStream {
    fn drop(&mut self) {
        // SAFETY: stopping a started (or already invalidated) stream is always allowed.
        if let Err(error) = unsafe { self.client.Stop() } {
            tracing::debug!("IAudioClient::Stop failed: {error}");
        }
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator, AudioError> {
    // SAFETY: an in-process CLSID registered by Windows; no aggregation.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .map_err(os_error("CoCreateInstance(MMDeviceEnumerator)"))
}

/// An unstarted, uninitialised client of `device`.
fn activate(device: &IMMDevice) -> Result<IAudioClient, AudioError> {
    // SAFETY: activation of IAudioClient without parameters.
    unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(os_error("IMMDevice::Activate"))
}

/// 48 kHz, 32-bit float, stereo.
pub(super) fn float_stereo_48k() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
        nChannels: 2,
        nSamplesPerSec: 48_000,
        nAvgBytesPerSec: 48_000 * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

/// An endpoint's mix format, allocated by the audio engine and freed on drop.
struct MixFormat(*mut WAVEFORMATEX);

impl MixFormat {
    fn of(client: &IAudioClient) -> Result<Self, AudioError> {
        // SAFETY: an activated client; the result is CoTaskMem memory owned by `Self`.
        let format =
            unsafe { client.GetMixFormat() }.map_err(os_error("IAudioClient::GetMixFormat"))?;
        if format.is_null() {
            return Err(AudioError::Os {
                call: "IAudioClient::GetMixFormat",
                hresult: 0x8000_4003,
            });
        }
        Ok(Self(format))
    }

    fn source_format(&self) -> Result<SourceFormat, AudioError> {
        // SAFETY: a valid WAVEFORMATEX from GetMixFormat; read unaligned because the struct is
        // packed.
        let base = unsafe { self.0.read_unaligned() };
        let mut tag = base.wFormatTag;
        if tag == WAVE_FORMAT_EXTENSIBLE && base.cbSize >= EXTENSIBLE_EXTRA {
            // SAFETY: cbSize says the extensible part follows; read unaligned as above.
            let extensible = unsafe { self.0.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() };
            let sub = extensible.SubFormat;
            tag = if sub == SUBTYPE_PCM {
                WAVE_FORMAT_PCM
            } else if sub == SUBTYPE_IEEE_FLOAT {
                WAVE_FORMAT_IEEE_FLOAT
            } else {
                tag
            };
        }
        let (channels, rate) = (base.nChannels, base.nSamplesPerSec);
        SourceFormat::from_wave(tag, channels, rate, base.wBitsPerSample, base.nBlockAlign)
    }
}

impl Drop for MixFormat {
    fn drop(&mut self) {
        // SAFETY: the pointer came from GetMixFormat (CoTaskMemAlloc) and is freed once.
        unsafe { CoTaskMemFree(Some(self.0.cast_const().cast())) };
    }
}
