//! Hardware video decoding behind one seam: every clip the app shows, in the player and
//! as a still, decodes on the GPU's own decoder, and on nothing else.
//!
//! - **The adapter** ([`Gpu`]) is the one that records: the settings' GPU, else DXGI's
//!   high-performance adapter. Each binary names it with [`select`]; [`process`] answers it.
//! - **The backend follows the vendor** ([`Backend`]): NVIDIA's NVDEC, AMD's AMF, Intel's
//!   oneVPL (its hardware decoder only); any other GPU has none ([`DecodeError::NoBackend`]).
//!   AMF and oneVPL load through `bsp_sdk`'s runtimes and answer [`DecodeError::Runtime`] when
//!   the driver has none.
//! - **A stream** decodes through [`Decoder`]: prime, one MP4 sample per send, frames out by pts
//!   ([`Output`]), the wanted ones with their picture ([`Decoded`]).
//! - **Windows' decoder interface** ([`Decoder::on`], [`Decoder::textures`]) decodes on a card of any
//!   vendor and leaves a frame that is used on it, in a D3D11 texture a shader reads
//!   (`bsp_gpu::PictureLease`): the stills run on it. The player still opens the vendor's decoder:
//!   NVDEC's frames stay in video memory ([`VideoFrame`]) and are drawn through [`GlInterop`], the
//!   others' come to system memory as bsp-media's `Frame`.
//! - **Stills** ([`stills`]) take bsp-media's choice of the frame; the card makes the small picture.
//! - **A clip that would be shown wrong** ([`check`]) is refused before anything opens for it.
//! - **A driver known to crash or to draw wrong pictures** (`drivers`) is refused before a decoder
//!   is made.
//! - **No decoder on the CPU**, not as a fallback and not in tests: a clip the GPU does
//!   not take fails once with a sentence the user reads ([`DecodeError::sentence`]). Tests
//!   decode on the pattern backend (feature `test-support`, module `test_support`), which decodes
//!   nothing.
//!
//! # Threads
//!
//! A [`Decoder`] lives on one thread (the player's decode thread, a still's job); [`Gpu`] is
//! `Send + Sync`; [`GlInterop`] lives in the player's renderer on the UI thread.

bsp_i18n::catalog!("en", "de", "es");

mod contract;
mod decoder;
mod drivers;
mod error;
mod gpu;
mod host;
#[cfg(any(test, feature = "test-support"))]
mod pattern;
mod platform;
mod shape;
pub mod stills;
mod stream;
#[cfg(feature = "test-support")]
pub mod test_support;

pub use contract::{FirstSample, check, check_plain};
pub use decoder::{Decoded, Decoder, EVERY, Output, Wanted};
pub use error::{DecodeError, Refusal, RuntimeState};
pub use gpu::{Backend, Gpu, full_chroma, process, select};
pub use host::HostPicture;
pub use platform::d3d11::download;
pub use platform::nvdec::{
    GpuFrame as VideoFrame, Interop as GlInterop, Layout as FrameLayout, MAX_PLANES,
    Textures as GlTextures, Tier as GlTier,
};
