//! The fixed part of drawing: shaders, blending, clipping and the vertex layout, made once for a
//! device, and the bind of all of it before a frame's draws. A frame binds everything it uses,
//! because the context may have drawn something else since.
#![expect(unsafe_code, reason = "D3D11 state objects and the binds")]

use egui::epaint::Vertex;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BLEND_DESC, D3D11_BLEND_INV_DEST_ALPHA,
    D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BLEND_ZERO,
    D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_CULL_NONE, D3D11_FILL_SOLID,
    D3D11_INPUT_ELEMENT_DESC, D3D11_INPUT_PER_VERTEX_DATA, D3D11_RASTERIZER_DESC,
    D3D11_RENDER_TARGET_BLEND_DESC, D3D11_USAGE_DEFAULT, D3D11_VIEWPORT, ID3D11BlendState,
    ID3D11Buffer, ID3D11ClassInstance, ID3D11ClassLinkage, ID3D11DepthStencilState,
    ID3D11DepthStencilView, ID3D11DeviceContext1, ID3D11InputLayout, ID3D11PixelShader,
    ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32_FLOAT,
};
use windows::core::{Interface as _, PCSTR, s};

use super::meshes::Place;
use super::{Card, byte_size_of};
use crate::error::{CallContext as _, DrawError, created};
use crate::shaders;

/// How a draw's colours meet what is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Blend {
    /// Over it, with premultiplied alpha.
    Over,
    /// Nothing stays: what lies below the interface shows.
    Clear,
}

/// One bind slot, as Direct3D's signature wants it.
pub(crate) type Slot<T> = [Option<T>; 1];

pub(crate) struct Pipeline {
    layout: ID3D11InputLayout,
    corner: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    over: ID3D11BlendState,
    clear: ID3D11BlendState,
    clipped: ID3D11RasterizerState,
    /// The canvas's size in points, as the corners' shader reads it.
    canvas: Slot<ID3D11Buffer>,
}

impl Pipeline {
    /// The pipeline with the pixel shader `pixel` (one of [`shaders`]).
    pub(crate) fn new(card: &Card, pixel: &[u8]) -> Result<Self, DrawError> {
        Ok(Self {
            layout: layout(card)?,
            corner: vertex_shader(card, shaders::CORNER)?,
            pixel: pixel_shader(card, pixel)?,
            over: blend_state(card, Blend::Over)?,
            clear: blend_state(card, Blend::Clear)?,
            clipped: clipped_state(card)?,
            canvas: [Some(canvas_buffer(card)?)],
        })
    }

    /// Binds all of it for draws onto `target`, `size` pixels large, `points` in egui's points.
    pub(crate) fn bind(
        &self,
        card: &Card,
        target: &Slot<ID3D11RenderTargetView>,
        size: [f32; 2],
        points: [f32; 2],
    ) {
        let context = &card.context;
        let none: Option<&[Option<ID3D11ClassInstance>]> = None;
        // SAFETY: a live target of this device; no depth buffer.
        unsafe { context.OMSetRenderTargets(Some(target), None::<&ID3D11DepthStencilView>) };
        // SAFETY: no state is the documented default, which without a depth buffer tests nothing.
        unsafe { context.OMSetDepthStencilState(None::<&ID3D11DepthStencilState>, 0) };
        let viewport = D3D11_VIEWPORT {
            Width: size[0],
            Height: size[1],
            MaxDepth: 1.0,
            ..D3D11_VIEWPORT::default()
        };
        // SAFETY: a plain local the call copies.
        unsafe { context.RSSetViewports(Some(&[viewport])) };
        // SAFETY: a state object of this device.
        unsafe { context.RSSetState(&self.clipped) };
        // SAFETY: as above.
        unsafe { context.IASetInputLayout(&self.layout) };
        // SAFETY: a plain value.
        unsafe { context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST) };
        // SAFETY: a shader of this device without class linkage.
        unsafe { context.VSSetShader(&self.corner, none) };
        // SAFETY: as above.
        unsafe { context.PSSetShader(&self.pixel, none) };
        if let [Some(canvas)] = &self.canvas {
            let words = [points[0], points[1], 0.0, 0.0_f32];
            // SAFETY: a constant buffer is replaced whole (no box); `words` is exactly its size.
            unsafe { context.UpdateSubresource(canvas, 0, None, words.as_ptr().cast(), 0, 0) };
        }
        // SAFETY: a buffer of this device made for constants.
        unsafe { context.VSSetConstantBuffers(0, Some(&self.canvas)) };
    }
    pub(crate) fn blend(&self, card: &Card, blend: Blend) {
        let state = match blend {
            Blend::Over => &self.over,
            Blend::Clear => &self.clear,
        };
        // SAFETY: a state object of this device; no blend factor is in use; every sample counts.
        unsafe { card.context.OMSetBlendState(state, None, u32::MAX) };
    }
}

