//! One NVENC encode session on a D3D11 device, with a safe wrapper per NVENC call bsp-encode makes.
//! Raw NVENC pointers (registered resources, mapped inputs, bitstream buffers) stay inside the
//! `platform` module (RS-DONT-03); `Encoder` owns them and releases them before the session.
//!
//! Every call goes through the checked entry points of `NvencLibrary`. A failed call becomes
//! `EncodeError::Backend` with the driver's last-error text, read only on the error path.

use std::ffi::{CStr, c_void};

use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::core::Interface;

use super::event::CompletionEvent;
use super::library::{NvencLibrary, sessionless_error};
use super::nvenc_sys::{
    EncoderHandle, Guid, NV_ENC_CAPS_PARAM_VER, NV_ENC_CONFIG_VER,
    NV_ENC_CREATE_BITSTREAM_BUFFER_VER, NV_ENC_DEVICE_TYPE_DIRECTX, NV_ENC_ERR_NO_ENCODE_DEVICE,
    NV_ENC_ERR_OUT_OF_MEMORY, NV_ENC_ERR_UNSUPPORTED_DEVICE, NV_ENC_EVENT_PARAMS_VER,
    NV_ENC_INPUT_IMAGE, NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX, NV_ENC_MAP_INPUT_RESOURCE_VER,
    NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER, NV_ENC_PRESET_CONFIG_VER,
    NV_ENC_REGISTER_RESOURCE_VER, NV_ENC_SEQUENCE_PARAM_PAYLOAD_VER, NV_ENC_SUCCESS,
    NVENCAPI_VERSION, NvEncCapsParam, NvEncEventParams, NvEncOpenEncodeSessionExParams,
    NvEncSequenceParamPayload, NvEncStatus, Zeroable,
};
use super::nvenc_sys_config::{NvEncInitializeParams, NvEncPresetConfig, NvEncReconfigureParams};
use super::nvenc_sys_io::{
    NvEncCreateBitstreamBuffer, NvEncLockBitstream, NvEncMapInputResource, NvEncPicParams,
    NvEncRegisterResource,
};
use bsp_model::control::EncoderBackend;

use super::status::named;
use crate::error::EncodeError;

/// An open encode session; destroyed on drop, before the library is freed.
pub(super) struct Session {
    encoder: EncoderHandle,
    library: NvencLibrary,
}

impl Session {
    /// Loads NVENC and opens a session on `device` (`NV_ENC_DEVICE_TYPE_DIRECTX`).
    pub(super) fn open(device: &ID3D11Device) -> Result<Self, EncodeError> {
        let library = NvencLibrary::load()?;
        let mut params = NvEncOpenEncodeSessionExParams::zeroed();
        params.version = NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER;
        params.device_type = NV_ENC_DEVICE_TYPE_DIRECTX;
        params.device = device.as_raw();
        params.api_version = NVENCAPI_VERSION;
        let mut encoder: EncoderHandle = std::ptr::null_mut();
        // SAFETY: `params` is a zeroed struct of the header's layout with version, device type,
        // a live D3D11 device and the API version set; `encoder` is a valid out pointer.
        let status =
            unsafe { (library.api.open_encode_session_ex)(&raw mut params, &raw mut encoder) };
        // The header asks for nvEncDestroyEncoder even after a failed open; `Session`'s drop
        // does that for any handle the driver returned.
        let session = Self { encoder, library };
        match status {
            NV_ENC_SUCCESS => Ok(session),
            NV_ENC_ERR_NO_ENCODE_DEVICE | NV_ENC_ERR_UNSUPPORTED_DEVICE => {
                Err(EncodeError::NoEncoder {
                    backend: EncoderBackend::Nvenc,
                    status: named(status),
                })
            }
            NV_ENC_ERR_OUT_OF_MEMORY => Err(EncodeError::NoSessionAvailable {
                backend: EncoderBackend::Nvenc,
                status: named(status),
            }),
            _ => Err(sessionless_error("nvEncOpenEncodeSessionEx", status)),
        }
    }

