//! Reading Raw Input reports (AC-03: the reports Windows hands every registered window; no hook,
//! no synthesis): one at a time from a `WM_INPUT` message ([`read_raw_input`]) and all that
//! wait in the thread's queue at once ([`WinRawQueue`]). Both give the same plain
//! numbers ([`RawReport`]); [`binding_event`] says what the window thread's bindings hear of
//! one.
//!
//! The buffered read \[docs: `GetRawInputBuffer`, About Raw Input\]: it "performs a buffered
//! read of the raw input messages data found in the calling thread's message queue", returns
//! "the number of `RAWINPUT` structures written" and the "corresponding `WM_INPUT` messages
//! are removed from the calling thread's message queue"; "`GetMessage` removes the current
//! `WM_INPUT` from the raw input queue before returning", so a report is read by one of the two
//! ways and never by both. The structures have different lengths; the next one starts at the
//! next multiple of a pointer's size after the last (`NEXTRAWINPUTBLOCK`), and the buffer is a
//! `u64` array, aligned for them. The page's note on the header's size under WOW64 does not
//! apply: the recorder is a 64-bit program.
//!
//! Nothing is dereferenced through a cast pointer of a whole `RAWINPUT`: a keyboard's
//! structure is shorter than the type, so the header and the part its type names are read by
//! themselves, each inside the bytes the call filled ([`read_at`]).
//!
//! \[untested\] with a real device: that the buffered read returns the reports of a window
//! registered with `RIDEV_INPUTSINK` while another program is in front. No test may make real
//! input (AC-03); the session's line in the log file shows it (`crate::input`, `DrainStats`).

use std::io;
use std::mem::offset_of;

use bsp_model::time::Timestamp;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::UI::Input::{
    GetRawInputBuffer, GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTHEADER, RAWKEYBOARD, RAWMOUSE,
    RID_INPUT, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
};

use super::size_u32;
use super::window::WindowEvent;
use crate::hotkeys::{BOUND_BUTTONS_DOWN, is_modifier_key};
use crate::input::{InputCapture, RawBatch, RawKey, RawMouse, RawQueue, RawReport};

/// The bytes of a buffer's unit, a pointer's size: the alignment of a `RAWINPUT`.
const WORD: usize = size_of::<u64>();
/// A `RAWINPUT`'s header and where its data starts.
const HEADER: usize = size_of::<RAWINPUTHEADER>();
const DATA: usize = offset_of!(RAWINPUT, data);
/// The shortest structure a read returns for the registered devices: a keyboard's.
const SHORTEST: usize = DATA + size_of::<RAWKEYBOARD>();
/// The mouse reports one buffered read has room for (ours): a quarter of a second of an 8 kHz
/// mouse at a drain every 2 ms would be 16.
const READ_REPORTS: usize = 512;
/// The units of a buffer for one `RAWINPUT`.
const ONE: usize = size_of::<RAWINPUT>().div_ceil(WORD);

/// What the bindings hear of `report`, stamped `at`: a mouse report with a bound button going
/// down, a keyboard report of a modifier key. Every other report (a mouse move, a release, a
/// letter) ends in the capture.
pub(crate) fn binding_event(at: Timestamp, report: RawReport) -> Option<WindowEvent> {
    match report {
        RawReport::Mouse(mouse) => {
            let bound = mouse.button_flags & BOUND_BUTTONS_DOWN != 0;
            bound.then_some(WindowEvent::MouseButtons { flags: mouse.button_flags, at })
        }
        RawReport::Key(RawKey { vkey, make_code, flags, .. }) => {
            let modifier = is_modifier_key(vkey, make_code, flags);
            modifier.then_some(WindowEvent::Key { vkey, make_code, flags })
        }
    }
}

