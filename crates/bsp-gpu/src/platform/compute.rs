//! Compute passes: HLSL compiled once at start (`D3DCompile` from `d3dcompiler_47.dll`, which
//! ships with Windows), constant buffers rewritten only when the frame size changes, and the
//! bind, dispatch, unbind sequence every pass runs on the immediate context. Unbinding after the
//! dispatch keeps a texture from staying bound as a UAV or SRV while NVENC or a copy uses it.
//!
//! Every slot array the binds read lives in its owner (texture, buffer, sampler), so a dispatch
//! passes borrowed interface pointers: no reference counting, no allocation per frame.
#![expect(unsafe_code, reason = "D3DCompile, D3D11 object creation and the compute binds")]

use windows::Win32::Graphics::Direct3D::Fxc::{
    D3DCOMPILE_ENABLE_STRICTNESS, D3DCOMPILE_IEEE_STRICTNESS, D3DCOMPILE_OPTIMIZATION_LEVEL3,
    D3DCOMPILE_WARNINGS_ARE_ERRORS, D3DCompile,
};
use windows::Win32::Graphics::Direct3D::{ID3DBlob, ID3DInclude};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BUFFER_DESC, D3D11_COMPARISON_NEVER,
    D3D11_CS_DISPATCH_MAX_THREAD_GROUPS_PER_DIMENSION, D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
    D3D11_SAMPLER_DESC, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_USAGE_DEFAULT, ID3D11Buffer,
    ID3D11ClassLinkage, ID3D11ComputeShader, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11UnorderedAccessView,
};
use windows::core::{PCSTR, s};

use super::device::GpuDevice;
use crate::error::{CallContext, GpuError, created};

/// Thread groups per dimension of one dispatch at most, D3D11's limit.
pub(crate) const MAX_GROUPS_PER_DIMENSION: u32 = D3D11_CS_DISPATCH_MAX_THREAD_GROUPS_PER_DIMENSION;

/// How strictly the compiler keeps IEEE semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FloatRules {
    /// The compiler may fuse and reorder float math (the conversion).
    Fast,
    /// Every float operation stays as written, unfused (the region pass, bit-exact with the CPU).
    Ieee,
}

/// A compiled `cs_5_0` shader.
pub(crate) struct ComputeShader(ID3D11ComputeShader);

impl ComputeShader {
    pub(crate) fn compile(
        device: &GpuDevice,
        name: &'static str,
        source: &str,
        rules: FloatRules,
    ) -> Result<Self, GpuError> {
        let mut flags = D3DCOMPILE_OPTIMIZATION_LEVEL3
            | D3DCOMPILE_ENABLE_STRICTNESS
            | D3DCOMPILE_WARNINGS_ARE_ERRORS;
        if rules == FloatRules::Ieee {
            flags |= D3DCOMPILE_IEEE_STRICTNESS;
        }
        let mut code: Option<ID3DBlob> = None;
        let mut log: Option<ID3DBlob> = None;
        // SAFETY: the source pointer and length describe `source`; the entry point and target are
        // static C strings; no defines, no include handler; the out pointers are valid locals.
        let compiled = unsafe {
            D3DCompile(
                source.as_ptr().cast(),
                source.len(),
                PCSTR::null(),
                None,
                None::<&ID3DInclude>,
                s!("main"),
                s!("cs_5_0"),
                flags,
                0,
                &raw mut code,
                Some(&raw mut log),
            )
        };
        if compiled.is_err() {
            let log = log.as_ref().map(blob_text).unwrap_or_default();
            return Err(GpuError::ShaderCompile { name, log });
        }
        let code = created("D3DCompile", code)?;
        let mut shader = None;
        // SAFETY: the bytecode is the blob D3DCompile produced for cs_5_0; no class linkage.
        unsafe {
            device.device().CreateComputeShader(
                blob_bytes(&code),
                None::<&ID3D11ClassLinkage>,
                Some(&raw mut shader),
            )
        }
        .context("CreateComputeShader")?;
        Ok(Self(created("CreateComputeShader", shader)?))
    }
}

fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    // SAFETY: a valid blob; the pointer stays valid as long as the blob.
    let data = unsafe { blob.GetBufferPointer() };
    // SAFETY: as above.
    let len = unsafe { blob.GetBufferSize() };
    if data.is_null() {
        return &[];
    }
    // SAFETY: the blob owns `len` bytes at `data` for its lifetime, which the borrow ties to.
    unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len) }
}

fn blob_text(blob: &ID3DBlob) -> String {
    String::from_utf8_lossy(blob_bytes(blob)).trim_end_matches(['\0', '\n']).to_owned()
}

/// A default-usage constant buffer of `WORDS` 32-bit words (a multiple of 4).
pub(crate) struct ConstantBuffer<const WORDS: usize> {
    slot: [Option<ID3D11Buffer>; 1],
}