    /// The codec GUIDs this session can encode.
    pub(super) fn encode_guids(&self) -> Result<Vec<Guid>, EncodeError> {
        let mut count = 0_u32;
        // SAFETY: a live session and a valid out pointer.
        let status =
            unsafe { (self.library.api.get_encode_guid_count)(self.encoder, &raw mut count) };
        self.check("nvEncGetEncodeGUIDCount", status)?;
        let zero = Guid { data1: 0, data2: 0, data3: 0, data4: [0; 8] };
        let mut guids = vec![zero; usize::try_from(count).unwrap_or(0)];
        let capacity = u32::try_from(guids.len()).unwrap_or(0);
        let mut written = 0_u32;
        // SAFETY: `guids` holds `capacity` GUIDs; the call writes at most that many and reports
        // the number in `written`.
        let status = unsafe {
            (self.library.api.get_encode_guids)(
                self.encoder,
                guids.as_mut_ptr(),
                capacity,
                &raw mut written,
            )
        };
        self.check("nvEncGetEncodeGUIDs", status)?;
        guids.truncate(usize::try_from(written).unwrap_or(0));
        Ok(guids)
    }

    /// One `NV_ENC_CAPS_*` value of `codec`.
    pub(super) fn caps(&self, codec: Guid, cap: u32) -> Result<i32, EncodeError> {
        let mut param = NvEncCapsParam::zeroed();
        param.version = NV_ENC_CAPS_PARAM_VER;
        param.caps_to_query = cap;
        let mut value = 0_i32;
        // SAFETY: a live session, a zeroed caps struct with version and query set, and a valid
        // out pointer.
        let status = unsafe {
            (self.library.api.get_encode_caps)(self.encoder, codec, &raw mut param, &raw mut value)
        };
        self.check("nvEncGetEncodeCaps", status)?;
        Ok(value)
    }

    /// The driver's config for a preset and tuning, as the starting point to adjust.
    pub(super) fn preset_config(
        &self,
        codec: Guid,
        preset: Guid,
        tuning: u32,
    ) -> Result<Box<NvEncPresetConfig>, EncodeError> {
        // Boxed: about 5 KB, read once at open; not worth a large stack frame.
        let mut config = Box::new(NvEncPresetConfig::zeroed());
        config.version = NV_ENC_PRESET_CONFIG_VER;
        config.preset_cfg.version = NV_ENC_CONFIG_VER;
        // SAFETY: a live session and a zeroed preset struct with both versions set, as the
        // header requires; the driver fills `preset_cfg`.
        let status = unsafe {
            (self.library.api.get_encode_preset_config_ex)(
                self.encoder,
                codec,
                preset,
                tuning,
                &raw mut *config,
            )
        };
        self.check("nvEncGetEncodePresetConfigEx", status)?;
        Ok(config)
    }

    /// `nvEncInitializeEncoder`; `params.encode_config` points at a config that lives for the
    /// call. A refused initialize for lack of memory is reported like a full set of sessions.
    pub(super) fn initialize(&self, params: &mut NvEncInitializeParams) -> Result<(), EncodeError> {
        // SAFETY: a live session and a zeroed initialize struct of the header's layout whose
        // config pointer is valid for the duration of the call (the caller's borrow).
        let status = unsafe { (self.library.api.initialize_encoder)(self.encoder, params) };
        if status == NV_ENC_ERR_OUT_OF_MEMORY {
            return Err(EncodeError::NoSessionAvailable {
                backend: EncoderBackend::Nvenc,
                status: named(status),
            });
        }
        self.check("nvEncInitializeEncoder", status)
    }

    /// `nvEncReconfigureEncoder`; `params.re_init_encode_params.encode_config` points at a
    /// config that lives for the call.
    pub(super) fn reconfigure(
        &self,
        params: &mut NvEncReconfigureParams,
    ) -> Result<(), EncodeError> {
        // SAFETY: a live, initialized session and a zeroed reconfigure struct of the header's
        // layout whose config pointer is valid for the duration of the call (the caller's
        // borrow).
        let status = unsafe { (self.library.api.reconfigure_encoder)(self.encoder, params) };
        self.check("nvEncReconfigureEncoder", status)
    }

    pub(super) fn create_bitstream_buffer(&self) -> Result<*mut c_void, EncodeError> {
        let mut params = NvEncCreateBitstreamBuffer::zeroed();
        params.version = NV_ENC_CREATE_BITSTREAM_BUFFER_VER;
        // SAFETY: a live, initialized session and a zeroed struct with its version set.
        let status =
            unsafe { (self.library.api.create_bitstream_buffer)(self.encoder, &raw mut params) };
        self.check("nvEncCreateBitstreamBuffer", status)?;
        Ok(params.bitstream_buffer)
    }

