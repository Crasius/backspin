//! The Media Foundation AAC encoder MFT (`CLSID_AACMFTEncoder`, mfaacenc.dll, ships with
//! Windows), driven synchronously.
//!
//! Media types as documented (learn.microsoft.com, "AAC Encoder", 2022-08-23): input
//! `MFAudioFormat_PCM`, 16 bits, 48 kHz, 2 channels; output `MFAudioFormat_AAC` with the same
//! rate and channels, `MF_MT_AUDIO_AVG_BYTES_PER_SECOND` in {12000, 16000, 20000, 24000},
//! payload type 0 (raw `raw_data_block()`s, one AAC frame of 1024 samples per output sample),
//! profile level 0x29 (AAC Profile L2). After the output type is set, `MF_MT_USER_DATA` holds
//! the tail of `HEAACWAVEINFO` after its `WAVEFORMATEX` (12 bytes) followed by the
//! `AudioSpecificConfig`. Every input sample needs a time and a non-zero duration.
//!
//! One input sample with one 4 KiB buffer (1024 frames) and, unless the MFT allocates its own,
//! one output sample are made at construction and reused for every call: after
//! `ProcessOutput` reports `MF_E_TRANSFORM_NEED_MORE_INPUT`, the MFT has consumed the input
//! sample, so the next write into it is safe.

use std::marker::PhantomData;
use std::mem::ManuallyDrop;

