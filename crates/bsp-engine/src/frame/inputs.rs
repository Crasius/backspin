//! The video thread's NVENC inputs: which NV12 textures are registered, the frame repeats
//! reuse, and the leases NVENC may still read.
//!
//! - **Registration.** NVENC keeps a texture it registered until the encoder drops, so each pool
//!   slot is registered once per pool generation and encoder ([`Inputs::id`]). The session's
//!   output pool never changes, so after warm-up this only looks up.
//! - **Spare rows.** An NVIDIA card's textures have rows below the picture
//!   (`bsp_gpu::OutputTexture`). All we know of what NVENC says to them is measured on one card, so
//!   an encoder that refuses such a texture is taken at its word once: from then on the device
//!   makes textures of exactly the picture's size ([`register`]), and the log says so. It is asked
//!   with a texture of the first pool before a picture goes into one
//!   (`frame::pacing::EncodeItem::Ask`), so no picture is the price. No refusal is what a lost
//!   device or a card without memory answers ([`refuses_rows`]).
//! - **Leases.** A lease returns its texture to the pool when it drops, and the video thread
//!   may write it right after. So the shown frame stays `current` (repeats submit it again) and a
//!   replaced one moves to `held` until `Encoder::input_busy` says NVENC is done with it.
//!   `held` reserves a place per pool texture and there is one lease per texture, so it never
//!   grows past its first capacity.

use bsp_encode::{EncodeError, Encoder, InputId};
use bsp_gpu::{GpuDevice, MAX_SLOTS, OutputTexture};

use crate::frame::convert::{OUTPUT_POOL, OutputLease};
use crate::frame::encode::seam;

/// Registers `texture` with `encoder`. `None` when the encoder refused it with its spare rows
/// (module doc): `device` makes textures without from now on, so the caller makes its own again.
pub(crate) fn register(
    encoder: &mut Encoder,
    device: &GpuDevice,
    texture: &OutputTexture,
) -> Result<Option<InputId>, EncodeError> {
    let spare = texture.has_spare_rows();
    let registered = if spare && seam::spare_rows_refused() {
        Err(EncodeError::InputMismatch("refused by a test".to_owned()))
    } else {
        encoder.register(texture.texture())
    };
    match registered {
        Err(error) if spare && refuses_rows(&error, device.removal().is_some()) => {
            tracing::warn!(
                "the encoder refused a texture with rows below the picture; from now on they have \
                 exactly the picture's size: {error}"
            );
            device.refuse_spare_rows();
            Ok(None)
        }
        registered => registered.map(Some),
    }
}

/// Whether `error` says that the encoder takes no texture with spare rows (module doc).
fn refuses_rows(error: &EncodeError, device_is_lost: bool) -> bool {
    !device_is_lost && error.is_about_the_texture()
}

pub(crate) struct Inputs {
    ids: [Option<(u64, InputId)>; MAX_SLOTS],
    current: Option<(OutputLease, InputId)>,
    held: Vec<(OutputLease, InputId)>,
}

impl Default for Inputs {
    fn default() -> Self {
        Self { ids: [None; MAX_SLOTS], current: None, held: Vec::with_capacity(OUTPUT_POOL) }
    }
}

impl Inputs {
    /// The input of `lease`'s texture, registered on first sight; `None` when the encoder takes
    /// none of its pool ([`register`]).
    pub(crate) fn id(
        &mut self,
        encoder: &mut Encoder,
        device: &GpuDevice,
        lease: &OutputLease,
    ) -> Result<Option<InputId>, EncodeError> {
        let generation = lease.generation_id();
        let slot =
            self.ids.get_mut(lease.index()).ok_or(EncodeError::InvalidConfig("pool slot"))?;
        if let Some((known, id)) = *slot
            && known == generation
        {
            return Ok(Some(id));
        }
        let id = register(encoder, device, lease.texture())?;
        *slot = id.map(|id| (generation, id));
        Ok(id)
    }

    /// `lease` is the frame shown now; the one before waits in `held` until NVENC is done.
    pub(crate) fn show(&mut self, lease: OutputLease, id: InputId) {
        if let Some(previous) = self.current.replace((lease, id)) {
            self.held.push(previous);
        }
    }

    /// The input repeats submit.
    pub(crate) fn current(&self) -> Option<InputId> {
        self.current.as_ref().map(|(_, id)| *id)
    }

    /// Returns the held textures NVENC no longer reads to their pool.
    pub(crate) fn release(&mut self, encoder: &Encoder) {
        self.held.retain(|(_, id)| encoder.input_busy(*id));
    }

    /// The encoder is gone: forget its registrations and return every lease.
    pub(crate) fn reset(&mut self) {
        self.ids = [None; MAX_SLOTS];
        self.current = None;
        self.held.clear();
    }
}

#[cfg(test)]
mod tests {
    use bsp_encode::BackendStatus;
    use bsp_model::control::EncoderBackend;

    use super::*;

    /// Regression: a device that was lost as the first texture was registered, or a card without
    /// memory, was taken for an encoder that refuses taller textures, and the failure was not seen.
    #[test]
    fn only_a_word_about_the_texture_refuses_its_rows() {
        let answer = |name: &'static str| EncodeError::Backend {
            backend: EncoderBackend::Nvenc,
            call: "NvEncRegisterResource",
            status: BackendStatus { name, code: 0 },
            detail: String::new(),
        };
        for (error, refuses) in [
            (EncodeError::InputMismatch("rows".to_owned()), true),
            (answer("NV_ENC_ERR_INVALID_PARAM"), true),
            (answer("NV_ENC_ERR_RESOURCE_REGISTER_FAILED"), true),
            (answer("NV_ENC_ERR_OUT_OF_MEMORY"), false),
            (answer("NV_ENC_ERR_DEVICE_NOT_EXIST"), false),
            (EncodeError::Timeout { millis: 1 }, false),
        ] {
            assert_eq!(refuses_rows(&error, false), refuses, "{error:?}");
            assert!(!refuses_rows(&error, true), "the device is lost: {error:?}");
        }
    }
}
