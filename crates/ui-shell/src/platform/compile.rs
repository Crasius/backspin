//! The HLSL compiler (`D3DCompile` from `d3dcompiler_47.dll`, which ships with Windows), for the
//! test that writes the bytecode the crate ships (`crate::shaders`). No program calls it.
#![expect(unsafe_code, reason = "D3DCompile and its blobs")]

use windows::Win32::Graphics::Direct3D::Fxc::{
    D3DCOMPILE_ENABLE_STRICTNESS, D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCOMPILE_WARNINGS_ARE_ERRORS,
    D3DCompile,
};
use windows::Win32::Graphics::Direct3D::{ID3DBlob, ID3DInclude};
use windows::core::PCSTR;

/// The bytecode of `source`'s `entry` for `profile`, or what the compiler said against it.
pub(crate) fn compile(source: &str, entry: PCSTR, profile: PCSTR) -> Result<Vec<u8>, String> {
    let flags = D3DCOMPILE_OPTIMIZATION_LEVEL3
        | D3DCOMPILE_ENABLE_STRICTNESS
        | D3DCOMPILE_WARNINGS_ARE_ERRORS;
    let (mut code, mut log) = (None, None);
    // SAFETY: the source's pointer and length describe `source`; the entry point and the profile
    // are static C strings; no defines, no include handler; the out pointers are valid locals.
    let compiled = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None::<&ID3DInclude>,
            entry,
            profile,
            flags,
            0,
            &raw mut code,
            Some(&raw mut log),
        )
    };
    match (compiled, code) {
        (Ok(()), Some(code)) => Ok(bytes(&code).to_vec()),
        _ => {
            Err(log
                .map_or_default(|log: ID3DBlob| String::from_utf8_lossy(bytes(&log)).into_owned()))
        }
    }
}

fn bytes(blob: &ID3DBlob) -> &[u8] {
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
