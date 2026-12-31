# Vendored NVENC header

`nvEncodeAPI.h` is NVIDIA's Video Codec SDK header for the NVENC C API 13.1, unmodified, as
FFmpeg's `nv-codec-headers` ship it. bsp-encode does not compile it: the Rust
declarations in `src/platform/nvenc/nvenc_sys*.rs` are transcribed from it, and the layout test checks
them against what a C compiler makes of it.

| | |
|---|---|
| Upstream | https://github.com/FFmpeg/nv-codec-headers, tag `n13.1.15.0` |
| File | `include/ffnvcodec/nvEncodeAPI.h` |
| SHA-256 | `8776fddcb8febc6aec4d73989b1f21831eb30306bc583da55b4bf0c14a1dc228` |
| License | MIT, NVIDIA Corporation; the notice is at the top of the header and in `LICENSE` |
| Runtime | `nvEncodeAPI64.dll` from the NVIDIA driver; it must report API 13.1 or newer |

## Layout probe

`layout_probe.c` prints the size, field offsets, bit-field positions, constants and GUIDs of
every header item bsp-encode declares. Its output is the fixture
`tests/fixtures/nvenc_layout.txt`, which the (not ignored) test
`platform::nvenc::layout_tests::ffi_declarations_match_the_vendored_header` compares with
`size_of`, `offset_of!` and the constants of the Rust side, both ways.

Regenerate the fixture whenever the header or the Rust declarations change: add the new items to
`layout_probe.c` and to `src/platform/nvenc/layout_tests.rs`, then, from the repository root in a
`cmd` shell:

```
call "C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat"
cl /nologo /W4 /WX /I crates\bsp-encode\vendor\nvenc /Fo:tmp\ /Fe:tmp\nvenc_layout_probe.exe crates\bsp-encode\vendor\nvenc\layout_probe.c
tmp\nvenc_layout_probe.exe > crates\bsp-encode\tests\fixtures\nvenc_layout.txt
```

`cmd` writes CRLF; git stores the fixture with LF (`.gitattributes`), and the test reads either.

## Updating the header

1. Download the new tag's `include/ffnvcodec/nvEncodeAPI.h`, replace the file, update the tag and
   the SHA-256 above.
2. Diff the old and new header for every struct, enum and macro in `nvenc_sys*.rs`; new fields
   and changed reserved arrays shift offsets.
3. Bump `NVENCAPI_MAJOR_VERSION` and `NVENCAPI_MINOR_VERSION` and the `*_VER` constants, regenerate
   the fixture and run the layout test. A newer header needs a driver that supports it; older
   drivers then fail to open with `EncodeError::DriverTooOld`.
