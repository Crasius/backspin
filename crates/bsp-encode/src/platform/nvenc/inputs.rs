//! The textures registered with one encoder. Each is registered once and mapped while at least one
//! of its frames is in flight: the first submit maps it, the last packet out unmaps it, and a
//! texture submitted again while in flight reuses its mapping (a use count per input).

use std::ffi::c_void;

use windows::Win32::Graphics::Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_AYUV, DXGI_FORMAT_NV12, DXGI_FORMAT_P010,
};
use windows::core::Interface;

use super::nvenc_sys::{
    NV_ENC_BUFFER_FORMAT_AYUV, NV_ENC_BUFFER_FORMAT_NV12, NV_ENC_BUFFER_FORMAT_YUV420_10BIT,
};
use super::session::Session;
use crate::config::{EncoderConfig, InputFormat};
use crate::error::EncodeError;
use crate::packet::InputId;

/// One registered texture. The owned COM reference keeps it alive while NVENC knows it.
struct Input {
    _texture: ID3D11Texture2D,
    registered: *mut c_void,
    mapped: *mut c_void,
    uses: u32,
}

/// The registered inputs of one encoder, indexed by `InputId`.
pub(super) struct Inputs {
    entries: Vec<Input>,
    width: u32,
    height: u32,
    dxgi_format: DXGI_FORMAT,
    buffer_format: u32,
}

impl Inputs {
    pub(super) fn new(config: &EncoderConfig) -> Self {
        let (dxgi_format, buffer_format) = match config.format {
            InputFormat::Nv12 => (DXGI_FORMAT_NV12, NV_ENC_BUFFER_FORMAT_NV12),
            InputFormat::P010 => (DXGI_FORMAT_P010, NV_ENC_BUFFER_FORMAT_YUV420_10BIT),
            InputFormat::Ayuv => (DXGI_FORMAT_AYUV, NV_ENC_BUFFER_FORMAT_AYUV),
        };
        Self {
            entries: Vec::new(),
            width: config.width,
            height: config.height,
            dxgi_format,
            buffer_format,
        }
    }

    /// The `NV_ENC_BUFFER_FORMAT` every input has.
    pub(super) fn buffer_format(&self) -> u32 {
        self.buffer_format
    }

    pub(super) fn busy(&self, id: InputId) -> bool {
        self.entries.get(id.index()).is_some_and(|i| i.uses > 0)
    }

    /// Checks `texture` against the encoder's size and format and registers it.
    pub(super) fn register(
        &mut self,
        session: &Session,
        texture: &ID3D11Texture2D,
    ) -> Result<InputId, EncodeError> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a live texture and a valid out pointer.
        unsafe { texture.GetDesc(&raw mut desc) };
        self.check(&desc)?;
        let index = u32::try_from(self.entries.len())
            .map_err(|_| EncodeError::InvalidConfig("too many registered inputs"))?;
        let registered = session.register_texture(
            texture.as_raw(),
            self.width,
            self.height,
            self.buffer_format,
        )?;
        self.entries.push(Input {
            _texture: texture.clone(),
            registered,
            mapped: std::ptr::null_mut(),
            uses: 0,
        });
        Ok(InputId::new(index))
    }

    fn check(&self, desc: &D3D11_TEXTURE2D_DESC) -> Result<(), EncodeError> {
        let fits = desc.Width == self.width
            && desc.Height == self.height
            && desc.Format == self.dxgi_format
            && desc.MipLevels == 1
            && desc.ArraySize == 1
            && desc.SampleDesc.Count == 1;
        if fits {
            return Ok(());
        }
        Err(EncodeError::InputMismatch(format!(
            "{}x{} format {} mips {} array {} samples {}, the encoder needs {}x{} format {} with \
             one mip, one slice and one sample",
            desc.Width,
            desc.Height,
            desc.Format.0,
            desc.MipLevels,
            desc.ArraySize,
            desc.SampleDesc.Count,
            self.width,
            self.height,
            self.dxgi_format.0,
        )))
    }

    /// Maps `id` for one more frame in flight; the first use maps it.
    pub(super) fn acquire(
        &mut self,
        session: &Session,
        id: InputId,
    ) -> Result<*mut c_void, EncodeError> {
        let input = self.entries.get_mut(id.index()).ok_or(EncodeError::UnknownInput(id))?;
        if input.uses == 0 {
            let (mapped, _format) = session.map_input(input.registered)?;
            input.mapped = mapped;
        }
        input.uses = input.uses.saturating_add(1);
        Ok(input.mapped)
    }

    /// Ends one use of `id`; the last use unmaps it.
    pub(super) fn release(&mut self, session: &Session, id: InputId) -> Result<(), EncodeError> {
        let input = self.entries.get_mut(id.index()).ok_or(EncodeError::UnknownInput(id))?;
        input.uses = input.uses.saturating_sub(1);
        if input.uses > 0 || input.mapped.is_null() {
            return Ok(());
        }
        let mapped = std::mem::replace(&mut input.mapped, std::ptr::null_mut());
        session.unmap_input(mapped)
    }

    /// Unmaps and unregisters every input (the session was flushed); each result goes to `keep`.
    pub(super) fn unregister_all(
        &mut self,
        session: &Session,
        keep: &mut impl FnMut(Result<(), EncodeError>),
    ) {
        for input in &mut self.entries {
            if !input.mapped.is_null() {
                keep(session.unmap_input(input.mapped));
                input.mapped = std::ptr::null_mut();
                input.uses = 0;
            }
            keep(session.unregister_resource(input.registered));
        }
    }
}