use windows::Win32::Media::MediaFoundation::{
    AACMFTEncoder, IMFMediaBuffer, IMFMediaType, IMFSample, IMFTransform,
    MF_E_TRANSFORM_NEED_MORE_INPUT, MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION,
    MF_MT_AAC_PAYLOAD_TYPE, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_MT_USER_DATA, MF_VERSION, MFAudioFormat_AAC,
    MFAudioFormat_PCM, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Audio,
    MFSTARTUP_LITE, MFShutdown, MFStartup, MFT_MESSAGE_COMMAND_DRAIN,
    MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
    MFT_OUTPUT_STREAM_PROVIDES_SAMPLES,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows_core::GUID;

use super::com::Apartment;
use super::os_error;
use crate::error::AudioError;

/// Frames per input sample: one AAC frame.
pub(crate) const INPUT_FRAMES: usize = 1024;
/// Bytes of one 16-bit stereo frame.
pub(crate) const PCM_FRAME_BYTES: usize = 4;
/// The largest AAC-LC frame of two channels is 2 × 6144 bits = 1536 bytes (ISO/IEC 14496-3).
const OUTPUT_BYTES_MIN: u32 = 2048;
/// The `HEAACWAVEINFO` fields after its `WAVEFORMATEX`, before the `AudioSpecificConfig`.
const HEAAC_INFO_BYTES: usize = 12;
/// `E_UNEXPECTED`, for a media type without an `AudioSpecificConfig`.
const E_UNEXPECTED: u32 = 0x8000_FFFF;

/// The encoder MFT with its reused samples. Not `Send`: COM objects of this thread's
/// apartment, so the owner creates it on the thread that encodes. Fields drop in order: the
/// COM objects before the MF runtime before the apartment.
pub(crate) struct MfAac {
    transform: IMFTransform,
    input: IMFSample,
    input_buffer: IMFMediaBuffer,
    output: Option<(IMFSample, IMFMediaBuffer)>,
    asc: Vec<u8>,
    _runtime: MfRuntime,
    _apartment: Apartment,
}

impl MfAac {
    /// An encoder for 48 kHz stereo at `bytes_per_second` (one of the documented values).
    pub(crate) fn new(bytes_per_second: u32) -> Result<Self, AudioError> {
        let apartment = Apartment::enter()?;
        let runtime = MfRuntime::start()?;
        // SAFETY: an in-process CLSID registered by Windows; no aggregation.
        let transform: IMFTransform =
            unsafe { CoCreateInstance(&AACMFTEncoder, None, CLSCTX_INPROC_SERVER) }
                .map_err(os_error("CoCreateInstance(CLSID_AACMFTEncoder)"))?;
        let output_type = audio_type(
            &MFAudioFormat_AAC,
            &[
                (MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes_per_second),
                (MF_MT_AAC_PAYLOAD_TYPE, 0),
                (MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29),
            ],
        )?;
        // SAFETY: stream 0 exists; the type is a live media type.
        unsafe { transform.SetOutputType(0, &output_type, 0) }
            .map_err(os_error("IMFTransform::SetOutputType"))?;
        let input_type = audio_type(
            &MFAudioFormat_PCM,
            &[(MF_MT_AUDIO_BLOCK_ALIGNMENT, 4), (MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 192_000)],
        )?;
        // SAFETY: as above.
        unsafe { transform.SetInputType(0, &input_type, 0) }
            .map_err(os_error("IMFTransform::SetInputType"))?;
        let asc = audio_specific_config(&transform)?;
        // SAFETY: stream 0 exists.
        let info = unsafe { transform.GetOutputStreamInfo(0) }
            .map_err(os_error("IMFTransform::GetOutputStreamInfo"))?;
        let provides = info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0.cast_unsigned() != 0;
        let output = if provides {
            None
        } else {
            Some(sample_with_buffer(info.cbSize.max(OUTPUT_BYTES_MIN))?)
        };
        let input_bytes = u32::try_from(INPUT_FRAMES * PCM_FRAME_BYTES).unwrap_or(u32::MAX);
        let (input, input_buffer) = sample_with_buffer(input_bytes)?;
        for message in [MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM] {
            // SAFETY: notification messages take no parameter.
            unsafe { transform.ProcessMessage(message, 0) }
                .map_err(os_error("IMFTransform::ProcessMessage"))?;
        }
        Ok(Self {
            transform,
            input,
            input_buffer,
            output,
            asc,
            _runtime: runtime,
            _apartment: apartment,
        })
    }

    /// The `AudioSpecificConfig` the encoder reported.
    pub(crate) fn asc(&self) -> &[u8] {
        &self.asc
    }

    /// Feeds one input sample: `fill` writes up to [`INPUT_FRAMES`] 16-bit stereo frames into
    /// the buffer and returns the bytes it wrote; `out` gets every AAC frame that completes.
    pub(crate) fn feed(
        &mut self,
        time_hns: i64,
        duration_hns: i64,
        fill: impl FnOnce(&mut [u8]) -> usize,
        out: &mut impl FnMut(&[u8]),
    ) -> Result<(), AudioError> {
        let written = with_locked(&self.input_buffer, |bytes, _| fill(bytes))?;
        let length = u32::try_from(written).unwrap_or(u32::MAX);
        // SAFETY: `length` is at most the buffer's capacity (`fill` wrote into that slice).
        unsafe { self.input_buffer.SetCurrentLength(length) }
            .map_err(os_error("IMFMediaBuffer::SetCurrentLength"))?;
        // SAFETY: plain attribute setters on our own sample.
        unsafe { self.input.SetSampleTime(time_hns) }.map_err(os_error("SetSampleTime"))?;
        // SAFETY: as above; the duration is non-zero, which the encoder requires.
        unsafe { self.input.SetSampleDuration(duration_hns.max(1)) }
            .map_err(os_error("SetSampleDuration"))?;
        // SAFETY: stream 0; the MFT holds the sample until the drain below consumed it.
        unsafe { self.transform.ProcessInput(0, &self.input, 0) }
            .map_err(os_error("IMFTransform::ProcessInput"))?;
        self.pull(out)
    }

    /// Flushes the frames the encoder still holds (the end of the stream).
    pub(crate) fn drain(&mut self, out: &mut impl FnMut(&[u8])) -> Result<(), AudioError> {
        // SAFETY: the drain command takes no parameter.
        unsafe { self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0) }
            .map_err(os_error("IMFTransform::ProcessMessage(DRAIN)"))?;
        self.pull(out)
    }

    /// Collects output until the encoder asks for more input.
    fn pull(&mut self, out: &mut impl FnMut(&[u8])) -> Result<(), AudioError> {
        loop {
            if let Some((_, buffer)) = &self.output {
                // SAFETY: zero is within every buffer's capacity.
                unsafe { buffer.SetCurrentLength(0) }
                    .map_err(os_error("IMFMediaBuffer::SetCurrentLength"))?;
            }
            let mut slots = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(self.output.as_ref().map(|(s, _)| s.clone())),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0_u32;
            // SAFETY: one output stream; the slot holds an AddRef'd sample (or none when the
            // MFT provides it) and both interface fields are reclaimed right after the call.
            let result = unsafe { self.transform.ProcessOutput(0, &mut slots, &raw mut status) };
            let [slot] = slots;
            let sample = ManuallyDrop::into_inner(slot.pSample);
            drop(ManuallyDrop::into_inner(slot.pEvents));
            match result {
                Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                Err(error) => return Err(os_error("IMFTransform::ProcessOutput")(error)),
                Ok(()) => {}
            }
            let Some(sample) = sample else {
                return Err(AudioError::Os {
                    call: "ProcessOutput gave no sample",
                    hresult: E_UNEXPECTED,
                });
            };
            // SAFETY: a live sample; for our one-buffer sample this returns that buffer.
            let buffer = unsafe { sample.ConvertToContiguousBuffer() }
                .map_err(os_error("IMFSample::ConvertToContiguousBuffer"))?;
            with_locked(&buffer, |bytes, current| {
                if let Some(frame) = bytes.get(..current).filter(|f| !f.is_empty()) {
                    out(frame);
                }
            })?;
        }
    }
}

