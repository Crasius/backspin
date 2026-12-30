//! D3D11 setup for the GPU tests: a device on the first adapter of a vendor ([`Gpu::of`]), input
//! textures, and a moving synthetic frame uploaded with `UpdateSubresource`: a gradient that
//! scrolls, or a scene with detail and noise that costs the encoder bits. Nothing here captures a
//! screen.
#![expect(unsafe_code, reason = "D3D11 and DXGI calls for the GPU tests; each block is one call")]

use std::ffi::c_void;

use bsp_encode::InputFormat;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_AYUV, DXGI_FORMAT_NV12, DXGI_FORMAT_P010, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1};

/// NVIDIA's PCI vendor id, for [`Gpu::of`].
pub const NVIDIA: u32 = 0x10de;
/// AMD's PCI vendor id, for [`Gpu::of`].
pub const AMD: u32 = 0x1002;
/// Rows the pattern scrolls through before it repeats.
const MOTION_ROWS: usize = 256;

/// A D3D11 device on the first adapter of a vendor, its immediate context and the adapter's LUID
/// (`bsp_gpu`'s form, the high part above the low part), on which the tests decode what they
/// encoded (`crate::decode`).
pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    pub luid: u64,
}

impl Gpu {
    /// A device on the first adapter whose PCI vendor id is `vendor` ([`NVIDIA`], [`AMD`]).
    pub fn of(vendor: u32) -> Self {
        let adapter = adapter_of(vendor);
        // SAFETY: a live adapter.
        let luid = unsafe { adapter.GetDesc1() }.expect("IDXGIAdapter1::GetDesc1").AdapterLuid;
        let mut device = None;
        let mut context = None;
        // SAFETY: a live adapter (so the driver type is UNKNOWN), no software module, valid out
        // pointers for the device and the context.
        unsafe {
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG::default(),
                Some(&[D3D_FEATURE_LEVEL_11_1]),
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                None,
                Some(&raw mut context),
            )
        }
        .expect("D3D11CreateDevice on the vendor's adapter");
        Self {
            device: device.expect("D3D11CreateDevice returned no device"),
            context: context.expect("D3D11CreateDevice returned no context"),
            luid: (u64::from(luid.HighPart.cast_unsigned()) << 32) | u64::from(luid.LowPart),
        }
    }

    /// A default-usage input texture of the encoder's size and format.
    pub fn texture(&self, width: u32, height: u32, format: InputFormat) -> ID3D11Texture2D {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: dxgi_format(format),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: u32::try_from(D3D11_BIND_RENDER_TARGET.0).expect("bind flag"),
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut texture = None;
        // SAFETY: a valid description, no initial data, a valid out pointer.
        unsafe { self.device.CreateTexture2D(&raw const desc, None, Some(&raw mut texture)) }
            .expect("CreateTexture2D");
        texture.expect("CreateTexture2D returned no texture")
    }

    /// Writes `pattern`'s frame `frame` into `texture` (the whole resource, both planes).
    pub fn upload(&self, texture: &ID3D11Texture2D, pattern: &Pattern, frame: usize) {
        self.upload_bytes(texture, pattern.frame(frame), pattern.row_pitch);
    }

    /// Writes `bytes`, a whole frame in rows of `row_pitch` bytes, into `texture`.
    pub fn upload_bytes(&self, texture: &ID3D11Texture2D, bytes: &[u8], row_pitch: u32) {
        let data: *const c_void = bytes.as_ptr().cast();
        // SAFETY: `data` points at a frame of readable bytes laid out as the texture's planes
        // (rows of `row_pitch` bytes, the chroma rows after the luma rows), and the texture is not
        // in use by NVENC (the caller checked `Encoder::input_busy`).
        unsafe { self.context.UpdateSubresource(texture, 0, None, data, row_pitch, 0) };
    }
}

/// What a test without an adapter of `vendor` says when it fails.
fn missing(vendor: u32) -> &'static str {
    match vendor {
        NVIDIA => "an NVIDIA adapter",
        AMD => "an AMD adapter",
        _ => "an adapter of the vendor",
    }
}

fn adapter_of(vendor: u32) -> IDXGIAdapter1 {
    let wanted = missing(vendor);
    // SAFETY: no arguments; the result is an owned factory.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.expect("CreateDXGIFactory1");
    for index in 0.. {
        // SAFETY: a live factory; an index past the last adapter returns an error.
        let adapter = unsafe { factory.EnumAdapters1(index) }.expect(wanted);
        // SAFETY: a live adapter.
        let desc = unsafe { adapter.GetDesc1() }.expect("IDXGIAdapter1::GetDesc1");
        if desc.VendorId == vendor {
            return adapter;
        }
    }
    unreachable!("EnumAdapters1 ends with an error")
}

fn dxgi_format(format: InputFormat) -> DXGI_FORMAT {
    match format {
        InputFormat::Nv12 => DXGI_FORMAT_NV12,
        InputFormat::P010 => DXGI_FORMAT_P010,
        InputFormat::Ayuv => DXGI_FORMAT_AYUV,
    }
}

