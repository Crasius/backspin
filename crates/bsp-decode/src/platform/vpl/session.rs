//! oneVPL behind the decode seam: one stream's decoder and the seam's contract on it (module doc
//! of `super`, Frames; `crate::decoder`, The contract).
//!
//! - **Send.** HEVC and H.264 samples become Annex B in place (`bsp_media::codec::nal`). The
//!   decoder header a `prime` gave goes in front of the next sample, in one bitstream marked
//!   `MFX_BITSTREAM_COMPLETE_FRAME` whose time stamp is the pts. `DecodeFrameAsync` runs until
//!   the bitstream is used up or answers `MFX_ERR_MORE_DATA`; each output surface it names goes
//!   into the queue of frames in flight with its sync point. `MFX_ERR_MORE_SURFACE` and
//!   `MFX_WRN_VIDEO_PARAM_CHANGED` call again (the runtime allocates its surfaces itself);
//!   `MFX_WRN_DEVICE_BUSY` first waits for the oldest frame in flight, or takes the
//!   caller's pause ([`busy_pause`]) when none is, since oneVPL has no event for a free device.
//!   More than [`STEPS`] calls for one sample is a failure, so nothing spins.
//! - **Receive** syncs the oldest frame without waiting; **drain** waits for it up to
//!   [`DRAIN_WAIT_MS`]. A synced surface is mapped for reading when its frame is wanted
//!   (`crate::decoder`, Asked before it is copied), copied (`super::picture`), unmapped and
//!   released, so the runtime has it back at once; an unwanted one is only released.
//! - **Frames held back.** A stream that reorders holds frames the samples sent so far do not
//!   push out. When the queue is empty and fewer frames came out than samples went in, the drain
//!   ends the stream (`DecodeFrameAsync` without a bitstream until `MFX_ERR_MORE_DATA`) and takes
//!   what that gives. A stream without reordering (every clip we record) never gets there. After
//!   such an end only a flush starts the stream again: a send before it fails, and the caller
//!   skips to the next keyframe.
//! - **Flush** releases the frames in flight and resets the decoder with the parameters of the
//!   open (`MFXVideoDECODE_Reset`).
//! - **Teardown.** Drop releases the frames in flight, then the runtime closes the decoder and
//!   the session.

use std::collections::VecDeque;

use bsp_media::codec::nal;
use bsp_model::clip::VideoCodec;
use bsp_sdk::vpl::library::{DecodeApi, VplLibrary};
use bsp_sdk::vpl::vpl_sys::{
    Bitstream, FrameSurface1, MFX_BITSTREAM_COMPLETE_FRAME, MFX_ERR_MORE_DATA,
    MFX_ERR_MORE_SURFACE, MFX_ERR_NONE, MFX_MAP_READ, MFX_WRN_DEVICE_BUSY, MFX_WRN_IN_EXECUTION,
    MFX_WRN_VIDEO_PARAM_CHANGED, Status, SyncPoint, VideoParam,
};

use super::picture::{Layout, Pointer};
use super::runtime::{Runtime, failed};
use super::stream::{self, Stream};
use crate::decoder::{Decoded, Output, Session, Wanted};
use crate::error::DecodeError;
use crate::gpu::Backend;

/// The most `DecodeFrameAsync` calls for one sample or one end of the stream (our own bound).
pub(super) const STEPS: usize = 64;
/// How long the drain and a busy device wait for the oldest frame (our own bound, as the
/// encoder's flush).
pub(super) const DRAIN_WAIT_MS: u32 = 2_000;
/// How long a busy device with no frame in flight is given before the next call (our own bound).
const BUSY_PAUSE: std::time::Duration = std::time::Duration::from_millis(1);

/// The pause of a busy device with no frame in flight (module doc, Send).
pub(super) fn busy_pause() {
    #[expect(
        clippy::disallowed_methods,
        reason = "the decoder's own thread (the player's decode thread or a still's job) waits for \
                  a busy device; bounded by STEPS"
    )]
    std::thread::sleep(BUSY_PAUSE);
}

/// A frame in flight: the runtime's output surface and its sync point.
#[derive(Clone, Copy, Debug)]
struct Flight {
    surface: *mut FrameSurface1,
    sync: SyncPoint,
}

