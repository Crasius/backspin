//! The painter without a window, on Windows' software renderer (WARP): the pictures of the tests
//! are the same on every machine, need no graphics card and can be made beside each other.
#![expect(unsafe_code, reason = "a D3D11 device, a texture to draw on and one to read back")]

use egui::TexturesDelta;
use egui::epaint::ClippedPrimitive;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CREATE_DEVICE_SINGLETHREADED, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11CreateDevice,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIAdapter;

use super::Card;
use super::readback::{pixels, texture};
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

    /// One that draws as a window does, noise and all.
    #[cfg(test)]
    pub(crate) fn of_window() -> Result<Self, DrawError> {
        let card = software()?;
        let painter = Painter::new(card.clone())?;
        Ok(Self { card, painter })
    }

    /// Whether the device still has a target to draw on, and a picture to read.
    #[cfg(test)]
    pub(crate) fn has_bound(&self) -> (bool, bool) {
        let (mut target, mut picture) = ([None], [None]);
        // SAFETY: a live context; the out pointers are valid locals.
        unsafe { self.card.context.OMGetRenderTargets(Some(&mut target), None) };
        // SAFETY: as above.
        unsafe { self.card.context.PSGetShaderResources(0, Some(&mut picture)) };
        (target[0].is_some(), picture[0].is_some())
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
        let desc = D3D11_TEXTURE2D_DESC {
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
        let drawn = texture(&self.card, &desc)?;
        let mut target = None;
        // SAFETY: a texture of this device made to be drawn on; no desc takes the whole of it; the
        // out pointer is a valid local.
        unsafe { self.card.device.CreateRenderTargetView(&drawn, None, Some(&raw mut target)) }
            .context("CreateRenderTargetView(offscreen)")?;
        let target = created("CreateRenderTargetView(offscreen)", target)?;
        let films = Films::of(&self.card, canvas, jobs);
        self.painter.paint(&target, canvas, (jobs, &films), None)?;
        pixels(&self.card, &drawn)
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
