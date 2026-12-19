//! Decoded frames in our own device memory: a bounded pool of pitched buffers, one per frame in
//! flight, so the UI never holds one of NVDEC's surfaces.
//!
//! - **Layout** of a buffer: NV12 (8-bit) or P016 (16-bit samples, the value in the high bits):
//!   the luma rows, then the interleaved chroma rows, `pitch` bytes apart, as NVDEC maps them.
//!   A 4:4:4 frame is planar: the luma rows, the U rows, the V rows, every plane the
//!   picture's size, in 8-bit or 16-bit samples like the above.
//! - **Bound:** at most the pool's capacity of buffers exist, made as frames need them and reused
//!   after; the caller sizes it (`Decoder::open`'s `frames`: the player from what it can hold
//!   at once). A frame asked for while every buffer is out is not copied
//!   into one: [`Pool::take`] answers `None` and the decode thread drops that frame and logs it.
//!   Within the player's own bounds it never happens.
//! - **Return:** a [`GpuFrame`] gives its buffer back when it drops, which is when the last
//!   holder (the player's `Picture`) drops it.
//! - **Freeing:** every frame holds the pool, and the pool holds the context, so the pool frees
//!   its buffers once the clip's decoder and its last frame are gone, and the context goes after
//!   it (UM-02).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::context::{Context, CudaError, Current, check};
use super::cuda_sys::CuDevicePtr;
use crate::error::DecodeError;
use crate::host::HostPicture;

/// The shape of the frames of one clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub width: usize,
    pub height: usize,
    pub bit_depth: u8,
    /// 4:4:4 in three planes; 4:2:0 in two otherwise (module doc).
    pub full_chroma: bool,
}

/// The planes a buffer can hold: luma, U and V at 4:4:4.
pub const MAX_PLANES: usize = 3;

impl Layout {
    /// Bytes per sample: 1 for 8-bit samples, 2 above.
    pub fn bytes(&self) -> usize {
        if self.bit_depth > 8 { 2 } else { 1 }
    }

    /// The planes of a buffer: luma and interleaved chroma, or luma, U and V at 4:4:4.
    pub fn planes(&self) -> usize {
        if self.full_chroma { MAX_PLANES } else { 2 }
    }

    pub fn chroma_width(&self) -> usize {
        if self.full_chroma { self.width } else { self.width.div_ceil(2) }
    }

    pub fn chroma_height(&self) -> usize {
        if self.full_chroma { self.height } else { self.height.div_ceil(2) }
    }

    /// The bytes of a luma row.
    pub fn luma_row(&self) -> usize {
        self.width * self.bytes()
    }

    /// The bytes of a chroma plane's row: interleaved, a U and a V sample per pair of luma
    /// columns; at 4:4:4 one sample per column.
    pub fn chroma_row(&self) -> usize {
        if self.full_chroma { self.luma_row() } else { self.chroma_width() * 2 * self.bytes() }
    }

    /// The bytes of a row and the rows of plane `index` (0 is luma).
    pub fn plane(&self, index: usize) -> (usize, usize) {
        if index == 0 {
            (self.luma_row(), self.height)
        } else {
            (self.chroma_row(), self.chroma_height())
        }
    }

    /// The rows of a buffer: every plane's.
    fn rows(&self) -> usize {
        self.height + self.chroma_height() * (self.planes() - 1)
    }

    /// The bytes of every plane's rows, without padding.
    pub fn packed_len(&self) -> usize {
        (0..self.planes()).map(|index| self.plane(index)).map(|(row, rows)| row * rows).sum()
    }
}

/// One plane of a [`GpuFrame`] in device memory.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PlaneAt {
    pub pointer: CuDevicePtr,
    /// The bytes of a row that hold samples.
    pub row: usize,
    pub rows: usize,
}

#[derive(Clone, Copy, Debug)]
struct Buffer {
    pointer: CuDevicePtr,
    pitch: usize,
}

struct Slots {
    free: Vec<Buffer>,
    made: usize,
}

/// The pool of one clip's frame buffers (module doc).
pub(crate) struct Pool {
    context: Arc<Context>,
    layout: Layout,
    capacity: usize,
    slots: Mutex<Slots>,
}

fn lock(slots: &Mutex<Slots>) -> MutexGuard<'_, Slots> {
    // The slots stay consistent across a panic: every change is one push or pop.
    slots.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Pool {
    pub(crate) fn new(context: Arc<Context>, layout: Layout, capacity: usize) -> Arc<Self> {
        let slots = Slots { free: Vec::with_capacity(capacity), made: 0 };
        Arc::new(Self { context, layout, capacity, slots: Mutex::new(slots) })
    }

    pub(crate) fn layout(&self) -> Layout {
        self.layout
    }

    /// A free buffer as a frame; a new one while fewer than the capacity exist; `None` when all
    /// are out. `current` proves the pool's context is current for the allocation.
    pub(crate) fn take(
        self: &Arc<Self>,
        current: &Current<'_>,
    ) -> Result<Option<GpuFrame>, CudaError> {
        let mut slots = lock(&self.slots);
        if let Some(buffer) = slots.free.pop() {
            return Ok(Some(GpuFrame { pool: Arc::clone(self), buffer }));
        }
        if slots.made >= self.capacity {
            return Ok(None);
        }
        let rows = self.layout.rows();
        let (mut pointer, mut pitch) = (0, 0);
        // SAFETY: both pointers are live locals the call writes; the context is current
        // (`current`), and the buffer is freed once in `Pool::drop`.
        let status = unsafe {
            (current.api().mem_alloc_pitch)(
                &raw mut pointer,
                &raw mut pitch,
                self.layout.chroma_row().max(self.layout.luma_row()),
                rows,
                16,
            )
        };
        check("cuMemAllocPitch", status)?;
        slots.made += 1;
        Ok(Some(GpuFrame { pool: Arc::clone(self), buffer: Buffer { pointer, pitch } }))
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        let slots = lock(&self.slots);
        tracing::debug!(buffers = slots.made, layout = ?self.layout, "decode: frame pool freed");
        let current = match self.context.current() {
            Ok(current) => current,
            Err(error) => {
                tracing::warn!(%error, buffers = slots.free.len(), "decode: frame buffers not freed");
                return;
            }
        };
        for buffer in &slots.free {
            // SAFETY: each buffer came from `cuMemAllocPitch` in this context and is freed once:
            // every frame returned its buffer before the pool could drop.
            let status = unsafe { (current.api().mem_free)(buffer.pointer) };
            if let Err(error) = check("cuMemFree", status) {
                tracing::warn!(%error, "decode: a frame buffer was not freed");
            }
        }
    }
}