/// The frames a test encodes, built once; a frame is a slice of them, so uploads allocate
/// nothing.
/// - [`Pattern::new`]: a diagonal luma gradient, taller than the frame, so frame `n` is the
///   window starting `n % MOTION_ROWS` rows down: the picture scrolls, and the chroma plane (the
///   rows after the luma window) scrolls with it.
/// - [`Pattern::scene`]: [`SCENE_FRAMES`] whole NV12 frames in turn (see there).
pub struct Pattern {
    bytes: Vec<u8>,
    row_pitch: u32,
    frame_len: usize,
    /// Bytes from one frame's start to the next, and how many starts there are.
    stride: usize,
    starts: usize,
}

/// The frames of [`Pattern::scene`] before it repeats.
const SCENE_FRAMES: usize = 8;

/// A small integer hash: the scene's block shades and its noise.
fn hash(x: usize, y: usize, seed: usize) -> usize {
    let mut h =
        x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 12)
}

impl Pattern {
    pub fn new(width: u32, height: u32, format: InputFormat) -> Self {
        let width = usize::try_from(width).expect("width");
        let height = usize::try_from(height).expect("height");
        let bytes_per_sample = match format {
            InputFormat::Nv12 => 1,
            InputFormat::P010 => 2,
            // A packed format: four bytes a pixel in one plane.
            InputFormat::Ayuv => 4,
        };
        let pitch = width * bytes_per_sample;
        // 4:2:0: the interleaved chroma plane has half the rows at the same pitch.
        let frame_rows = if format == InputFormat::Ayuv { height } else { height + height / 2 };
        let rows = frame_rows + MOTION_ROWS;
        let mut bytes = vec![0_u8; pitch * rows];
        for (y, row) in bytes.chunks_exact_mut(pitch).enumerate() {
            for (x, sample) in row.chunks_exact_mut(bytes_per_sample).enumerate() {
                // Limited range luma, 16 to 235.
                let value = u16::try_from((x + y) % 220 + 16).expect("sample");
                match format {
                    InputFormat::Nv12 => sample[0] = u8::try_from(value).expect("sample"),
                    // P010: ten bits in the high bits of a little-endian u16.
                    InputFormat::P010 => sample.copy_from_slice(&((value << 2) << 6).to_le_bytes()),
                    // Cr rises from left to right, Cb stays below the middle: the two chroma
                    // planes differ, so a reader that swaps them shows. The gradient as luma.
                    InputFormat::Ayuv => {
                        let red = u8::try_from(64 + x * 128 / width).expect("chroma");
                        sample.copy_from_slice(&[red, 96, u8::try_from(value).expect("s"), 255]);
                    }
                }
            }
        }
        Self {
            bytes,
            row_pitch: u32::try_from(pitch).expect("pitch"),
            frame_len: pitch * frame_rows,
            stride: pitch,
            starts: MOTION_ROWS,
        }
    }

    /// An NV12 scene that costs bits like a game picture: two layers of shaded blocks, stripes
    /// and thin lines that pan against each other, so no one motion vector predicts a block and
    /// every frame needs its detail coded again, under a little noise that is new in every
    /// frame. The chroma is a slow gradient.
    pub fn scene(width: u32, height: u32) -> Self {
        let width = usize::try_from(width).expect("width");
        let height = usize::try_from(height).expect("height");
        let frame_len = width * (height + height / 2);
        let mut bytes = vec![0_u8; frame_len * SCENE_FRAMES];
        for (k, frame) in bytes.chunks_exact_mut(frame_len).enumerate() {
            let (luma, chroma) = frame.split_at_mut(width * height);
            for (y, row) in luma.chunks_exact_mut(width).enumerate() {
                for (x, sample) in row.iter_mut().enumerate() {
                    let (ax, ay) = (x + 4 * k, y + 2 * k);
                    let near = hash(ax / 24, ay / 24, 0) % 48 + ((ax / 3 + ay / 5) % 2) * 12;
                    let (bx, by) = (x + 3 * (SCENE_FRAMES - k), y + k);
                    let line = if (bx + by) % 16 == 0 { 30 } else { 0 };
                    let far = hash(bx / 40, by / 40, 1) % 40 + line + ((bx + by) / 8) % 32;
                    let noise = hash(x, y, k + 2) % 5;
                    *sample = u8::try_from(40 + near + far + noise).expect("luma");
                }
            }
            for (y, row) in chroma.chunks_exact_mut(width).enumerate() {
                for (x, sample) in row.iter_mut().enumerate() {
                    *sample = u8::try_from(112 + (x / 64 + y / 16) % 32).expect("chroma");
                }
            }
        }
        Self {
            bytes,
            row_pitch: u32::try_from(width).expect("pitch"),
            frame_len,
            stride: frame_len,
            starts: SCENE_FRAMES,
        }
    }

    /// Whole frames given in turn, each laid out as the texture's planes in rows of `row_pitch`
    /// bytes.
    pub fn frames(row_pitch: u32, frames: &[Vec<u8>]) -> Self {
        let frame_len = frames[0].len();
        Self {
            bytes: frames.concat(),
            row_pitch,
            frame_len,
            stride: frame_len,
            starts: frames.len(),
        }
    }

    pub fn frame(&self, frame: usize) -> &[u8] {
        let start = (frame % self.starts) * self.stride;
        &self.bytes[start..start + self.frame_len]
    }

    /// The first `len` bytes of frame `frame`: its luma plane for `len` = width x height of an
    /// NV12 pattern.
    pub fn luma(&self, frame: usize, len: usize) -> &[u8] {
        &self.frame(frame)[..len]
    }
}