impl<const WORDS: usize> ConstantBuffer<WORDS> {
    pub(crate) fn new(device: &GpuDevice) -> Result<Self, GpuError> {
        const { assert!(WORDS.is_multiple_of(4) && WORDS > 0, "whole 16-byte registers") };
        let bytes = u32::try_from(WORDS * 4)
            .map_err(|_| GpuError::InvalidRegions("constant buffer too large"))?;
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: bytes,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0.cast_unsigned(),
            CPUAccessFlags: 0,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let mut buffer = None;
        // SAFETY: the desc is a valid local; no initial data; the out pointer is a valid local.
        unsafe { device.device().CreateBuffer(&raw const desc, None, Some(&raw mut buffer)) }
            .context("CreateBuffer(constants)")?;
        Ok(Self { slot: [Some(created("CreateBuffer(constants)", buffer)?)] })
    }

    /// Replaces the whole buffer; queued on the immediate context before the next dispatch.
    pub(crate) fn update(&self, device: &GpuDevice, words: &[u32; WORDS]) {
        let [Some(buffer)] = &self.slot else { return };
        // SAFETY: a constant buffer must be updated whole (no box); `words` is exactly its size.
        unsafe {
            device.context().UpdateSubresource(buffer, 0, None, words.as_ptr().cast(), 0, 0);
        };
    }
}

/// Bilinear filtering with clamped addressing, for the scaling taps.
pub(crate) struct LinearSampler([Option<ID3D11SamplerState>; 1]);

impl LinearSampler {
    pub(crate) fn new(device: &GpuDevice) -> Result<Self, GpuError> {
        let desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            BorderColor: [0.0; 4],
            MinLOD: 0.0,
            MaxLOD: f32::MAX,
        };
        let mut sampler = None;
        // SAFETY: the desc is a valid local; the out pointer is a valid local.
        unsafe { device.device().CreateSamplerState(&raw const desc, Some(&raw mut sampler)) }
            .context("CreateSamplerState")?;
        Ok(Self([Some(created("CreateSamplerState", sampler)?)]))
    }
}

/// The most source views a pass binds.
const MAX_SOURCES: usize = 4;

/// What one dispatch binds: the registers from t0 on, u0 to u(N-1), b0 and optionally s0.
pub(crate) struct Pass<'a, const WORDS: usize, const UAVS: usize> {
    pub(crate) shader: &'a ComputeShader,
    pub(crate) constants: &'a ConstantBuffer<WORDS>,
    pub(crate) sampler: Option<&'a LinearSampler>,
    /// At most [`MAX_SOURCES`].
    pub(crate) sources: &'a [Option<ID3D11ShaderResourceView>],
    pub(crate) targets: &'a [Option<ID3D11UnorderedAccessView>; UAVS],
}

#[expect(clippy::cast_possible_truncation, reason = "a pass binds one or two UAVs")]
const fn uav_count<const UAVS: usize>() -> u32 {
    UAVS as u32
}

/// Binds the pass, dispatches `groups` thread groups and unbinds the views again (module doc).
pub(crate) fn dispatch<const WORDS: usize, const UAVS: usize>(
    device: &GpuDevice,
    pass: &Pass<'_, WORDS, UAVS>,
    groups: [u32; 2],
) {
    let context = device.context();
    let _held = device.hold();
    let unbound: [Option<ID3D11UnorderedAccessView>; UAVS] = [const { None }; UAVS];
    // SAFETY: a compute shader of this device; no class instances.
    unsafe { context.CSSetShader(&pass.shader.0, None) };
    // SAFETY: one constant buffer of this device in slot b0.
    unsafe { context.CSSetConstantBuffers(0, Some(&pass.constants.slot)) };
    if let Some(sampler) = pass.sampler {
        // SAFETY: one sampler of this device in slot s0.
        unsafe { context.CSSetSamplers(0, Some(&sampler.0)) };
    }
    // SAFETY: shader resource views of this device in the slots from t0 on.
    unsafe { context.CSSetShaderResources(0, Some(pass.sources)) };
    let count = uav_count::<UAVS>();
    // SAFETY: the pointer addresses `UAVS` views of this device, the count passed; no counters.
    unsafe { context.CSSetUnorderedAccessViews(0, count, Some(pass.targets.as_ptr()), None) };
    // SAFETY: the group counts lie within `MAX_GROUPS_PER_DIMENSION` (checked by the callers).
    unsafe { context.Dispatch(groups[0], groups[1], 1) };
    let empty = [const { None }; MAX_SOURCES];
    let empty = empty.get(..pass.sources.len()).unwrap_or(&empty);
    // SAFETY: clears the slots bound above.
    unsafe { context.CSSetShaderResources(0, Some(empty)) };
    // SAFETY: the pointer addresses `UAVS` empty slots, the count passed.
    unsafe { context.CSSetUnorderedAccessViews(0, count, Some(unbound.as_ptr()), None) };
}
