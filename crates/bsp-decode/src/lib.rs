//! Hardware video decoding behind one seam: every clip the app shows, in the player and
//! as a still, decodes on the GPU's own decoder, and on nothing else.
//!
//! - **The adapter** ([`Gpu`]) is the one that draws the app's window ([`draw_with`]), and for a clip
//!   that one refuses the one that records ([`select`]): the settings' GPU, else DXGI's
//!   high-performance adapter (`gpu`).
//! - **One way for every card**: Windows' decoder interface (`ID3D11VideoDevice`), which every vendor's
//!   driver has. No vendor's own library is loaded.
//! - **A stream** decodes through [`Decoder`]: prime, one MP4 sample per send, frames out by pts
//!   ([`Output`]), the wanted ones with their picture ([`Decoded`]). A frame that is used stays on the
//!   card, in a D3D11 texture a shader reads (`bsp_gpu::PictureLease`): the player, the stills and the
//!   export work on it there.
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
//! `Send + Sync`.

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

pub use contract::{FirstSample, check};
pub use decoder::{Decoded, Decoder, EVERY, Output, Wanted};
pub use error::{DecodeError, Refusal};
pub use gpu::{Gpu, draw_with, full_chroma, open, process, recording, select};
pub use host::HostPicture;
pub use platform::d3d11::download;
