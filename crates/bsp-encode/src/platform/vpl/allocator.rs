//! Our textures as oneVPL frames.
//!
//! - **A registered input** ([`Registered`]) keeps the texture and one `mfxFrameSurface1` whose
//!   `MemId` is the input's own address, boxed so it stays put while the runtime holds it. The
//!   runtime reads and writes the surface (its `Locked` count) from its own threads, so the
//!   surface lives in an `UnsafeCell` and the count is read with a volatile load.
//! - **The allocator** ([`Allocator`]) answers `GetHDL` with the texture and array index 0 as an
//!   `mfxHDLPair`, without a reference added: the vendored `mfxvideo.h` says the library
//!   releases the handle, but vpl-gpu-rt's `GetExternalFrameHDL` passes it on without a
//!   `Release`, and Intel's own sample allocator, `FFmpeg` and OBS hand the texture out without an
//!   `AddRef`, so a raised count leaked every input texture and through it the device. The
//!   `Registered` that holds the reference outlives the runtime's session (the session's field
//!   order). It reads only the input the `MemId` names, never a list that a `register` could
//!   grow at the same time. `Alloc`, `Lock` and `Unlock` answer unsupported: the encoder reads
//!   our textures and gets no frames from us; `Free` has nothing to free.
//! - \[untested\] Whether the runtime takes a render-target NV12 texture as input, and whether it
//!   makes its own reconstructed frames when `Alloc` answers unsupported, needs an Intel GPU
//!   (the remedy is a GPU copy into textures `Alloc` creates).
//! - **The black frame** ([`black_texture`]): a texture of our own that the AV1 open encodes once
//!   for its sequence header.

use std::cell::UnsafeCell;
use std::ffi::c_void;

use bsp_sdk::vpl::vpl_sys::{
    FrameAllocator, FrameData, FrameInfo, FrameSurface1, Hdl, HdlPair, MFX_ERR_NONE,
    MFX_ERR_UNSUPPORTED, Status,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    ID3D11Device, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_NV12, DXGI_FORMAT_P010, DXGI_SAMPLE_DESC,
};
use windows::core::Interface;

use crate::config::{EncoderConfig, InputFormat};
use crate::error::EncodeError;

/// `MFX_ERR_INVALID_HANDLE`, for a `GetHDL` without a frame.
const MFX_ERR_INVALID_HANDLE: Status = -6;

/// A texture and its frame surface (module doc).
pub(super) struct Registered {
    surface: UnsafeCell<FrameSurface1>,
    texture: ID3D11Texture2D,
}

impl Registered {
    /// `texture` as a frame of `info`, its `MemId` the returned box.
    pub(super) fn new(texture: &ID3D11Texture2D, info: FrameInfo) -> Box<Self> {
        let data = FrameData {
            ext_param: std::ptr::null_mut(),
            num_ext_param: 0,
            reserved: [0; 9],
            mem_type: 0,
            pitch_high: 0,
            time_stamp: 0,
            frame_order: 0,
            locked: 0,
            pitch_low: 0,
            y: std::ptr::null_mut(),
            uv: std::ptr::null_mut(),
            v: std::ptr::null_mut(),
            a: std::ptr::null_mut(),
            mem_id: std::ptr::null_mut(),
            corrupted: 0,
            data_flag: 0,
        };
        let surface = FrameSurface1 {
            frame_interface: std::ptr::null_mut(),
            version: 0,
            reserved1: [0; 3],
            info,
            data,
        };
        let entry = Box::new(Self { surface: UnsafeCell::new(surface), texture: texture.clone() });
        let mem_id: Hdl = std::ptr::from_ref::<Self>(&entry).cast_mut().cast();
        // SAFETY: nothing else knows the surface yet.
        unsafe { (*entry.surface.get()).data.mem_id = mem_id };
        entry
    }

    /// The surface to hand the encoder.
    pub(super) fn surface(&self) -> *mut FrameSurface1 {
        self.surface.get()
    }

    /// Whether the runtime still holds the frame (`mfxFrameData::Locked` above zero).
    pub(super) fn locked(&self) -> bool {
        // SAFETY: the surface lives as long as `self`; the runtime may write the count from its
        // own threads, so it is read once, volatile, as a plain aligned `u16`.
        let locked = unsafe { &raw const (*self.surface.get()).data.locked };
        // SAFETY: as above; the field is a live, aligned `u16`.
        unsafe { std::ptr::read_volatile(locked) > 0 }
    }

