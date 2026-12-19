//! A test-only WASAPI render stream that plays a sine on the default output device, so the
//! loopback test has something of its own process to hear. Its level is set by the test, which
//! is run by hand (automated runs never play sound on the real device, rule `testing`).

use std::f64::consts::TAU;
use std::sync::Arc;
use std::thread::JoinHandle;

use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient,
    IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};

use super::com::Apartment;
use super::event::{Event, Reset, Wake, wait_either};
use super::os_error;
use super::wasapi::float_stereo_48k;
use crate::error::AudioError;

/// 200 ms of render buffer.
const BUFFER_HNS: i64 = 2_000_000;
/// One frame of float stereo.
const FRAME_BYTES: usize = 8;

/// Plays a sine until dropped.
pub(crate) struct TonePlayer {
    stop: Arc<Event>,
    thread: Option<JoinHandle<Result<(), AudioError>>>,
}

impl TonePlayer {
    pub(crate) fn start(frequency: f64, amplitude: f64) -> Result<Self, AudioError> {
        let stop = Arc::new(Event::new(Reset::Manual)?);
        let signal = Arc::clone(&stop);
        let thread = std::thread::spawn(move || render(&signal, frequency, amplitude));
        Ok(Self { stop, thread: Some(thread) })
    }

    /// Stops the tone and returns the render thread's result.
    pub(crate) fn finish(mut self) -> Result<(), AudioError> {
        self.stop.set();
        self.thread.take().map_or(Ok(()), |thread| {
            thread.join().map_err(|_| AudioError::Thread("the tone thread panicked".to_owned()))?
        })
    }
}

impl Drop for TonePlayer {
    fn drop(&mut self) {
        self.stop.set();
        if let Some(thread) = self.thread.take()
            && !matches!(thread.join(), Ok(Ok(())))
        {
            tracing::warn!("the test tone thread failed");
        }
    }
}

fn render(stop: &Event, frequency: f64, amplitude: f64) -> Result<(), AudioError> {
    let _apartment = Apartment::enter()?;
    // SAFETY: an in-process CLSID registered by Windows; no aggregation.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(os_error("CoCreateInstance(MMDeviceEnumerator)"))?;
    // SAFETY: plain query of the default render endpoint.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
        .map_err(os_error("GetDefaultAudioEndpoint"))?;
    // SAFETY: activation of IAudioClient without parameters.
    let client: IAudioClient =
        unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(os_error("IMMDevice::Activate"))?;
    let wave = float_stereo_48k();
    let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    // SAFETY: a valid format for the length of the call; shared mode, zero periodicity.
    unsafe {
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER_HNS, 0, &raw const wave, None)
    }
    .map_err(os_error("IAudioClient::Initialize"))?;
    let ready = Event::new(Reset::Auto)?;
    // SAFETY: the event outlives the stream (dropped after Stop below).
    unsafe { client.SetEventHandle(ready.handle()) }.map_err(os_error("SetEventHandle"))?;
    // SAFETY: an initialised client has the render service.
    let output: IAudioRenderClient =
        unsafe { client.GetService() }.map_err(os_error("IAudioClient::GetService"))?;
    // SAFETY: an initialised client.
    let size = unsafe { client.GetBufferSize() }.map_err(os_error("GetBufferSize"))?;
    let mut tone = Tone { frame: 0, step: TAU * frequency / 48_000.0, amplitude };
    tone.write(&client, &output, size)?;
    // SAFETY: initialised, with its event set and its buffer filled.
    unsafe { client.Start() }.map_err(os_error("IAudioClient::Start"))?;
    while matches!(wait_either(stop, &ready, 100), Wake::Second | Wake::Timeout) {
        tone.write(&client, &output, size)?;
    }
    // SAFETY: a started stream.
    unsafe { client.Stop() }.map_err(os_error("IAudioClient::Stop"))
}

struct Tone {
    frame: u64,
    step: f64,
    amplitude: f64,
}

impl Tone {
    /// Fills the free part of the render buffer.
    #[expect(clippy::cast_precision_loss, reason = "frame counts of a test tone")]
    #[expect(clippy::cast_possible_truncation, reason = "samples are written as f32")]
    fn write(
        &mut self,
        client: &IAudioClient,
        output: &IAudioRenderClient,
        size: u32,
    ) -> Result<(), AudioError> {
        // SAFETY: an initialised client.
        let padding =
            unsafe { client.GetCurrentPadding() }.map_err(os_error("GetCurrentPadding"))?;
        let free = size.saturating_sub(padding);
        if free == 0 {
            return Ok(());
        }
        // SAFETY: requests at most the free part of the buffer.
        let data =
            unsafe { output.GetBuffer(free) }.map_err(os_error("IAudioRenderClient::GetBuffer"))?;
        let len = usize::try_from(free).unwrap_or(0) * FRAME_BYTES;
        // SAFETY: GetBuffer returned room for `free` frames of two f32 samples, writable until
        // ReleaseBuffer; written as bytes, so no alignment is assumed.
        let bytes = unsafe { std::slice::from_raw_parts_mut(data, len) };
        for frame in bytes.as_chunks_mut::<FRAME_BYTES>().0 {
            let value = (self.amplitude * (self.step * self.frame as f64).sin()) as f32;
            let [a, b, c, d] = value.to_le_bytes();
            *frame = [a, b, c, d, a, b, c, d];
            self.frame += 1;
        }
        // SAFETY: releases exactly the frames GetBuffer handed out.
        unsafe { output.ReleaseBuffer(free, 0) }
            .map_err(os_error("IAudioRenderClient::ReleaseBuffer"))
    }
}
