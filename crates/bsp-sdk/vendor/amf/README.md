# Vendored AMF headers

`include/` holds the headers of AMD's Advanced Media Framework SDK 1.5.3 that the AMF encoder
and the AMF decoder need, unmodified, in the SDK's own `core/` and
`components/` layout; `components/VideoDecoderUVD.h` is the decoder's, vendored for it from the
same commit and declared in Rust for it. bsp-sdk does not compile them: the Rust
declarations in `src/platform/amf/amf_sys.rs` (structs, vtables, results, constants) and
`src/platform/amf/props.rs` (property names and enum values) are transcribed from them, and the
layout test checks them against what a C compiler makes of them.

| | |
|---|---|
| Upstream | https://github.com/GPUOpen-LibrariesAndSDKs/AMF, commit `57ee0cfb0e1a08d9041f77435653794c1b012be0` ("AMF v1.5.3 release") |
| Files | `amf/public/include/core/*.h` and `amf/public/include/components/*.h`, the subset listed under `include/` |
| License | MIT, Advanced Micro Devices, Inc.; the notice is at the top of every header and in `LICENSE.txt` |
| Runtime | `amfrt64.dll` from the AMD driver, loaded from System32 only; `AMFInit` must accept header version 1.5.3 (runtime 1.4.37 does, measured on a Radeon iGPU) |

## Layout probe

`layout_probe.c` prints the size and field offsets of every struct, the slot offset of every
vtable entry, every `AMF_RESULT`, the constants and the property names per codec that bsp-sdk
declares, the `AMFBuffer` and `AMFContext1` interface ids, and the DLL and export names. Its output is the fixture
`tests/fixtures/amf_layout.txt`, which the (not ignored) test
`platform::amf::layout_tests::ffi_declarations_match_the_vendored_headers` compares with
`size_of`, `offset_of!`, the constants and the property strings of the Rust side, both ways.

Regenerate the fixture whenever the headers or the Rust declarations change: add the new items to
`layout_probe.c` and to `src/platform/amf/layout_tests.rs`, then, from the repository root in a
`cmd` shell:

```
call "C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat"
cl /nologo /W4 /WX /wd4201 /TC /I crates\bsp-sdk\vendor\amf\include /Fo:tmp\ /Fe:tmp\amf_layout_probe.exe crates\bsp-sdk\vendor\amf\layout_probe.c
tmp\amf_layout_probe.exe > crates\bsp-sdk\tests\fixtures\amf_layout.txt
```

`/wd4201` silences the anonymous union in `core/Variant.h`, which is standard C11 but a level-4
warning in MSVC. `cmd` writes CRLF; git stores the fixture with LF (`.gitattributes`), and the
test reads either.

## Updating the headers

1. Copy the new release's files listed under `include/` from `amf/public/include/`, replace them
   and `LICENSE.txt`, and update the commit above.
2. Diff the old and new headers for every vtable, struct, result and property in `amf_sys.rs` and
   `props.rs`; a new vtable entry shifts every slot after it.
3. Update `AMF_FULL_VERSION`, regenerate the fixture and run the layout test. A newer header
   needs a runtime that accepts it; an older runtime then fails to open with
   `EncodeError::DriverTooOld`.
