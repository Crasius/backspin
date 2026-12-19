//! Fixed-size texture pools: the capture textures the engine copies each WGC surface into, and
//! the NV12 textures the conversion writes and NVENC reads.
//!
//! - **Capacity** is fixed at creation, 1 to 32 slots (one bit each in a free mask). The textures
//!   are created then and only again when the frame size changes ([`TexturePool::resize`]).
//!   Suggested capacities: 4 capture slots (the pacer holds the last
//!   frame for duplication, one is being converted, one is being copied) and 4 output slots (the
//!   encoder queue budget of 2, PL-07, one being converted, one in NVENC).
//! - **Acquire never blocks and never allocates**: a compare-and-swap on the free mask and one
//!   `Arc` count increment. The [`Lease`] returns its slot when dropped, on whatever thread the
//!   frame ended up (capture callback, conversion, encoder).
//! - **Overflow policy**: an exhausted pool returns `None` and counts it ([`TexturePool::exhausted`]).
//!   The caller applies the queue policy of PL-02: the capture side drops the new frame (the
//!   pacer repeats the last one), the conversion side drops the oldest unencoded frame, whose
//!   lease then frees an output slot.
//! - **Resize** builds a new generation of textures; leases of the old generation keep their
//!   textures alive and return into the old free mask, which dies with the last of them. The
//!   generation number lets NVENC drop its registrations of textures that are gone.
//!
//! GPU ordering needs nothing here: every pass and copy goes through the one immediate context,
//! which runs commands in submission order, so a slot rewritten after its lease ended is
//! rewritten after the work that read it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use bsp_model::units::FrameSize;

use crate::error::GpuError;
use crate::platform::GpuDevice;
use crate::size::checked;

/// The most slots a pool can hold (bits of the free mask).
pub const MAX_SLOTS: usize = 32;

/// A texture kind a pool can hold. Implemented by [`crate::CaptureTexture`] and
/// [`crate::OutputTexture`].
pub trait PoolTexture: Sized + Send + Sync {
    /// The pixel format choice of the kind.
    type Format: Copy + Eq + std::fmt::Debug + Send + Sync;

    /// Creates one texture of the kind.
    fn create(device: &GpuDevice, size: FrameSize, format: Self::Format) -> Result<Self, GpuError>;
}

/// A fixed set of same-sized textures handed out as [`Lease`]s (module doc).
pub struct TexturePool<T: PoolTexture> {
    shared: Arc<Generation<T>>,
    format: T::Format,
    capacity: usize,
    exhausted: AtomicU64,
}

/// One set of textures and its free mask; lives as long as the pool or its last lease.
struct Generation<T> {
    textures: Box<[T]>,
    free: FreeSlots,
    size: FrameSize,
    id: u64,
}

/// A slot taken from a pool; the slot returns to the pool when the lease drops.
pub struct Lease<T: PoolTexture> {
    shared: Arc<Generation<T>>,
    index: u8,
}

static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

impl<T: PoolTexture> TexturePool<T> {
    /// Creates `capacity` textures of `size` and `format` on `device`.
    pub fn new(
        device: &GpuDevice,
        size: FrameSize,
        format: T::Format,
        capacity: usize,
    ) -> Result<Self, GpuError> {
        let shared = Arc::new(Self::generation(device, size, format, capacity)?);
        Ok(Self { shared, format, capacity, exhausted: AtomicU64::new(0) })
    }

    fn generation(
        device: &GpuDevice,
        size: FrameSize,
        format: T::Format,
        capacity: usize,
    ) -> Result<Generation<T>, GpuError> {
        let free = FreeSlots::new(capacity)?;
        let size = checked(size)?;
        let textures = (0..capacity)
            .map(|_| T::create(device, size, format))
            .collect::<Result<Box<[T]>, GpuError>>()?;
        let id = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
        Ok(Generation { textures, free, size, id })
    }