/// Reads one `WM_INPUT` stamped `at`: the report goes to `input`, the input overlay's capture,
/// when there is one, and comes back as an event when the bindings hear it
/// ([`binding_event`]).
pub(crate) fn read_raw_input(
    lparam: LPARAM,
    at: Timestamp,
    input: Option<&mut InputCapture>,
) -> Option<WindowEvent> {
    let handle = HRAWINPUT(std::ptr::without_provenance_mut(lparam.0.cast_unsigned()));
    let mut data = [0_u64; ONE];
    let mut size = u32::try_from(size_of_val(&data)).unwrap_or(0);
    // SAFETY: the handle comes from the WM_INPUT being handled; `data` is writable for `size`
    // bytes, enough for a mouse or a keyboard report (the only kinds registered), and aligned
    // for a RAWINPUT.
    let read = unsafe {
        GetRawInputData(
            handle,
            RID_INPUT,
            Some(data.as_mut_ptr().cast()),
            &raw mut size,
            size_u32::<RAWINPUTHEADER>(),
        )
    };
    if read == 0 || read == u32::MAX {
        return None;
    }
    let filled = usize::try_from(read).unwrap_or(0).min(size_of_val(&data));
    let report = report_at(&data, filled, 0)?.0?;
    if let Some(input) = input {
        match report {
            RawReport::Mouse(raw) => input.mouse(at, raw),
            RawReport::Key(raw) => input.key(at, raw),
        }
    }
    binding_event(at, report)
}

/// Windows' queue of Raw Input reports for the calling thread (module doc).
pub(crate) struct WinRawQueue {
    buffer: Box<[u64]>,
}

impl WinRawQueue {
    pub(crate) fn new() -> Self {
        Self { buffer: vec![0; READ_REPORTS * ONE].into_boxed_slice() }
    }
}

impl RawQueue for WinRawQueue {
    fn capacity(&self) -> usize {
        size_of_val(&*self.buffer) / SHORTEST
    }

    fn read(&mut self, batch: &mut RawBatch) -> io::Result<bool> {
        let room = size_of_val(&*self.buffer);
        let mut size = u32::try_from(room).unwrap_or(u32::MAX);
        // SAFETY: the buffer is writable for `size` bytes and aligned for RAWINPUT structures;
        // `size` is a valid local, and the header's size is this build's.
        let count = unsafe {
            GetRawInputBuffer(
                Some(self.buffer.as_mut_ptr().cast()),
                &raw mut size,
                size_u32::<RAWINPUTHEADER>(),
            )
        };
        if count == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        let used = walk(&self.buffer, count, batch);
        // A buffer without room for one more structure may have left reports in the queue.
        Ok(room - used < ONE * WORD)
    }
}

/// Puts the reports of the first `count` structures in `buffer` into `batch` and says how many
/// bytes they took.
fn walk(buffer: &[u64], count: u32, batch: &mut RawBatch) -> usize {
    let filled = size_of_val(buffer);
    let mut offset = 0;
    for _ in 0..count {
        let Some((report, next)) = report_at(buffer, filled, offset) else { break };
        // The batch has room for as many of the shortest structures as the buffer holds.
        if let Some(report) = report
            && !batch.push(report)
        {
            break;
        }
        offset = next;
    }
    offset.min(filled)
}

/// The structure at `offset` of a buffer whose first `filled` bytes a read filled: its report
/// (none for a device that is neither mouse nor keyboard) and where the next one starts.
/// `None` when no whole structure is there.
fn report_at(buffer: &[u64], filled: usize, offset: usize) -> Option<(Option<RawReport>, usize)> {
    let header: RAWINPUTHEADER = read_at(buffer, filled, offset)?;
    let size = usize::try_from(header.dwSize).ok().filter(|size| *size >= HEADER)?;
    let next = offset.checked_add(size)?.next_multiple_of(WORD);
    let data = offset + DATA;
    let report = if header.dwType == RIM_TYPEMOUSE.0 {
        let mouse: RAWMOUSE = read_at(buffer, filled, data)?;
        // SAFETY: every RAWMOUSE report fills the button fields; `ulButtons` only overlays them.
        let buttons = unsafe { mouse.Anonymous.Anonymous };
        Some(RawReport::Mouse(RawMouse {
            flags: mouse.usFlags.0,
            button_flags: buttons.usButtonFlags,
            button_data: buttons.usButtonData,
            last_x: mouse.lLastX,
            last_y: mouse.lLastY,
        }))
    } else if header.dwType == RIM_TYPEKEYBOARD.0 {
        let key: RAWKEYBOARD = read_at(buffer, filled, data)?;
        Some(RawReport::Key(RawKey {
            make_code: key.MakeCode,
            flags: key.Flags,
            vkey: key.VKey,
            has_device: !header.hDevice.is_invalid(),
        }))
    } else {
        None
    };
    Some((report, next))
}