/// Media Foundation's process-wide startup, counted by MF and undone on drop.
struct MfRuntime(PhantomData<*const ()>);

impl MfRuntime {
    fn start() -> Result<Self, AudioError> {
        // SAFETY: plain startup call; balanced by MFShutdown in Drop.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }.map_err(os_error("MFStartup"))?;
        Ok(Self(PhantomData))
    }
}

impl Drop for MfRuntime {
    fn drop(&mut self) {
        // SAFETY: balances the MFStartup of `start`.
        if let Err(error) = unsafe { MFShutdown() } {
            tracing::warn!("MFShutdown failed: {error}");
        }
    }
}

/// A 16-bit, 48 kHz, stereo audio media type of `subtype` with `extra` attributes.
fn audio_type(subtype: &GUID, extra: &[(GUID, u32)]) -> Result<IMFMediaType, AudioError> {
    // SAFETY: creates an empty media type.
    let media_type = unsafe { MFCreateMediaType() }.map_err(os_error("MFCreateMediaType"))?;
    // SAFETY: GUID attribute setters on our own media type with valid GUID pointers.
    unsafe { media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio) }
        .map_err(os_error("IMFAttributes::SetGUID"))?;
    // SAFETY: as above.
    unsafe { media_type.SetGUID(&MF_MT_SUBTYPE, subtype) }
        .map_err(os_error("IMFAttributes::SetGUID"))?;
    let common = [
        (MF_MT_AUDIO_BITS_PER_SAMPLE, 16),
        (MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000),
        (MF_MT_AUDIO_NUM_CHANNELS, 2),
    ];
    for (key, value) in common.iter().chain(extra) {
        // SAFETY: a UINT32 attribute setter with a valid key pointer.
        unsafe { media_type.SetUINT32(key, *value) }
            .map_err(os_error("IMFAttributes::SetUINT32"))?;
    }
    Ok(media_type)
}

