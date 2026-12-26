//! A test-only WASAPI render stream that plays a sine on the default output device, so the
//! loopback test has something of its own process to hear. Its level is set by the test, which
//! is run by hand (automated runs never play sound on the real device, rule `testing`).

use std::f64::consts::TAU;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use bsp_model::time::Timestamp;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient,
    IAudioClock, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Threading::INFINITE;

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
    /// When the device played the first of it.
    heard: Timestamp,
    stop: Arc<Event>,
    thread: Option<JoinHandle<Result<(), AudioError>>>,
}

impl TonePlayer {
    /// Starts the tone and returns once the device plays it.
    pub(crate) fn start(frequency: f64, amplitude: f64) -> Result<Self, AudioError> {
        let stop = Arc::new(Event::new(Reset::Manual)?);
        let signal = Arc::clone(&stop);
        let (plays, played) = channel();
        let thread = std::thread::spawn(move || render(&signal, frequency, amplitude, &plays));
        if let Ok(heard) = played.recv() {
            return Ok(Self { heard, stop, thread: Some(thread) });
        }
        // The thread ended before the device played: its own error says why.
        let ended = thread.join().unwrap_or(Ok(()));
        Err(ended.err().unwrap_or_else(|| AudioError::Thread("no tone was played".to_owned())))
    }

    /// The device's own stamp of the tone's start, in the time of the loopback's packets.
    pub(crate) fn heard(&self) -> Timestamp {
        self.heard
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

fn render(
    stop: &Event,
    frequency: f64,
    amplitude: f64,
    plays: &Sender<Timestamp>,
) -> Result<(), AudioError> {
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
    // SAFETY: an initialised client has the clock service.
    let clock: IAudioClock =
        unsafe { client.GetService() }.map_err(os_error("IAudioClient::GetService"))?;
    // SAFETY: an initialised client.
    let size = unsafe { client.GetBufferSize() }.map_err(os_error("GetBufferSize"))?;
    let mut tone = Tone { frame: 0, step: TAU * frequency / 48_000.0, amplitude };
    tone.write(&client, &output, size)?;
    // SAFETY: initialised, with its event set and its buffer filled.
    unsafe { client.Start() }.map_err(os_error("IAudioClient::Start"))?;
    let mut told = false;
    while matches!(wait_either(stop, &ready, INFINITE), Wake::Second) {
        tone.write(&client, &output, size)?;
        if !told && let Some(heard) = playing_since(&clock)? {
            // The starter waits for exactly this message; it is gone only if it panicked.
            let _starter_gone = plays.send(heard);
            told = true;
        }
    }
    // SAFETY: a started stream.
    unsafe { client.Stop() }.map_err(os_error("IAudioClient::Stop"))
}

/// The device's stamp of the position it plays at; `None` before it played the first frame.
fn playing_since(clock: &IAudioClock) -> Result<Option<Timestamp>, AudioError> {
    let (mut position, mut stamp) = (0, 0);
    // SAFETY: both out-pointers are locals that live through the call.
    unsafe { clock.GetPosition(&raw mut position, Some(&raw mut stamp)) }
        .map_err(os_error("IAudioClock::GetPosition"))?;
    let stamp = i64::try_from(stamp).ok().filter(|_| position > 0);
    Ok(stamp.map(Timestamp::from_hns))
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