    pub(super) fn destroy_bitstream_buffer(&self, buffer: *mut c_void) -> Result<(), EncodeError> {
        // SAFETY: `buffer` came from nvEncCreateBitstreamBuffer of this session, is not locked,
        // and the caller drops it after this call.
        let status = unsafe { (self.library.api.destroy_bitstream_buffer)(self.encoder, buffer) };
        self.check("nvEncDestroyBitstreamBuffer", status)
    }

    pub(super) fn register_async_event(&self, event: &CompletionEvent) -> Result<(), EncodeError> {
        let mut params = event_params(event);
        // SAFETY: a live session and a zeroed event struct naming a live event handle.
        let status =
            unsafe { (self.library.api.register_async_event)(self.encoder, &raw mut params) };
        self.check("nvEncRegisterAsyncEvent", status)
    }

    pub(super) fn unregister_async_event(
        &self,
        event: &CompletionEvent,
    ) -> Result<(), EncodeError> {
        let mut params = event_params(event);
        // SAFETY: as in `register_async_event`; the event was registered with this session.
        let status =
            unsafe { (self.library.api.unregister_async_event)(self.encoder, &raw mut params) };
        self.check("nvEncUnregisterAsyncEvent", status)
    }

    /// Registers a D3D11 texture as an input image of `width` x `height` in `buffer_format`.
    pub(super) fn register_texture(
        &self,
        texture: *mut c_void,
        width: u32,
        height: u32,
        buffer_format: u32,
    ) -> Result<*mut c_void, EncodeError> {
        let mut params = NvEncRegisterResource::zeroed();
        params.version = NV_ENC_REGISTER_RESOURCE_VER;
        params.resource_type = NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX;
        params.width = width;
        params.height = height;
        // "For NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX resources, set this to 0."
        params.pitch = 0;
        params.sub_resource_index = 0;
        params.resource_to_register = texture;
        params.buffer_format = buffer_format;
        params.buffer_usage = NV_ENC_INPUT_IMAGE;
        // SAFETY: a live session and a zeroed struct naming a live D3D11 texture that the caller
        // keeps alive (an owned COM reference) until it unregisters it.
        let status = unsafe { (self.library.api.register_resource)(self.encoder, &raw mut params) };
        self.check("nvEncRegisterResource", status)?;
        Ok(params.registered_resource)
    }

    pub(super) fn unregister_resource(&self, registered: *mut c_void) -> Result<(), EncodeError> {
        // SAFETY: `registered` came from nvEncRegisterResource of this session and is unmapped.
        let status = unsafe { (self.library.api.unregister_resource)(self.encoder, registered) };
        self.check("nvEncUnregisterResource", status)
    }

    /// Maps a registered input for encoding: the mapped pointer and its buffer format. NVENC
    /// waits for the graphics work already submitted on the texture before it reads it.
    pub(super) fn map_input(
        &self,
        registered: *mut c_void,
    ) -> Result<(*mut c_void, u32), EncodeError> {
        let mut params = NvEncMapInputResource::zeroed();
        params.version = NV_ENC_MAP_INPUT_RESOURCE_VER;
        params.registered_resource = registered;
        // SAFETY: a live session and a zeroed struct naming a resource registered with it.
        let status =
            unsafe { (self.library.api.map_input_resource)(self.encoder, &raw mut params) };
        self.check("nvEncMapInputResource", status)?;
        Ok((params.mapped_resource, params.mapped_buffer_fmt))
    }

    pub(super) fn unmap_input(&self, mapped: *mut c_void) -> Result<(), EncodeError> {
        // SAFETY: `mapped` came from nvEncMapInputResource of this session, and every encode
        // that used it has been locked (or the session flushed).
        let status = unsafe { (self.library.api.unmap_input_resource)(self.encoder, mapped) };
        self.check("nvEncUnmapInputResource", status)
    }

    /// `nvEncEncodePicture`; the caller interprets the status (busy and need-more-input are not
    /// failures).
    pub(super) fn encode_picture(&self, params: &mut NvEncPicParams) -> NvEncStatus {
        // SAFETY: a live, initialized session and a zeroed picture struct whose input, output and
        // event pointers belong to this session and stay valid until the output is locked.
        unsafe { (self.library.api.encode_picture)(self.encoder, params) }
    }

