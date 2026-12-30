//! Turns a decoded picture into RGB on the graphics card ([`Press`]): one triangle over the target,
//! the clip's matrix and range in the shader. The pass binds everything it uses and lets go of the
//! picture; whoever draws holds the device around it (`bsp_gpu::GpuDevice::hold`).
#![expect(unsafe_code, reason = "D3D11 state objects, the binds and the draw")]

use bsp_gpu::{PictureFormat, PictureLease};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
    D3D11_BUFFER_DESC, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_FLOAT32_MAX, D3D11_SAMPLER_DESC,
    D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_VIEWPORT,
    ID3D11BlendState, ID3D11Buffer, ID3D11ClassInstance, ID3D11DepthStencilState,
    ID3D11DepthStencilView, ID3D11InputLayout, ID3D11PixelShader, ID3D11RasterizerState,
    ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D,
    ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};

use super::pipeline::{Slot, pixel_shader, vertex_shader};
use super::{Card, byte_size_of};
use crate::error::{CallContext as _, DrawError, created};
use crate::film::Colours;
use crate::shaders;

/// The shader's constants, in its order.
#[repr(C)]
struct Constants {
    range: [f32; 4],
    weights: [f32; 4],
    code: f32,
    order: i32,
    part: [f32; 2],
}

pub(crate) struct Press {
    corner: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    sampler: Slot<ID3D11SamplerState>,
    constants: Slot<ID3D11Buffer>,
}

impl Press {
    pub(crate) fn new(card: &Card) -> Result<Self, DrawError> {
        Ok(Self {
            corner: vertex_shader(card, shaders::SCREEN)?,
            pixel: pixel_shader(card, shaders::FILM)?,
            sampler: [Some(sampler(card)?)],
            constants: [Some(constants(card)?)],
        })
    }

    /// Draws `picture` over the whole of `target`, `size` pixels large.
    pub(crate) fn draw(
        &self,
        card: &Card,
        (picture, colours): (&PictureLease, &Colours),
        (target, size): (&Slot<ID3D11RenderTargetView>, [u32; 2]),
    ) {
        let context = &card.context;
        let none: Option<&[Option<ID3D11ClassInstance>]> = None;
        self.tell(card, picture, colours);
        // SAFETY: a live target of this device; no depth buffer.
        unsafe { context.OMSetRenderTargets(Some(target), None::<&ID3D11DepthStencilView>) };
        // SAFETY: no state is the documented default: no test, no blending, every triangle whole.
        unsafe { context.OMSetDepthStencilState(None::<&ID3D11DepthStencilState>, 0) };
        // SAFETY: as above.
        unsafe { context.OMSetBlendState(None::<&ID3D11BlendState>, None, u32::MAX) };
        // SAFETY: as above.
        unsafe { context.RSSetState(None::<&ID3D11RasterizerState>) };
        #[expect(clippy::cast_precision_loss, reason = "a picture has at most 16384 pixels a side")]
        let [width, height] = size.map(|side| side as f32);
        let viewport =
            D3D11_VIEWPORT { Width: width, Height: height, MaxDepth: 1.0, ..Default::default() };
        // SAFETY: a plain local the call copies.
        unsafe { context.RSSetViewports(Some(&[viewport])) };
        // SAFETY: the corners come from their number; nothing is read from a buffer.
        unsafe { context.IASetInputLayout(None::<&ID3D11InputLayout>) };
        // SAFETY: a plain value.
        unsafe { context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST) };
        // SAFETY: shaders, a buffer, a sampler and views of this device.
        unsafe { context.VSSetShader(&self.corner, none) };
        // SAFETY: as above.
        unsafe { context.PSSetShader(&self.pixel, none) };
        // SAFETY: as above.
        unsafe { context.VSSetConstantBuffers(0, Some(&self.constants)) };
        // SAFETY: as above.
        unsafe { context.PSSetConstantBuffers(0, Some(&self.constants)) };
        // SAFETY: as above.
        unsafe { context.PSSetSamplers(0, Some(&self.sampler)) };
        // SAFETY: as above; the lease holds the views beyond the draw.
        unsafe { context.PSSetShaderResources(0, Some(picture.views())) };
        // SAFETY: three corners, which the shader makes.
        unsafe { context.Draw(3, 0) };
        let nothing: [Option<ID3D11ShaderResourceView>; 2] = [None, None];
        // SAFETY: lets go of the views, so the next copy into the picture meets no reader.
        unsafe { context.PSSetShaderResources(0, Some(&nothing)) };
        // SAFETY: lets go of the target, which is read or shown next.
        unsafe { context.OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>) };
    }

    fn tell(&self, card: &Card, picture: &PictureLease, colours: &Colours) {
        let [Some(constants)] = &self.constants else { return };
        let (order, code) = match picture.format() {
            PictureFormat::Nv12 => (0, 255.0),
            // The ten bits stand in the upper ones of sixteen.
            PictureFormat::P010 => (0, 65_535.0 / 64.0),
            PictureFormat::Ayuv => (1, 255.0),
            PictureFormat::Y410 => (2, 1023.0),
        };
        let (shown, stored) = (picture.shown(), picture.stored());
        #[expect(clippy::cast_precision_loss, reason = "a picture has at most 16384 pixels a side")]
        let part = |shown: u32, stored: u32| shown as f32 / stored.max(1) as f32;
        let words = Constants {
            range: colours.range,
            weights: colours.weights,
            code,
            order,
            part: [part(shown.width, stored.width), part(shown.height, stored.height)],
        };
        let words = (&raw const words).cast();
        // SAFETY: the buffer is replaced whole (no box) and has the constants' size.
        unsafe { card.context.UpdateSubresource(constants, 0, None, words, 0, 0) };
    }
}