/// The part of a Raw Input structure at `offset` of `buffer`, when it lies inside the first
/// `filled` bytes.
fn read_at<T: RawPart>(buffer: &[u64], filled: usize, offset: usize) -> Option<T> {
    let end = offset.checked_add(size_of::<T>())?;
    if end > filled.min(size_of_val(buffer)) || !offset.is_multiple_of(align_of::<T>()) {
        return None;
    }
    let at = buffer.as_ptr().wrapping_byte_add(offset).cast::<T>();
    // SAFETY: `offset..end` lies inside the buffer and `at` is aligned for `T` (both checked
    // above); `T` is plain data for which every bit pattern is a value (`RawPart`).
    Some(unsafe { at.read() })
}

/// The parts of a `RAWINPUT` that [`read_at`] reads: integers and a handle, no reference and
/// no value with a forbidden bit pattern.
trait RawPart: Copy {}
impl RawPart for RAWINPUTHEADER {}
impl RawPart for RAWMOUSE {}
impl RawPart for RAWKEYBOARD {}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::UI::Input::RIM_TYPEHID;

    use super::*;

    /// Writes `part` at `offset` of `buffer`, as the buffered read writes its structures.
    fn write_at<T: RawPart>(buffer: &mut [u64], offset: usize, part: T) {
        assert!(offset + size_of::<T>() <= size_of_val(buffer));
        assert!(offset.is_multiple_of(align_of::<T>()));
        let at = buffer.as_mut_ptr().wrapping_byte_add(offset).cast::<T>();
        // SAFETY: the range lies inside the buffer and is aligned for `T` (asserted above).
        unsafe { at.write(part) };
    }

    fn header(kind: u32, size: usize, device: usize) -> RAWINPUTHEADER {
        RAWINPUTHEADER {
            dwType: kind,
            dwSize: u32::try_from(size).unwrap(),
            hDevice: HANDLE(std::ptr::without_provenance_mut(device)),
            wParam: windows::Win32::Foundation::WPARAM(1),
        }
    }

    fn moved(dx: i32, dy: i32, button_flags: u16) -> RAWMOUSE {
        let mut mouse = RAWMOUSE { lLastX: dx, lLastY: dy, ..RAWMOUSE::default() };
        mouse.Anonymous.Anonymous.usButtonFlags = button_flags;
        mouse
    }

    /// The layout the offsets above stand on \[docs: `RAWINPUT`, 64-bit\].
    #[test]
    fn the_structures_have_the_sizes_of_a_64_bit_build() {
        assert_eq!((HEADER, DATA), (24, 24));
        assert_eq!((size_of::<RAWMOUSE>(), size_of::<RAWKEYBOARD>()), (24, 16));
        assert_eq!((size_of::<RAWINPUT>(), SHORTEST), (48, 40));
    }

    #[test]
    fn a_buffer_of_mixed_structures_is_walked_block_by_block() {
        let mut buffer = vec![0_u64; 32];
        // A mouse move, a keyboard report (40 bytes, the next block starts at the next multiple
        // of 8), a HID report of 30 bytes (skipped, padded to 32), a mouse report with Mouse 4.
        let mouse = DATA + size_of::<RAWMOUSE>();
        write_at(&mut buffer, 0, header(RIM_TYPEMOUSE.0, mouse, 7));
        write_at(&mut buffer, DATA, moved(3, -2, 0));
        let mut offset = mouse;
        write_at(&mut buffer, offset, header(RIM_TYPEKEYBOARD.0, SHORTEST, 0));
        let key = RAWKEYBOARD { MakeCode: 0x11, Flags: 1, VKey: 0x57, ..RAWKEYBOARD::default() };
        write_at(&mut buffer, offset + DATA, key);
        offset += SHORTEST;
        write_at(&mut buffer, offset, header(RIM_TYPEHID.0, 30, 7));
        offset += 32;
        write_at(&mut buffer, offset, header(RIM_TYPEMOUSE.0, mouse, 7));
        write_at(&mut buffer, offset + DATA, moved(0, 0, 0x0040));
        let mut batch = RawBatch::new(8);
        assert_eq!(walk(&buffer, 4, &mut batch), offset + mouse);
        let w_up = RawKey { make_code: 0x11, flags: 1, vkey: 0x57, has_device: false };
        assert_eq!(
            batch.reports(),
            [
                RawReport::Mouse(RawMouse { last_x: 3, last_y: -2, ..RawMouse::default() }),
                RawReport::Key(w_up),
                RawReport::Mouse(RawMouse { button_flags: 0x0040, ..RawMouse::default() }),
            ]
        );
    }

    #[test]
    fn a_count_beyond_the_buffer_and_a_broken_size_end_the_walk() {
        let mut buffer = vec![0_u64; ONE];
        let mouse = DATA + size_of::<RAWMOUSE>();
        write_at(&mut buffer, 0, header(RIM_TYPEMOUSE.0, mouse, 7));
        write_at(&mut buffer, DATA, moved(1, 1, 0));
        let mut batch = RawBatch::new(8);
        assert_eq!(walk(&buffer, 3, &mut batch), mouse, "one structure, whatever the count");
        assert_eq!(batch.reports().len(), 1);
        // A size below the header's would never move on.
        write_at(&mut buffer, 0, header(RIM_TYPEMOUSE.0, 8, 7));
        batch.clear();
        assert_eq!(walk(&buffer, 3, &mut batch), 0);
        assert_eq!(batch.reports(), []);
    }

    #[test]
    fn a_batch_has_room_for_every_structure_one_read_can_return() {
        let queue = WinRawQueue::new();
        assert_eq!(size_of_val(&*queue.buffer), READ_REPORTS * size_of::<RAWINPUT>());
        assert!(queue.capacity() * SHORTEST <= size_of_val(&*queue.buffer));
        assert!((queue.capacity() + 1) * SHORTEST > size_of_val(&*queue.buffer));
    }

    #[test]
    fn the_bindings_hear_a_bound_button_going_down_and_a_modifier_key_and_nothing_else() {
        let at = Timestamp::from_hns(5);
        let button = |button_flags| RawReport::Mouse(RawMouse { button_flags, ..moved_raw() });
        assert_eq!(
            binding_event(at, button(0x0040)),
            Some(WindowEvent::MouseButtons { flags: 0x0040, at })
        );
        assert_eq!(binding_event(at, button(0x0080)), None, "a release");
        assert_eq!(binding_event(at, button(0)), None, "a move");
        let key = |make_code, vkey| RawKey { make_code, flags: 0, vkey, has_device: true };
        assert_eq!(
            binding_event(at, RawReport::Key(key(0x1D, 0x11))),
            Some(WindowEvent::Key { vkey: 0x11, make_code: 0x1D, flags: 0 })
        );
        assert_eq!(binding_event(at, RawReport::Key(key(0x11, 0x57))), None, "a letter");
    }

    fn moved_raw() -> RawMouse {
        RawMouse { last_x: 2, ..RawMouse::default() }
    }
}
