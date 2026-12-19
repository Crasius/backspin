//! The output slots of a oneVPL session and what goes with each frame (the session's
//! module doc, `super::encoder`, says how they are used): a slot's `mfxBitstream`, its
//! `mfxEncodeCtrl` and the `mfxExtEncoderROI` the control points at, boxed so the runtime's
//! pointers stay put; a registered input and its frames in flight; the regions in force as
//! rectangles made at open; and the sizes of a raw frame and of a slot's bitstream.

use std::cell::UnsafeCell;

use bsp_model::settings::Sharpness;
use bsp_model::time::Timestamp;
use bsp_model::units::FrameSize;
use bsp_sdk::vpl::vpl_sys::{
    Bitstream, EncodeCtrl, ExtBuffer, ExtEncoderRoi, MAX_ROI, MFX_FRAMETYPE_I, MFX_FRAMETYPE_IDR,
    MFX_FRAMETYPE_REF, RoiRect, SyncPoint, VideoParam,
};

use super::allocator::Registered;
use crate::config::{EncoderConfig, InputFormat};
use crate::error::EncodeError;
use crate::packet::InputId;
use crate::regions::MarkedRegion;

/// The forced key frame's type (module doc, Per frame).
const KEY_FRAME: u16 = MFX_FRAMETYPE_I | MFX_FRAMETYPE_IDR | MFX_FRAMETYPE_REF;

/// The QP delta of a strength step: the lower, the sharper.
pub(super) const fn delta(strength: Sharpness) -> i8 {
    match strength {
        Sharpness::Low => -3,
        Sharpness::Medium => -6,
        Sharpness::High => -10,
    }
}

/// What the runtime reads and writes of one output slot, boxed so its address stays.
struct SlotFfi {
    bitstream: Bitstream,
    ctrl: EncodeCtrl,
    list: [*mut ExtBuffer; 1],
    roi: ExtEncoderRoi,
}

/// One output slot: the frame in it while in flight, its bitstream and its controls.
pub(super) struct Slot {
    pub(super) input: InputId,
    pub(super) pts: Timestamp,
    pub(super) sync: SyncPoint,
    /// `SyncOperation` answered for this frame already (a live change waited for it).
    pub(super) done: bool,
    ffi: Box<UnsafeCell<SlotFfi>>,
    /// The bitstream's buffer; the runtime writes it through the pointer in `ffi`.
    _buffer: Box<[u8]>,
}

impl Slot {
    pub(super) fn new(bytes: usize) -> Self {
        let mut buffer = vec![0_u8; bytes].into_boxed_slice();
        let bitstream = Bitstream {
            encrypted_data: std::ptr::null_mut(),
            ext_param: std::ptr::null_mut(),
            num_ext_param: 0,
            reserved1: 0,
            codec_id: 0,
            decode_time_stamp: 0,
            time_stamp: 0,
            data: buffer.as_mut_ptr(),
            data_offset: 0,
            data_length: 0,
            max_length: u32::try_from(bytes).unwrap_or(u32::MAX),
            pic_struct: 0,
            frame_type: 0,
            data_flag: 0,
            reserved2: 0,
        };
        let ctrl = EncodeCtrl {
            header: ExtBuffer::default(),
            reserved: [0; 4],
            reserved1: 0,
            mfx_nal_unit_type: 0,
            skip_frame: 0,
            qp: 0,
            frame_type: 0,
            num_ext_param: 0,
            num_payload: 0,
            reserved2: 0,
            ext_param: std::ptr::null_mut(),
            payload: std::ptr::null_mut(),
        };
        let mut ffi = Box::new(UnsafeCell::new(SlotFfi {
            bitstream,
            ctrl,
            list: [std::ptr::null_mut()],
            roi: ExtEncoderRoi::qp_delta(),
        }));
        // The pointers name the box's own fields, which stay put for the slot's life.
        let own = ffi.get_mut();
        own.list[0] = (&raw mut own.roi).cast();
        own.ctrl.ext_param = (&raw mut own.list).cast();
        Self {
            input: InputId::new(0),
            pts: Timestamp::default(),
            sync: std::ptr::null_mut(),
            done: false,
            ffi,
            _buffer: buffer,
        }
    }

