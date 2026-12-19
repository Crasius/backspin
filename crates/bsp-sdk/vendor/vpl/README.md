# Vendored oneVPL headers

`include/vpl/` holds the headers of Intel's oneAPI Video Processing Library API 2.17 that the
oneVPL encoder and decoder need, unmodified. bsp-sdk does not compile them: the
Rust declarations in `src/platform/vpl/vpl_sys.rs` (structs, extended buffers, function types,
constants) and `src/platform/vpl/status.rs` (the `mfxStatus` names) are transcribed from them, and
the layout test checks them against what a C compiler makes of them.

| | |
|---|---|
| Upstream | https://github.com/intel/libvpl, commit `412c5cffe3022d5ebb8a955c3b30afe7bd2e3929` (`version.txt` 2.17.0) |
| Files | `api/vpl/mfxdefs.h`, `mfxdispatcherprefixedfunctions.h`, `mfxcommon.h`, `mfxstructures.h`, `mfxsession.h`, `mfxvideo.h`, `mfxmemory.h` |
| License | MIT, Intel Corporation; the notice is at the top of every header and in `LICENSE` |
| Runtime | `libmfx64-gen.dll` from Intel's GPU driver, loaded from the adapter's Driver Store folder (its registry value `DriverStorePathForVPL`) with no dispatcher; repo-lint RL018 holds the loader to that (`DRIVER_STORE_LOADERS`). Untested on an Intel GPU |

The headers pack their structures (`MFX_PACK_BEGIN_STRUCT_W_PTR` is `pack(8)` on x64, the usual
pack `pack(4)`), so the Rust side declares fields and reserved runs exactly as the compiler lays
them out, and the layout test is what makes them trustworthy.

## Layout probe

`layout_probe.c` prints the size and field offsets of every struct, the `mfxStatus` codes, the
constants bsp-sdk declares, the region capacity of `mfxExtEncoderROI`, and the DLL and export
names. It also type-checks the signatures of five exports without linking them. Its output is the
fixture `tests/fixtures/vpl_layout.txt`, which the (not ignored) test
`platform::vpl::layout_tests::ffi_declarations_match_the_vendored_headers` compares with
`size_of`, `offset_of!` and the constants of the Rust side, both ways.

Regenerate the fixture whenever the headers or the Rust declarations change: add the new items to
`layout_probe.c` and to `src/platform/vpl/layout_tests.rs`, then, from the repository root in a
`cmd` shell:

```
call "C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat"
cl /nologo /W4 /WX /wd4201 /TC /I crates\bsp-sdk\vendor\vpl\include /Fo:tmp\ /Fe:tmp\vpl_layout_probe.exe crates\bsp-sdk\vendor\vpl\layout_probe.c
tmp\vpl_layout_probe.exe > crates\bsp-sdk\tests\fixtures\vpl_layout.txt
```

`/wd4201` silences the anonymous unions and structs of the headers, which are standard C11 but a
level-4 warning in MSVC. `cmd` writes CRLF; git stores the fixture with LF, and the test reads
either.

## Updating the headers

1. Copy the new release's files listed above from `api/vpl/`, replace them and `LICENSE`, and
   update the commit above.
2. Diff the old and new headers for every struct, extended buffer and constant in `vpl_sys.rs`.
3. Regenerate the fixture and run the layout test. A runtime older than the API the session asks
   for fails `MFXInitialize`, and the open answers `EncodeError::DriverTooOld`.