/// One stream on oneVPL (module doc).
pub(crate) struct VplSession {
    // `drop` releases the frames in flight; then the runtime closes the decoder and the session.
    runtime: Runtime,
    /// The parameters of the open, for the flush's reset (boxed: the largest part of the
    /// session).
    video: Box<VideoParam>,
    codec: VideoCodec,
    /// The bytes of the next bitstream: the header a `prime` gave, then the sample.
    bitstream: Vec<u8>,
    /// The header goes in front of the next sample.
    primed: bool,
    flights: VecDeque<Flight>,
    /// Samples sent and frames out since the open or the last flush (module doc, Frames held
    /// back).
    sent: usize,
    out: usize,
    /// The drain ended the stream; only a flush starts it again.
    ended: bool,
    /// [`busy_pause`]; a test's counts itself.
    pause: fn(),
}

// SAFETY: a oneVPL session may be called from any thread, one call at a time; the session moves
// to the decode thread once, and its raw handles and the surfaces in flight are only used through
// `&mut self`.
unsafe impl Send for VplSession {}

impl VplSession {
    /// Starts a session on the adapter with DXGI index `index` and opens the decoder of `stream`
    /// with its decoder header (module doc of `super`, The open).
    pub(super) fn open_on(
        library: VplLibrary,
        decode: DecodeApi,
        index: u32,
        stream: Stream,
        header: &[u8],
        pause: fn(),
    ) -> Result<Self, DecodeError> {
        let mut runtime = Runtime::start(library, decode, index)?;
        let video = stream::open(&mut runtime, &stream, header)?;
        tracing::info!(?stream, "decode: oneVPL decodes the video");
        Ok(Self {
            runtime,
            video: Box::new(video),
            codec: stream.codec,
            bitstream: Vec::new(),
            primed: false,
            flights: VecDeque::new(),
            sent: 0,
            out: 0,
            ended: false,
            pause,
        })
    }

    /// Calls `DecodeFrameAsync` on `bitstream` (the end of the stream when null) until it wants
    /// more data, queueing each frame it names (module doc, Send).
    fn decode(&mut self, bitstream: *mut Bitstream) -> Result<(), DecodeError> {
        let mut last = MFX_ERR_NONE;
        for _ in 0..STEPS {
            let mut surface: *mut FrameSurface1 = std::ptr::null_mut();
            let mut sync: SyncPoint = std::ptr::null_mut();
            // SAFETY: a live session with an initialised decoder; the bitstream is null or
            // points at `self.bitstream`'s bytes, which live through the call; the out pointers
            // are valid locals; no working surface (the runtime allocates its own).
            let status = unsafe {
                (self.runtime.decode().decode_frame_async)(
                    self.runtime.session(),
                    bitstream,
                    std::ptr::null_mut(),
                    &raw mut surface,
                    &raw mut sync,
                )
            };
            last = status;
            if status >= MFX_ERR_NONE && !surface.is_null() && !sync.is_null() {
                self.flights.push_back(Flight { surface, sync });
                self.out += 1;
            }
            match status {
                MFX_ERR_MORE_DATA => return Ok(()),
                MFX_WRN_DEVICE_BUSY => self.wait_busy()?,
                MFX_ERR_NONE | MFX_ERR_MORE_SURFACE | MFX_WRN_VIDEO_PARAM_CHANGED => {}
                status if status > MFX_ERR_NONE => {}
                status => return Err(failed("MFXVideoDECODE_DecodeFrameAsync", status)),
            }
            // SAFETY: a non-null bitstream is the caller's live local.
            let used_up = !bitstream.is_null() && unsafe { (*bitstream).data_length } == 0;
            if used_up {
                return Ok(());
            }
        }
        Err(failed("MFXVideoDECODE_DecodeFrameAsync", last))
    }

    /// A busy device: the oldest frame in flight finishes first, or a short pause (module doc,
    /// Send).
    fn wait_busy(&self) -> Result<(), DecodeError> {
        let Some(oldest) = self.flights.front() else {
            (self.pause)();
            return Ok(());
        };
        match self.sync(oldest.sync, DRAIN_WAIT_MS) {
            status if status >= MFX_ERR_NONE => Ok(()),
            status => Err(failed("MFXVideoCORE_SyncOperation", status)),
        }
    }

