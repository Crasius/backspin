//! The painter without a window, on Windows' software renderer (WARP): the pictures of the tests
//! are the same on every machine, need no graphics card and can be made beside each other.
#![expect(unsafe_code, reason = "a D3D11 device, a texture to draw on and one to read back")]

use egui::TexturesDelta;
use egui::epaint::ClippedPrimitive;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_SINGLETHREADED,
    D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIAdapter;

use super::Card;
use crate::canvas::Canvas;
use crate::error::{CallContext as _, DrawError, created};
use crate::films::Films;
use crate::painter::Painter;

pub(crate) struct Offscreen {
    card: Card,
    painter: Painter,
}

impl Offscreen {
    pub(crate) fn new() -> Result<Self, DrawError> {
        Self::on(software()?)
    }

    /// On a device that others draw with too: a film's.
    pub(crate) fn on(card: Card) -> Result<Self, DrawError> {
        let painter = Painter::exact(card.clone())?;
        Ok(Self { card, painter })
    }

    /// Draws a frame as a window does: takes the pictures of `delta`, paints `jobs`, lets go of what
    /// `delta` frees. The rows of the picture from the top, four bytes a pixel, red first, with
    /// premultiplied alpha.
    pub(crate) fn frame(
        &mut self,
        delta: &mut TexturesDelta,
        canvas: Canvas,
        jobs: &[ClippedPrimitive],
    ) -> Result<Vec<u8>, DrawError> {
        let taken = self.painter.take(delta);
        let drawn = taken.and_then(|()| self.paint(canvas, jobs));
        self.painter.free(delta);
        delta.clear();
        drawn
    }

    fn paint(&mut self, canvas: Canvas, jobs: &[ClippedPrimitive]) -> Result<Vec<u8>, DrawError> {
        let mut desc = D3D11_TEXTURE2D_DESC {
            Width: canvas.size[0],
            Height: canvas.size[1],
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0.cast_unsigned(),
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let drawn = self.texture(&desc)?;
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0.cast_unsigned();
        let read = self.texture(&desc)?;
        let mut target = None;
        // SAFETY: a texture of this device made to be drawn on; no desc takes the whole of it; the
        // out pointer is a valid local.
        unsafe { self.card.device.CreateRenderTargetView(&drawn, None, Some(&raw mut target)) }
            .context("CreateRenderTargetView(offscreen)")?;
        let target = created("CreateRenderTargetView(offscreen)", target)?;
        let films = Films::of(&self.card, canvas, jobs);
        self.painter.paint(&target, canvas, (jobs, &films))?;
        // SAFETY: two textures of this device with the same size and format.
        unsafe { self.card.context.CopyResource(&read, &drawn) };
        self.rows(&read, canvas.size)
    }

    fn texture(&self, desc: &D3D11_TEXTURE2D_DESC) -> Result<ID3D11Texture2D, DrawError> {
        let mut made = None;
        // SAFETY: the desc is valid for the call; no first content; the out pointer is a valid
        // local.
        unsafe { self.card.device.CreateTexture2D(desc, None, Some(&raw mut made)) }
            .context("CreateTexture2D(offscreen)")?;
        created("CreateTexture2D(offscreen)", made)
    }

    /// The rows of `texture`, one behind the other.
    fn rows(&self, texture: &ID3D11Texture2D, size: [u32; 2]) -> Result<Vec<u8>, DrawError> {
        let [width, height] = size.map(|side| side as usize);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: a texture made to be read, not mapped; the out pointer is a valid local.
        unsafe { self.card.context.Map(texture, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped)) }
            .context("Map(offscreen)")?;
        let mut rows = Vec::with_capacity(width * height * 4);
        for row in 0..height {
            // SAFETY: the mapped memory holds `height` rows, `RowPitch` bytes apart.
            let from = unsafe { mapped.pData.cast::<u8>().add(row * mapped.RowPitch as usize) };
            // SAFETY: each row holds `width` pixels of four bytes.
            rows.extend_from_slice(unsafe { std::slice::from_raw_parts(from, width * 4) });
        }
        // SAFETY: mapped above, and the pointers into it are used no more.
        unsafe { self.card.context.Unmap(texture, 0) };
        Ok(rows)
    }
}

/// A device on Windows' software renderer, for one thread.
fn software() -> Result<Card, DrawError> {
    let (mut device, mut context) = (None, None);
    // SAFETY: no adapter, as WARP asks; no module of our own; the out pointers are valid locals.
    unsafe {
        D3D11CreateDevice(
            None::<&IDXGIAdapter>,
            D3D_DRIVER_TYPE_WARP,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_SINGLETHREADED,
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            Some(&raw mut context),
        )
    }
    .context("D3D11CreateDevice(WARP)")?;
    Ok(Card {
        device: created("D3D11CreateDevice(WARP)", device)?,
        context: created("D3D11CreateDevice(WARP)", context)?,
    })
}