    /// `nvEncLockBitstream`; the caller interprets the status (lock-busy is not a failure).
    pub(super) fn lock_bitstream(&self, params: &mut NvEncLockBitstream) -> NvEncStatus {
        // SAFETY: a live session and a zeroed lock struct naming one of its bitstream buffers.
        unsafe { (self.library.api.lock_bitstream)(self.encoder, params) }
    }

    pub(super) fn unlock_bitstream(&self, buffer: *mut c_void) -> Result<(), EncodeError> {
        // SAFETY: `buffer` is a bitstream buffer of this session, locked by `lock_bitstream`; no
        // slice of its data outlives this call (see `locked_data`).
        let status = unsafe { (self.library.api.unlock_bitstream)(self.encoder, buffer) };
        self.check("nvEncUnlockBitstream", status)
    }

    /// Copies the sequence header into `buffer`; returns its length.
    pub(super) fn sequence_params(&self, buffer: &mut [u8]) -> Result<usize, EncodeError> {
        let mut size = 0_u32;
        let mut payload = NvEncSequenceParamPayload::zeroed();
        payload.version = NV_ENC_SEQUENCE_PARAM_PAYLOAD_VER;
        payload.in_buffer_size = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        payload.spspps_buffer = buffer.as_mut_ptr().cast();
        payload.out_spspps_payload_size = &raw mut size;
        // SAFETY: a live, initialized session; the buffer pointer and its length describe
        // `buffer`, and `size` is a valid out pointer.
        let status =
            unsafe { (self.library.api.get_sequence_params)(self.encoder, &raw mut payload) };
        self.check("nvEncGetSequenceParams", status)?;
        let len = usize::try_from(size).unwrap_or(usize::MAX);
        Ok(len.min(buffer.len()))
    }

    /// `Ok` for success, else the error with the driver's last-error text.
    pub(super) fn check(&self, call: &'static str, status: NvEncStatus) -> Result<(), EncodeError> {
        if status == NV_ENC_SUCCESS {
            return Ok(());
        }
        Err(self.error(call, status))
    }

    /// The error for a failed call, with the driver's last-error text.
    pub(super) fn error(&self, call: &'static str, status: NvEncStatus) -> EncodeError {
        EncodeError::Backend {
            backend: EncoderBackend::Nvenc,
            call,
            status: named(status),
            detail: self.last_error(),
        }
    }

    fn last_error(&self) -> String {
        // SAFETY: a live session; the call returns NULL or a NUL-terminated string the driver
        // owns until the next call on this session.
        let text = unsafe { (self.library.api.get_last_error_string)(self.encoder) };
        if text.is_null() {
            return String::new();
        }
        // SAFETY: non-null and NUL-terminated, see above; copied before any other call.
        let text = unsafe { CStr::from_ptr(text) };
        text.to_string_lossy().into_owned()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.encoder.is_null() {
            return;
        }
        // SAFETY: the handle came from nvEncOpenEncodeSessionEx, `Encoder` released every
        // resource of the session before, and the handle is destroyed only here.
        let status = unsafe { (self.library.api.destroy_encoder)(self.encoder) };
        if status != NV_ENC_SUCCESS {
            let status = named(status);
            tracing::warn!(%status, "nvEncDestroyEncoder failed; the driver frees the session with the process");
        }
    }
}

/// The bytes NVENC wrote into a locked bitstream buffer. The slice borrows `lock`, and the caller
/// unlocks the buffer only after the borrow ends.
pub(super) fn locked_data(lock: &NvEncLockBitstream) -> &[u8] {
    let len = usize::try_from(lock.bitstream_size_in_bytes).unwrap_or(0);
    let data = lock.bitstream_buffer_ptr.cast::<u8>();
    if data.is_null() || len == 0 {
        return &[];
    }
    // SAFETY: NVENC guarantees `bitstream_size_in_bytes` readable bytes at `bitstream_buffer_ptr`
    // from a successful lock until the unlock, and the caller unlocks only after this borrow
    // of `lock` ends.
    unsafe { std::slice::from_raw_parts(data, len) }
}

fn event_params(event: &CompletionEvent) -> NvEncEventParams {
    let mut params = NvEncEventParams::zeroed();
    params.version = NV_ENC_EVENT_PARAMS_VER;
    params.completion_event = event.as_raw();
    params
}