    fn sync(&self, sync: SyncPoint, wait: u32) -> Status {
        // SAFETY: a live session and a sync point it handed out for a frame not yet released.
        unsafe { (self.runtime.api().sync_operation)(self.runtime.session(), sync, wait) }
    }

    /// The oldest frame in flight once it is done, waiting up to `wait` milliseconds.
    fn take(&mut self, wait: u32, wanted: Wanted<'_>) -> Result<Option<Output>, DecodeError> {
        let Some(&oldest) = self.flights.front() else {
            return Ok(None);
        };
        match self.sync(oldest.sync, wait) {
            MFX_WRN_IN_EXECUTION if wait == 0 => Ok(None),
            MFX_ERR_NONE => {
                self.flights.pop_front();
                let pts = pts_of(oldest.surface);
                let output = if wanted(pts) {
                    read(oldest.surface, &self.video).map(Output::of)
                } else {
                    Ok(Output::unwanted(pts))
                };
                release(oldest.surface);
                output.map(Some)
            }
            status => {
                self.flights.pop_front();
                release(oldest.surface);
                Err(failed("MFXVideoCORE_SyncOperation", status))
            }
        }
    }

    /// Releases every frame in flight.
    fn release_flights(&mut self) {
        for flight in self.flights.drain(..) {
            release(flight.surface);
        }
    }
}

impl Session for VplSession {
    fn prime(&mut self, header: &[u8]) -> Result<(), DecodeError> {
        self.bitstream.clear();
        self.bitstream.extend_from_slice(header);
        self.primed = true;
        Ok(())
    }

    fn send(
        &mut self,
        sample: &mut [u8],
        pts: i64,
        _wanted: Wanted<'_>,
    ) -> Result<(), DecodeError> {
        if self.ended {
            return Err(DecodeError::Failed {
                backend: Backend::Vpl,
                call: "a send after the drain ended the stream",
                code: 0,
            });
        }
        if self.codec != VideoCodec::Av1 {
            nal::to_annex_b(sample).map_err(|error| {
                tracing::warn!(%error, "decode: a sample's NAL lengths do not add up");
                DecodeError::Failed {
                    backend: Backend::Vpl,
                    call: "the sample's NAL units",
                    code: 0,
                }
            })?;
        }
        if !self.primed {
            self.bitstream.clear();
        }
        self.primed = false;
        self.bitstream.extend_from_slice(sample);
        let length = u32::try_from(self.bitstream.len()).unwrap_or(u32::MAX);
        let mut bitstream = Bitstream {
            encrypted_data: std::ptr::null_mut(),
            ext_param: std::ptr::null_mut(),
            num_ext_param: 0,
            reserved1: 0,
            codec_id: 0,
            decode_time_stamp: 0,
            time_stamp: pts.cast_unsigned(),
            data: self.bitstream.as_mut_ptr(),
            data_offset: 0,
            data_length: length,
            max_length: length,
            pic_struct: 0,
            frame_type: 0,
            data_flag: MFX_BITSTREAM_COMPLETE_FRAME,
            reserved2: 0,
        };
        self.sent += 1;
        self.decode(&raw mut bitstream)
    }

    fn receive(&mut self, wanted: Wanted<'_>) -> Result<Option<Output>, DecodeError> {
        self.take(0, wanted)
    }

    fn drain(&mut self, wanted: Wanted<'_>) -> Result<Option<Output>, DecodeError> {
        if self.flights.is_empty() && !self.ended && self.out < self.sent {
            self.ended = true;
            self.decode(std::ptr::null_mut())?;
        }
        self.take(DRAIN_WAIT_MS, wanted)
    }