/// Lets go of the target and the picture a frame bound.
pub(crate) fn let_go(card: &Card) {
    let nothing: Slot<ID3D11ShaderResourceView> = [None];
    // SAFETY: unbinds the picture.
    unsafe { card.context.PSSetShaderResources(0, Some(&nothing)) };
    // SAFETY: unbinds the target.
    unsafe { card.context.OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>) };
}

/// Fills `target`, or some areas of it, with nothing: no color and no alpha.
pub(crate) fn empty(
    card: &Card,
    target: &ID3D11RenderTargetView,
    areas: Option<&[RECT]>,
) -> Result<(), DrawError> {
    const NOTHING: [f32; 4] = [0.0; 4];
    let Some(areas) = areas else {
        // SAFETY: a live target of this device.
        unsafe { card.context.ClearRenderTargetView(target, &NOTHING) };
        return Ok(());
    };
    let context: ID3D11DeviceContext1 =
        card.context.cast().context("QueryInterface(ID3D11DeviceContext1)")?;
    // SAFETY: as above; the call copies the color and the areas.
    unsafe { context.ClearView(target, &NOTHING, Some(areas)) };
    Ok(())
}

/// Binds the buffers the draws read their triangles from.
pub(crate) fn bind_meshes(card: &Card, vertices: &ID3D11Buffer, indices: &ID3D11Buffer) {
    let vertices = Some(vertices.clone());
    let (stride, offset) = (byte_size_of::<Vertex>(), 0_u32);
    // SAFETY: one buffer of this device with its stride and offset, all valid locals.
    unsafe {
        card.context.IASetVertexBuffers(
            0,
            1,
            Some(&raw const vertices),
            Some(&raw const stride),
            Some(&raw const offset),
        );
    };
    // SAFETY: a buffer of this device made for indices, which are egui's `u32`.
    unsafe { card.context.IASetIndexBuffer(indices, DXGI_FORMAT_R32_UINT, 0) };
}

/// The next draws stay inside `area`.
pub(crate) fn clip(card: &Card, area: RECT) {
    // SAFETY: a plain local the call copies.
    unsafe { card.context.RSSetScissorRects(Some(&[area])) };
}

/// The next draws read the picture of `view`.
pub(crate) fn bind_picture(
    card: &Card,
    view: &Slot<ID3D11ShaderResourceView>,
    sampler: &Slot<ID3D11SamplerState>,
) {
    // SAFETY: a view of this device, held by its owner beyond the draws of the frame.
    unsafe { card.context.PSSetShaderResources(0, Some(view)) };
    // SAFETY: a sampler of this device, held likewise.
    unsafe { card.context.PSSetSamplers(0, Some(sampler)) };
}

/// Draws the triangles at `place` in the bound buffers.
pub(crate) fn draw(card: &Card, place: Place) {
    // SAFETY: the place lies in the buffers `Meshes::fill` wrote; Direct3D reads nothing beyond a
    // bound buffer (it gives zeros there).
    unsafe { card.context.DrawIndexed(place.indices, place.first_index, place.first_vertex) };
}

pub(super) fn vertex_shader(card: &Card, code: &[u8]) -> Result<ID3D11VertexShader, DrawError> {
    let mut made = None;
    // SAFETY: bytecode of ours, which the runtime checks before it reads it as a shader; no class
    // linkage; the out pointer is a valid local.
    unsafe {
        card.device.CreateVertexShader(code, None::<&ID3D11ClassLinkage>, Some(&raw mut made))
    }
    .context("CreateVertexShader")?;
    created("CreateVertexShader", made)
}

