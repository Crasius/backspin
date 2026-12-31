//! Every D3D11, DXGI, D3DKMT and compiler call of the crate (RS-DONT-03). The shared modules above
//! hold the policy and the pure math; these modules turn it into calls. COM objects live in owning
//! wrappers (the `windows` interface types release on drop) and no raw pointer leaves here.

mod adapter_type;
pub(crate) mod buffers;
#[cfg(test)]
pub(crate) mod compile;
pub(crate) mod compute;
pub(crate) mod device;
mod display;
pub(crate) mod event;
pub(crate) mod fence;
#[cfg(test)]
mod finish;
pub(crate) mod masks;
pub(crate) mod picture;
pub(crate) mod priority;
pub(crate) mod texture;
pub(crate) mod timer;

pub use device::{
    Adapter, AdapterChoice, AdapterInfo, DeviceRemoval, GPU_CLASS, GpuDevice, Hold, Topology, Turn,
    list_adapters,
};
pub use display::{card_of_display, software_device};
pub use fence::Fence;
pub use picture::sheet::{Sheet, Still};
pub use picture::spare::{DecoderShape, Decoders, SpareDecoder};
pub use picture::{PictureArray, PictureFormat, PictureLayout, PictureLease};
pub use priority::{GpuClass, gpu_class};
pub use texture::{CaptureTexture, OutputFormat, OutputTexture};

/// The byte size of a D3D struct or buffer element as the `u32` the API takes.
#[expect(clippy::cast_possible_truncation, reason = "D3D structs and elements are a few bytes")]
const fn byte_size_of<T>() -> u32 {
    size_of::<T>() as u32
}
