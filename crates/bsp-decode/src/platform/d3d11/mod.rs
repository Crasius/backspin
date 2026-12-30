//! Video decoding through Windows' own decoder interface (`ID3D11VideoDecoder`): the card of any
//! vendor decodes, its driver behind one interface, and the frames stay on the card as D3D11
//! textures.
//!
//! - **The decoder** is the hardware's: the interface takes one picture at a time with the
//!   parameters of `dxva.h` ([`dxva`]), which `crate::stream` reads out of the headers. There is no
//!   decoder on the CPU behind it: a card without the profile answers with a refusal.
//! - **Asked first** (`device`): the profile, the format and the size, before anything is made.
//! - **One picture** goes to the driver as `submit` says.

mod device;
pub(crate) mod dxva;
mod frame;
#[cfg(test)]
mod layout_tests;
mod session;
mod submit;

pub use frame::download;
pub(crate) use session::{D3d11Session, full_chroma};