    fn flush(&mut self) -> Result<(), DecodeError> {
        self.release_flights();
        self.bitstream.clear();
        self.primed = false;
        (self.sent, self.out, self.ended) = (0, 0, false);
        let mut video = *self.video;
        // SAFETY: a live session with an initialised decoder and live parameters without
        // extended buffers.
        let status =
            unsafe { (self.runtime.decode().reset)(self.runtime.session(), &raw mut video) };
        if status < MFX_ERR_NONE {
            return Err(failed("MFXVideoDECODE_Reset", status));
        }
        Ok(())
    }
}

impl Drop for VplSession {
    fn drop(&mut self) {
        self.release_flights();
    }
}

/// The pts of a done output surface: it went in as the bitstream's time stamp.
fn pts_of(surface: *mut FrameSurface1) -> i64 {
    // SAFETY: a surface the runtime handed out and the session has not released.
    unsafe { (*surface).data.time_stamp }.cast_signed()
}

/// The frame of a done output surface, read through its interface (module doc, Receive).
fn read(surface: *mut FrameSurface1, video: &VideoParam) -> Result<Decoded, DecodeError> {
    // SAFETY: a surface the runtime handed out and the session has not released.
    let interface = unsafe { (*surface).frame_interface };
    if interface.is_null() {
        return Err(failed("mfxFrameSurface1::FrameInterface", 0));
    }
    // SAFETY: the surface's own interface, valid while the surface is.
    let interface = unsafe { *interface };
    let (map, unmap) = (interface.map, interface.unmap);
    // SAFETY: the surface's own function on a surface the session holds.
    let status = unsafe { map(surface, MFX_MAP_READ) };
    if status < MFX_ERR_NONE {
        return Err(failed("mfxFrameSurfaceInterface::Map", status));
    }
    let picture = copy(surface, video);
    // SAFETY: the surface was mapped above and is unmapped once.
    let status = unsafe { unmap(surface) };
    if status < MFX_ERR_NONE {
        tracing::warn!(status, "decode: mfxFrameSurfaceInterface::Unmap failed");
    }
    picture
}

/// The mapped surface's planes as a picture (`super::picture`).
fn copy(surface: *mut FrameSurface1, video: &VideoParam) -> Result<Decoded, DecodeError> {
    // SAFETY: a mapped surface; its info and data are plain values until the unmap.
    let surface = unsafe { &*surface };
    let (info, data) = (surface.info, surface.data);
    let size = |crop: u16, of_open: u16| usize::from(if crop > 0 { crop } else { of_open });
    let open = &video.mfx.frame_info;
    let layout = Layout {
        fourcc: info.fourcc,
        width: size(info.crop_w, open.crop_w),
        height: size(info.crop_h, open.crop_h),
        pitch: (usize::from(data.pitch_high) << 16) | usize::from(data.pitch_low),
        shift: info.shift != 0,
    };
    let unreadable = || failed("the output surface's planes", 0);
    let planes = layout.planes().ok_or_else(unreadable)?;
    let mut slices: Vec<&[u8]> = Vec::with_capacity(planes.len());
    for (pointer, length) in planes {
        let start = match pointer {
            Pointer::Y => data.y,
            Pointer::Uv => data.uv,
            // AYUV's plane starts at its V byte.
            Pointer::V => data.v,
        };
        if start.is_null() {
            return Err(unreadable());
        }
        // SAFETY: the mapped surface holds `length` bytes from the plane's pointer: its rows at
        // the pitch the runtime set, for the size it decoded (`Layout::planes`).
        slices.push(unsafe { std::slice::from_raw_parts(start, length) });
    }
    let picture = layout.copy(&slices, data.time_stamp.cast_signed()).ok_or_else(unreadable)?;
    picture.into_frame().map(Decoded::Host).ok_or_else(unreadable)
}

/// Gives the runtime its surface back.
fn release(surface: *mut FrameSurface1) {
    // SAFETY: a surface the runtime handed out and the session releases once.
    let interface = unsafe { (*surface).frame_interface };
    if interface.is_null() {
        return;
    }
    // SAFETY: the surface's own interface, valid while the surface is.
    let release = unsafe { (*interface).release };
    // SAFETY: the surface's own function; the surface is not used after this.
    let status = unsafe { release(surface) };
    if status < MFX_ERR_NONE {
        tracing::warn!(status, "decode: mfxFrameSurfaceInterface::Release failed");
    }
}