pub(super) fn pixel_shader(card: &Card, code: &[u8]) -> Result<ID3D11PixelShader, DrawError> {
    let mut made = None;
    // SAFETY: as for the corners' shader.
    unsafe {
        card.device.CreatePixelShader(code, None::<&ID3D11ClassLinkage>, Some(&raw mut made))
    }
    .context("CreatePixelShader")?;
    created("CreatePixelShader", made)
}

/// egui's [`Vertex`] as it lies in memory.
fn layout(card: &Card) -> Result<ID3D11InputLayout, DrawError> {
    let element = |name: PCSTR, format: DXGI_FORMAT, offset| D3D11_INPUT_ELEMENT_DESC {
        SemanticName: name,
        SemanticIndex: 0,
        Format: format,
        InputSlot: 0,
        AlignedByteOffset: offset,
        InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
        InstanceDataStepRate: 0,
    };
    const { assert!(size_of::<Vertex>() == 20, "two positions and a color without a gap") };
    let elements = [
        element(s!("POSITION"), DXGI_FORMAT_R32G32_FLOAT, 0),
        element(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, 8),
        element(s!("COLOR"), DXGI_FORMAT_R8G8B8A8_UNORM, 16),
    ];
    let mut made = None;
    // SAFETY: the names are static C strings and the signature is the corners' shader's; the out
    // pointer is a valid local.
    unsafe { card.device.CreateInputLayout(&elements, shaders::CORNER, Some(&raw mut made)) }
        .context("CreateInputLayout")?;
    created("CreateInputLayout", made)
}

fn blend_state(card: &Card, blend: Blend) -> Result<ID3D11BlendState, DrawError> {
    let (color, alpha, rest) = match blend {
        // Premultiplied colors; the alpha of what is covered counts for the rest.
        Blend::Over => (D3D11_BLEND_ONE, D3D11_BLEND_INV_DEST_ALPHA, D3D11_BLEND_INV_SRC_ALPHA),
        Blend::Clear => (D3D11_BLEND_ZERO, D3D11_BLEND_ZERO, D3D11_BLEND_ZERO),
    };
    let rest_alpha = if blend == Blend::Over { D3D11_BLEND_ONE } else { D3D11_BLEND_ZERO };
    let target = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: true.into(),
        SrcBlend: color,
        DestBlend: rest,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: alpha,
        DestBlendAlpha: rest_alpha,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        #[expect(clippy::cast_possible_truncation, reason = "four bits, one for each channel")]
        RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
    };
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0] = target;
    let mut made = None;
    // SAFETY: the desc and the out pointer are valid locals.
    unsafe { card.device.CreateBlendState(&raw const desc, Some(&raw mut made)) }
        .context("CreateBlendState")?;
    created("CreateBlendState", made)
}

/// Both sides of a triangle, cut at the clip rectangle: egui winds its triangles either way.
fn clipped_state(card: &Card) -> Result<ID3D11RasterizerState, DrawError> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        ScissorEnable: true.into(),
        DepthClipEnable: true.into(),
        ..D3D11_RASTERIZER_DESC::default()
    };
    let mut made = None;
    // SAFETY: the desc and the out pointer are valid locals.
    unsafe { card.device.CreateRasterizerState(&raw const desc, Some(&raw mut made)) }
        .context("CreateRasterizerState")?;
    created("CreateRasterizerState", made)
}

/// One register of the corners' shader: the canvas's size and two words of nothing.
fn canvas_buffer(card: &Card) -> Result<ID3D11Buffer, DrawError> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: 16,
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0.cast_unsigned(),
        ..D3D11_BUFFER_DESC::default()
    };
    let mut made = None;
    // SAFETY: the desc and the out pointer are valid locals; no first content.
    unsafe { card.device.CreateBuffer(&raw const desc, None, Some(&raw mut made)) }
        .context("CreateBuffer(canvas)")?;
    created("CreateBuffer(canvas)", made)
}