/// A texture to draw a picture into and to read it from.
pub(crate) struct Sheet {
    pub(crate) target: Slot<ID3D11RenderTargetView>,
    pub(crate) view: Slot<ID3D11ShaderResourceView>,
    pub(crate) size: [u32; 2],
}

impl Sheet {
    pub(crate) fn new(card: &Card, size: [u32; 2]) -> Result<Self, DrawError> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size[0],
            Height: size[1],
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0).cast_unsigned(),
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut texture = None;
        // SAFETY: the desc and the out pointer are valid locals; no first content.
        unsafe { card.device.CreateTexture2D(&raw const desc, None, Some(&raw mut texture)) }
            .context("CreateTexture2D(film)")?;
        let texture: ID3D11Texture2D = created("CreateTexture2D(film)", texture)?;
        let (mut target, mut view) = (None, None);
        // SAFETY: a texture of this device made for it; no desc takes the whole of it; the out
        // pointer is a valid local.
        unsafe { card.device.CreateRenderTargetView(&texture, None, Some(&raw mut target)) }
            .context("CreateRenderTargetView(film)")?;
        // SAFETY: as above.
        unsafe { card.device.CreateShaderResourceView(&texture, None, Some(&raw mut view)) }
            .context("CreateShaderResourceView(film)")?;
        let target = [Some(created("CreateRenderTargetView(film)", target)?)];
        let view = [Some(created("CreateShaderResourceView(film)", view)?)];
        Ok(Self { target, view, size })
    }
}

fn sampler(card: &Card) -> Result<ID3D11SamplerState, DrawError> {
    let desc = D3D11_SAMPLER_DESC {
        Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
        MaxLOD: D3D11_FLOAT32_MAX,
        ..D3D11_SAMPLER_DESC::default()
    };
    let mut made = None;
    // SAFETY: the desc and the out pointer are valid locals.
    unsafe { card.device.CreateSamplerState(&raw const desc, Some(&raw mut made)) }
        .context("CreateSamplerState(film)")?;
    created("CreateSamplerState(film)", made)
}

fn constants(card: &Card) -> Result<ID3D11Buffer, DrawError> {
    const { assert!(size_of::<Constants>() == 48, "whole registers of the shader") };
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_size_of::<Constants>(),
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0.cast_unsigned(),
        ..D3D11_BUFFER_DESC::default()
    };
    let mut made = None;
    // SAFETY: the desc and the out pointer are valid locals; no first content.
    unsafe { card.device.CreateBuffer(&raw const desc, None, Some(&raw mut made)) }
        .context("CreateBuffer(film)")?;
    created("CreateBuffer(film)", made)
}