    /// Sets the frame's time stamp for the next submit.
    pub(super) fn set_time_stamp(&self, stamp: u64) {
        // SAFETY: the caller submits only a frame the runtime does not hold (`locked` false and
        // no packet of it in flight), so nothing else writes the surface now.
        unsafe { (*self.surface.get()).data.time_stamp = stamp };
    }
}

/// The frame allocator the session hands the runtime (module doc), boxed so its address stays.
pub(super) struct Allocator(Box<UnsafeCell<FrameAllocator>>);

impl Allocator {
    pub(super) fn new() -> Self {
        Self(Box::new(UnsafeCell::new(FrameAllocator {
            reserved: [0; 4],
            pthis: std::ptr::null_mut(),
            alloc,
            lock,
            unlock: lock,
            get_hdl,
            free,
        })))
    }

    pub(super) fn as_ptr(&self) -> *mut FrameAllocator {
        self.0.get()
    }
}

/// `Alloc`: unsupported (module doc).
unsafe extern "C" fn alloc(_pthis: Hdl, _request: *mut c_void, _response: *mut c_void) -> Status {
    MFX_ERR_UNSUPPORTED
}

/// `Lock` and `Unlock`: unsupported (module doc).
unsafe extern "C" fn lock(_pthis: Hdl, _mid: Hdl, _data: *mut c_void) -> Status {
    MFX_ERR_UNSUPPORTED
}

/// `Free`: nothing was allocated.
unsafe extern "C" fn free(_pthis: Hdl, _response: *mut c_void) -> Status {
    MFX_ERR_NONE
}

/// `GetHDL`: the texture of the input `mid` names and array index 0, as an `mfxHDLPair` at
/// `handle`, without a reference added (module doc).
unsafe extern "C" fn get_hdl(_pthis: Hdl, mid: Hdl, handle: *mut Hdl) -> Status {
    if mid.is_null() || handle.is_null() {
        return MFX_ERR_INVALID_HANDLE;
    }
    // SAFETY: every `MemId` the session hands out is the address of a live `Registered`
    // (`Registered::new`), which outlives the runtime's session (the session's field order).
    let entry = unsafe { &*mid.cast_const().cast::<Registered>() };
    let texture = entry.texture.as_raw();
    let pair = HdlPair { first: texture, second: std::ptr::null_mut() };
    // SAFETY: for a D3D11 frame the runtime passes the address of an `mfxHDLPair`
    // (`mfxvideo.h`, `GetHDL`); the write is unaligned-safe.
    unsafe { handle.cast::<HdlPair>().write_unaligned(pair) };
    MFX_ERR_NONE
}

/// A black texture of `config`'s size and format for the black-frame rule: luma 16 and chroma
/// 128 (in the high bits for P010).
pub(super) fn black_texture(
    device: &ID3D11Device,
    config: &EncoderConfig,
) -> Result<ID3D11Texture2D, EncodeError> {
    let (width, height) = (config.width as usize, config.height as usize);
    let (format, bytes, pitch) = match config.format {
        InputFormat::P010 => {
            let mut plane: Vec<u8> = Vec::with_capacity(width * height * 3);
            plane.extend((0..width * height).flat_map(|_| (16_u16 << 8).to_le_bytes()));
            plane.extend((0..width * height / 2).flat_map(|_| (128_u16 << 8).to_le_bytes()));
            (DXGI_FORMAT_P010, plane, width * 2)
        }
        InputFormat::Nv12 | InputFormat::Ayuv => {
            let mut plane = vec![16_u8; width * height];
            plane.resize(width * height * 3 / 2, 128);
            (DXGI_FORMAT_NV12, plane, width)
        }
    };
    let desc = D3D11_TEXTURE2D_DESC {
        Width: config.width,
        Height: config.height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0.cast_unsigned(),
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let data = D3D11_SUBRESOURCE_DATA {
        pSysMem: bytes.as_ptr().cast(),
        SysMemPitch: u32::try_from(pitch).unwrap_or(u32::MAX),
        SysMemSlicePitch: 0,
    };
    let mut texture = None;
    // SAFETY: a valid description; the initial data holds both planes of the texture, rows of
    // `pitch` bytes, and outlives the call; a valid out pointer.
    unsafe {
        device.CreateTexture2D(&raw const desc, Some(&raw const data), Some(&raw mut texture))
    }
    .map_err(|e| EncodeError::Win32 {
        call: "ID3D11Device::CreateTexture2D",
        detail: e.message(),
    })?;
    texture.ok_or(EncodeError::Win32 {
        call: "ID3D11Device::CreateTexture2D",
        detail: String::from("no texture for the black frame"),
    })
}
