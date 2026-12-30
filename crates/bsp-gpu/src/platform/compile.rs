//! The HLSL compiler (`D3DCompile` from `d3dcompiler_47.dll`, which ships with Windows), for the
//! test that writes the bytecode the crate ships (`crate::shaders`). No program calls it.
#![expect(unsafe_code, reason = "D3DCompile and its blobs")]

use windows::Win32::Graphics::Direct3D::Fxc::{
    D3DCOMPILE_ENABLE_STRICTNESS, D3DCOMPILE_IEEE_STRICTNESS, D3DCOMPILE_OPTIMIZATION_LEVEL3,
    D3DCOMPILE_WARNINGS_ARE_ERRORS, D3DCompile,
};
use windows::Win32::Graphics::Direct3D::{ID3DBlob, ID3DInclude};
use windows::core::{PCSTR, s};

/// How strictly the compiler keeps IEEE semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FloatRules {
    /// The compiler may fuse and reorder float math (the conversion).
    Fast,
    /// Every float operation stays as written, unfused (the region pass, bit-exact with the CPU).
    Ieee,
}

/// The `cs_5_0` bytecode of `source`'s `main`, or what the compiler said against it.
pub(crate) fn compile(source: &str, rules: FloatRules) -> Result<Vec<u8>, String> {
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
    match (compiled, code) {
        (Ok(()), Some(code)) => Ok(blob_bytes(&code).to_vec()),
        _ => Err(log
            .map(|log| String::from_utf8_lossy(blob_bytes(&log)).into_owned())
            .unwrap_or_default()),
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