/// The `AudioSpecificConfig` from the output type's `MF_MT_USER_DATA`.
fn audio_specific_config(transform: &IMFTransform) -> Result<Vec<u8>, AudioError> {
    // SAFETY: stream 0 has an output type (set before this call).
    let current = unsafe { transform.GetOutputCurrentType(0) }
        .map_err(os_error("IMFTransform::GetOutputCurrentType"))?;
    // SAFETY: a blob size query with a valid key pointer.
    let size = unsafe { current.GetBlobSize(&MF_MT_USER_DATA) }
        .map_err(os_error("IMFAttributes::GetBlobSize"))?;
    let mut blob = vec![0_u8; usize::try_from(size).unwrap_or(0)];
    // SAFETY: the slice is exactly the blob's size.
    unsafe { current.GetBlob(&MF_MT_USER_DATA, &mut blob, None) }
        .map_err(os_error("IMFAttributes::GetBlob"))?;
    match blob.get(HEAAC_INFO_BYTES..) {
        Some(asc) if !asc.is_empty() => Ok(asc.to_vec()),
        _ => Err(AudioError::Os {
            call: "MF_MT_USER_DATA without AudioSpecificConfig",
            hresult: E_UNEXPECTED,
        }),
    }
}

/// A sample holding one memory buffer of `bytes` bytes.
fn sample_with_buffer(bytes: u32) -> Result<(IMFSample, IMFMediaBuffer), AudioError> {
    // SAFETY: creates an empty sample.
    let sample = unsafe { MFCreateSample() }.map_err(os_error("MFCreateSample"))?;
    // SAFETY: creates a buffer of the given capacity.
    let buffer =
        unsafe { MFCreateMemoryBuffer(bytes) }.map_err(os_error("MFCreateMemoryBuffer"))?;
    // SAFETY: both objects are live; the sample takes its own reference to the buffer.
    unsafe { sample.AddBuffer(&buffer) }.map_err(os_error("IMFSample::AddBuffer"))?;
    Ok((sample, buffer))
}

/// Runs `f` on the buffer's memory (its whole capacity, and the current length).
fn with_locked<R>(
    buffer: &IMFMediaBuffer,
    f: impl FnOnce(&mut [u8], usize) -> R,
) -> Result<R, AudioError> {
    let mut data = std::ptr::null_mut();
    let (mut capacity, mut current) = (0_u32, 0_u32);
    // SAFETY: valid out pointers; the lock is released below on every path.
    unsafe { buffer.Lock(&raw mut data, Some(&raw mut capacity), Some(&raw mut current)) }
        .map_err(os_error("IMFMediaBuffer::Lock"))?;
    let result = if data.is_null() {
        None
    } else {
        let len = usize::try_from(capacity).unwrap_or(0);
        // SAFETY: Lock returned `capacity` writable bytes at `data`, valid until Unlock, and no
        // other reference to them exists while the buffer is locked.
        let bytes = unsafe { std::slice::from_raw_parts_mut(data, len) };
        Some(f(bytes, usize::try_from(current).unwrap_or(0).min(len)))
    };
    // SAFETY: balances the Lock above.
    unsafe { buffer.Unlock() }.map_err(os_error("IMFMediaBuffer::Unlock"))?;
    result.ok_or(AudioError::Os {
        call: "IMFMediaBuffer::Lock gave no memory",
        hresult: E_UNEXPECTED,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_encoder_accepts_the_documented_bitrates_and_refuses_off_grid_ones() {
        let accepted: Vec<u32> = [8_000, 12_000, 16_000, 20_000, 24_000, 28_000, 32_000, 40_000]
            .into_iter()
            .filter(|&bytes| MfAac::new(bytes).is_ok())
            .collect();
        eprintln!("accepted bytes per second: {accepted:?}");
        // The documented four. Windows 11 build 26300 also took 32 000 and 40 000 (256 and
        // 320 kbps), which the documentation does not list; `AacBitrate` keeps to the four.
        for documented in [12_000, 16_000, 20_000, 24_000] {
            assert!(accepted.contains(&documented), "{documented} B/s");
        }
        assert!(!accepted.contains(&8_000) && !accepted.contains(&28_000), "{accepted:?}");
    }

    #[test]
    fn the_audio_specific_config_is_aac_lc_48k_stereo() {
        // 5 bits object type 2 (LC), 4 bits frequency index 3 (48 kHz), 4 bits channels 2.
        assert_eq!(MfAac::new(24_000).unwrap().asc(), [0x11, 0x90]);
    }
}