    /// The packet the runtime wrote, or an error when its bounds leave the buffer.
    pub(super) fn packet(&self) -> Result<&[u8], EncodeError> {
        // SAFETY: the runtime finished this frame (`SyncOperation` answered), so nothing writes
        // the bitstream now.
        let bitstream = unsafe { &(*self.ffi.get()).bitstream };
        let (offset, length) = (bitstream.data_offset as usize, bitstream.data_length as usize);
        if offset.saturating_add(length) > bitstream.max_length as usize {
            return Err(EncodeError::Stream(format!(
                "the runtime wrote {length} bytes at {offset} into a buffer of {}",
                bitstream.max_length
            )));
        }
        // SAFETY: `data` is the slot's buffer of `max_length` bytes and `offset` lies inside.
        let start = unsafe { bitstream.data.add(offset) };
        // SAFETY: the range lies inside that buffer, which nothing writes now.
        Ok(unsafe { std::slice::from_raw_parts(start, length) })
    }

    /// Empties the bitstream for the slot's next frame.
    pub(super) fn clear(&mut self) {
        // SAFETY: the slot's frame left; the runtime does not touch the bitstream now.
        let bitstream = unsafe { &mut (*self.ffi.get()).bitstream };
        bitstream.data_offset = 0;
        bitstream.data_length = 0;
        self.sync = std::ptr::null_mut();
        self.done = false;
    }
}

/// A registered texture and the frames of it in flight.
pub(super) struct Input {
    pub(super) entry: Box<Registered>,
    pub(super) in_flight: u32,
}

/// The regions in force as rectangles with their QP deltas, made at open.
pub(super) struct Regions {
    rects: Box<[RoiRect; MAX_ROI]>,
    /// How many regions there are, also beyond the rectangles kept.
    pub(super) count: usize,
}

impl Regions {
    pub(super) fn new() -> Self {
        Self { rects: Box::new([RoiRect::default(); MAX_ROI]), count: 0 }
    }

    /// Writes `regions` over the list; nothing is allocated.
    pub(super) fn fill(&mut self, regions: impl Iterator<Item = MarkedRegion>, size: FrameSize) {
        self.count = 0;
        for MarkedRegion { region, value } in regions {
            let [left, top, right, bottom] = region.pixels(size);
            if value == 0 || left >= right || top >= bottom {
                continue;
            }
            if let Some(rect) = self.rects.get_mut(self.count) {
                *rect = RoiRect {
                    left,
                    top,
                    right,
                    bottom,
                    delta_qp: i16::from(value),
                    reserved2: [0; 7],
                };
            }
            self.count += 1;
        }
    }

    pub(super) fn kept(&self) -> &[RoiRect] {
        self.rects.get(..self.count.min(MAX_ROI)).unwrap_or_default()
    }
}

/// The slot's control and bitstream for its next frame: a key frame when `key`, the regions when
/// the codec takes any (`Some`, an empty list cancels those of the open).
pub(super) fn prepare(
    slot: &mut Slot,
    key: bool,
    regions: Option<&[RoiRect]>,
) -> (*mut EncodeCtrl, *mut Bitstream) {
    slot.clear();
    let ffi = slot.ffi.get();
    // SAFETY: the slot is free, so the runtime reads none of its fields now; the box is ours.
    unsafe {
        let ffi = &mut *ffi;
        ffi.ctrl.frame_type = if key { KEY_FRAME } else { 0 };
        ffi.ctrl.num_ext_param = 0;
        if let Some(rects) = regions {
            ffi.roi.roi[..rects.len()].copy_from_slice(rects);
            ffi.roi.num_roi = u16::try_from(rects.len()).unwrap_or(0);
            ffi.ctrl.num_ext_param = 1;
        }
        (&raw mut ffi.ctrl, &raw mut ffi.bitstream)
    }
}

/// The bytes of one raw frame of `config`: the shaper's room and the floor of a bitstream.
pub(super) fn raw_frame_bytes(config: &EncoderConfig) -> usize {
    let samples = config.width as usize * config.height as usize * 3 / 2;
    match config.format {
        InputFormat::P010 => samples * 2,
        InputFormat::Nv12 | InputFormat::Ayuv => samples,
    }
}

/// A slot's bitstream: the buffer `GetVideoParam` names, one raw frame where it names none.
pub(super) fn bitstream_bytes(readback: &VideoParam, raw: usize) -> usize {
    let kilobytes = usize::from(readback.mfx.buffer_size_in_kb);
    let multiplier = usize::from(readback.mfx.brc_param_multiplier.max(1));
    match kilobytes * 1000 * multiplier {
        0 => raw,
        bytes => bytes,
    }
}