    /// A free slot, or `None` (counted) when every slot is leased.
    pub fn acquire(&self) -> Option<Lease<T>> {
        let Some(index) = self.shared.free.take() else {
            self.exhausted.fetch_add(1, Ordering::Relaxed);
            return None;
        };
        Some(Lease { shared: Arc::clone(&self.shared), index })
    }

    /// Recreates the textures when `size` differs from the current one; returns whether it did.
    pub fn resize(&mut self, device: &GpuDevice, size: FrameSize) -> Result<bool, GpuError> {
        if size == self.shared.size {
            return Ok(false);
        }
        self.shared = Arc::new(Self::generation(device, size, self.format, self.capacity)?);
        Ok(true)
    }

    pub fn size(&self) -> FrameSize {
        self.shared.size
    }

    pub fn format(&self) -> T::Format {
        self.format
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// The current generation's id (module doc, Resize).
    pub fn generation_id(&self) -> u64 {
        self.shared.id
    }

    /// The textures of the current generation, by slot index (for registering them with NVENC).
    pub fn textures(&self) -> &[T] {
        &self.shared.textures
    }

    /// How often [`Self::acquire`] found no free slot since the pool was created.
    pub fn exhausted(&self) -> u64 {
        self.exhausted.load(Ordering::Relaxed)
    }
}

impl<T: PoolTexture> Lease<T> {
    pub fn texture(&self) -> &T {
        // The index came from this generation's free mask, which holds only `capacity` bits.
        &self.shared.textures[usize::from(self.index)]
    }

    /// The slot index within its generation (stable for the generation's lifetime).
    pub fn index(&self) -> usize {
        usize::from(self.index)
    }

    pub fn generation_id(&self) -> u64 {
        self.shared.id
    }

    pub fn size(&self) -> FrameSize {
        self.shared.size
    }
}

impl<T: PoolTexture> Drop for Lease<T> {
    fn drop(&mut self) {
        self.shared.free.put(self.index);
    }
}

/// The free slots of one generation as a bit mask: bit `i` set means slot `i` is free.
struct FreeSlots(AtomicU32);

impl FreeSlots {
    fn new(capacity: usize) -> Result<Self, GpuError> {
        if !(1..=MAX_SLOTS).contains(&capacity) {
            return Err(GpuError::PoolCapacity(capacity));
        }
        let mask = u32::MAX >> (MAX_SLOTS - capacity);
        Ok(Self(AtomicU32::new(mask)))
    }

    /// Takes the lowest free slot.
    fn take(&self) -> Option<u8> {
        let mut mask = self.0.load(Ordering::Acquire);
        loop {
            if mask == 0 {
                return None;
            }
            let index = mask.trailing_zeros();
            let taken = mask & !(1 << index);
            match self.0.compare_exchange_weak(mask, taken, Ordering::AcqRel, Ordering::Acquire) {
                // trailing_zeros of a non-zero u32 is below 32.
                Ok(_) => return u8::try_from(index).ok(),
                Err(now) => mask = now,
            }
        }
    }

    fn put(&self, index: u8) {
        self.0.fetch_or(1 << index, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_slots_hand_out_each_slot_once_until_returned() {
        let slots = FreeSlots::new(3).unwrap();
        let taken: Vec<u8> = (0..3).map(|_| slots.take().unwrap()).collect();
        assert_eq!(taken, [0, 1, 2]);
        assert_eq!(slots.take(), None);
        slots.put(1);
        assert_eq!(slots.take(), Some(1));
        assert_eq!(slots.take(), None);
    }

    #[test]
    fn free_slots_cover_the_full_mask_and_refuse_other_capacities() {
        let slots = FreeSlots::new(MAX_SLOTS).unwrap();
        assert_eq!((0..MAX_SLOTS).filter_map(|_| slots.take()).count(), MAX_SLOTS);
        assert_eq!(slots.take(), None);
        assert!(FreeSlots::new(0).is_err());
        assert!(FreeSlots::new(MAX_SLOTS + 1).is_err());
    }
}