/// One decoded frame in a pool buffer (module doc).
pub struct GpuFrame {
    pool: Arc<Pool>,
    buffer: Buffer,
}

impl GpuFrame {
    pub fn layout(&self) -> Layout {
        self.pool.layout
    }

    pub(crate) fn context(&self) -> &Arc<Context> {
        &self.pool.context
    }

    pub(crate) fn pitch(&self) -> usize {
        self.buffer.pitch
    }

    /// The frame's planes in order: luma, then chroma (module doc, Layout).
    pub(crate) fn planes(&self) -> impl Iterator<Item = PlaneAt> + '_ {
        let layout = self.pool.layout;
        (0..layout.planes()).map(move |index| {
            let (row, rows) = layout.plane(index);
            // The luma rows, then each chroma plane's.
            let before = if index == 0 { 0 } else { layout.height + (index - 1) * rows };
            let offset = u64::try_from(self.buffer.pitch * before).unwrap_or(0);
            PlaneAt { pointer: self.buffer.pointer + offset, row, rows }
        })
    }

    /// Copies the frame into host memory: every plane's rows in order, without padding. It
    /// waits for the copy: the stills (`crate::stills`) and the tests read a frame this way.
    pub(crate) fn download_packed(&self) -> Result<Vec<u8>, CudaError> {
        use super::cuda_sys::{CU_MEMORYTYPE_DEVICE, CU_MEMORYTYPE_HOST, CudaMemcpy2d};

        let mut host = vec![0_u8; self.layout().packed_len()];
        let current = self.context().current()?;
        let mut rest = host.as_mut_slice();
        for plane in self.planes() {
            let (target, after) = rest.split_at_mut(plane.row * plane.rows);
            rest = after;
            let copy = CudaMemcpy2d {
                src_memory_type: CU_MEMORYTYPE_DEVICE,
                src_device: plane.pointer,
                src_pitch: self.buffer.pitch,
                dst_memory_type: CU_MEMORYTYPE_HOST,
                dst_host: target.as_mut_ptr().cast(),
                dst_pitch: plane.row,
                width_in_bytes: plane.row,
                height: plane.rows,
                ..CudaMemcpy2d::empty()
            };
            // SAFETY: the source rows lie inside this frame's buffer, `target` holds
            // `rows * row` bytes, and a copy to pageable host memory returns once it is done.
            let status = unsafe { (current.api().memcpy_2d)(&raw const copy) };
            check("cuMemcpy2D", status)?;
        }
        Ok(host)
    }

    /// The frame in host memory as planar Y, U, V with the samples in the low bits, as
    /// `ffmpeg` and bsp-media read them: NV12's and P016's interleaved chroma comes apart, and a
    /// 16-bit sample moves down from the high bits it holds here (module doc, Layout).
    pub fn download(&self, pts: i64) -> Result<HostPicture, DecodeError> {
        let layout = self.layout();
        let mut packed = self.download_packed().map_err(super::failed)?;
        if layout.bytes() == 2 {
            let shift = 16 - u32::from(layout.bit_depth.clamp(8, 16));
            for pair in packed.as_chunks_mut::<2>().0 {
                *pair = (u16::from_le_bytes(*pair) >> shift).to_le_bytes();
            }
        }
        let data = if layout.full_chroma { packed } else { planar(&layout, &packed) };
        Ok(HostPicture {
            width: layout.width,
            height: layout.height,
            bit_depth: layout.bit_depth,
            full_chroma: layout.full_chroma,
            pts,
            data,
        })
    }
}

/// The planes of a packed 4:2:0 frame (luma, interleaved chroma) as luma, U, V.
fn planar(layout: &Layout, packed: &[u8]) -> Vec<u8> {
    let bytes = layout.bytes();
    let (luma, chroma) = packed.split_at(layout.luma_row() * layout.height);
    let mut data = Vec::with_capacity(packed.len());
    data.extend_from_slice(luma);
    for which in 0..2 {
        let samples = chroma.chunks_exact(bytes).skip(which).step_by(2);
        samples.for_each(|sample| data.extend_from_slice(sample));
    }
    data
}

impl Drop for GpuFrame {
    fn drop(&mut self) {
        // Never grows: the free list has room for every buffer the pool may make.
        lock(&self.pool.slots).free.push(self.buffer);
    }
}
