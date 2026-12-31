//! Everything the recording pipeline does on the GPU besides capture and encode (PL-06): the
//! D3D11 device on the game's adapter, the texture pools, the conversion of a BGRA8 or, tone-mapped
//! to SDR, an FP16 capture to NV12 (or, for 4:4:4, AYUV) with scaling, the HUD region statistics
//! for the detectors, and GPU timers. And what a new video or a still is made with on the card out
//! of decoded pictures (see Decoded pictures below).
//!
//! # Flow per frame
//!
//! ```text
//! WGC surface ─CaptureTexture::of_surface─► view ─Converter::convert─► NV12 lease ─► NVENC
//!                                             └─RegionStats::submit (≤ 10 Hz)─► staging ring
//!                                                    RegionStats::poll ─► ClassMasks ─► bsp-detect
//! ```
//!
//! # API by consumer
//!
//! - **`bsp-capture`** creates its WGC frame pool on [`GpuDevice::device`]; the device comes from
//!   [`GpuDevice::new`] with [`AdapterChoice::of_setting`] (the settings' GPU, else the
//!   high-performance adapter), never "adapter 0". The frame callback hands the surface on as a
//!   [`CaptureTexture::of_surface`]; the surface goes back to WGC once the card ran the passes
//!   over it ([`Reads`]).
//! - **`bsp-engine`** owns an `Arc<GpuDevice>`, the pools, one [`Converter`] and one
//!   [`RegionStats`] on its video thread. It sizes the output with [`output_size`] from the
//!   content size and the setting, builds the pools with [`TexturePool::new`] and calls
//!   [`TexturePool::resize`] when the content size changes. Per frame: an output lease,
//!   [`Converter::convert`], the output lease to the encoder queue, and
//!   [`Converter::take_mean_gpu_us`] into `PipelineStats::convert_gpu_us`. At the detector rate:
//!   [`RegionStats::submit`] on the same capture texture; every frame [`RegionStats::poll`] into
//!   the masks from [`RegionStats::masks`], allocated once.
//! - **`bsp-encode`** registers each [`OutputTexture::texture`] of [`TexturePool::textures`] once
//!   per [`TexturePool::generation_id`] (`D3D11_USAGE_DEFAULT`, `DXGI_FORMAT_NV12` or
//!   `DXGI_FORMAT_AYUV`, bound as render target and unordered access, no CPU access) and maps the
//!   leased one per frame. Dropping the lease after the packet is out returns the texture.
//! - **`bsp-detect`** sees only `bsp_model::detect::ClassMasks`; no GPU type reaches it.
//! - **Settings** list the GPUs with [`list_adapters`].
//! - **Device loss.** A TDR or a driver update removes the device and every object on it.
//!   [`GpuDevice::removal`] says why ([`DeviceRemoval`]); the engine asks after a failed call and
//!   once a second, and rebuilds its stages on a new device.
//!
//! # Threads, waits and memory
//!
//! - [`GpuDevice`] is `Send + Sync` and shared through an `Arc`. Multithread protection serialises
//!   the immediate context, so what WGC does with its surfaces on its own thread and the video
//!   thread's work do not mix; only the video thread binds compute state.
//! - Leases move between threads; a slot returns on the thread that drops it.
//! - Nothing the pipeline uses waits for the GPU: maps use `DO_NOT_WAIT`, queries `DONOTFLUSH`,
//!   and both report "not yet" as `None` (PL-01). The only read-backs are the region masks (a few
//!   KB per tick), the thumbnails of the black-capture check (BGRA, at most 160 pixels a side, at
//!   most twice a second; see Thumbnails below) and timer queries; no full frame leaves the GPU
//!   (PL-06).
//! - After setup, acquire, copy, convert, submit and poll allocate nothing (RS-ENG-02; the GPU test
//!   `convert_submit_and_poll_allocate_nothing_in_steady_state` proves it).
//!
//! # HDR
//!
//! An FP16 scRGB capture (an HDR display) is tone-mapped to SDR inside each pass that reads
//! it, the conversion, the region pass and the thumbnails, from one HLSL source (module `tone`), so
//! the clip, the detector and the black-capture check see one SDR picture. The map's
//! [`ToneState`] is the engine's: SDR content stays exact, HDR content gets the roll-off. An HDR
//! clip (P010 with PQ) is not built.
//!
//! # Thumbnails
//!
//! **`bsp-engine`**'s black-capture check (PL-09) runs [`Thumbnails`] at most twice a second: one
//! more read-back of a few KB besides the region masks and the timers. The pass is a dispatch,
//! so it runs on the video thread, the only one that binds compute state (module
//! `thumbnail`).
//!
//! # Decoded pictures
//!
//! - **`bsp-decode`** makes one [`PictureArray`] per decoder and hands a frame that is used out as
//!   a [`PictureLease`]: a copy on the card in a texture a shader reads, from a bounded pool. A clip
//!   that closed leaves its decoder to the next one ([`SpareDecoder`]).
//! - **An export** in the worker process makes each frame of a new video from it with a
//!   [`Composer`]: layers, size, bars, fade, in one pass into the encoder's input.
//! - **A film**, a picture or a video laid over a clip, is drawn by a [`FilmPass`]: for the interface
//!   into a texture, for an export into a layer's place in the [`Composer`].
//! - **A still** is averaged and converted by a [`Shrinker`]; only the small RGBA picture comes
//!   back. [`Shrinker::take`] is the one call here that waits for the GPU, on an event and without
//!   holding the device: the thread that makes stills has nothing else to do. None of this runs in
//!   the recorder's pipeline.
//! - **One device, several users** (a player, the stills, the window): what a pass binds and draws
//!   belongs under one [`GpuDevice::hold`], binds everything it uses and waits for nothing.

mod compose;
mod convert;
mod error;
mod film;
mod later;
mod platform;
mod pool;
mod regions;
mod shaders;
mod shrink;
mod size;
mod thumbnail;
mod tone;

#[cfg(test)]
mod gpu_tests;
#[cfg(test)]
mod measure_tests;

pub use compose::{Colour, ColourRange, Composer, Composition, Layer, MAX_LAYERS};
pub use convert::Converter;
pub use error::GpuError;
pub use film::{FilmBox, FilmPass, FilmPicture, Stands};
pub use later::reads::Reads;
pub use platform::texture::surface_size;
pub use platform::{
    Adapter, AdapterChoice, AdapterInfo, CaptureTexture, DecoderShape, Decoders, DeviceRemoval,
    Fence, GPU_CLASS, GpuClass, GpuDevice, Hold, OutputFormat, OutputTexture, PictureArray,
    PictureFormat, PictureLayout, PictureLease, Sheet, SpareDecoder, Still, Topology, Turn,
    card_of_display, gpu_class, list_adapters, software_device,
};
pub use pool::{Lease, MAX_SLOTS, PoolTexture, TexturePool};
pub use regions::{MAX_REGIONS, READBACK_SLOTS, RegionStats};
pub use shrink::{Colours, IN_FLIGHT, Shrinker};
pub use size::{MAX_DIMENSION, MAX_TAPS, ScalePlan, output_size};
pub use thumbnail::{ALPHA_PER_WHITE, THUMBNAIL_SIDE, Thumbnails};
pub use tone::ToneState;

/// The pool of conversion outputs, NVENC's inputs.
pub type OutputPool = TexturePool<OutputTexture>;

// The allocation-free tests (RS-ENG-02) count through this allocator; it never ships.
#[cfg(test)]
#[global_allocator]
static ALLOCATOR: bsp_testkit::CountingAllocator = bsp_testkit::CountingAllocator;
