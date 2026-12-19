# Vendored NVDEC and CUDA headers

`dynlink_cuda.h`, `dynlink_cuviddec.h` and `dynlink_nvcuvid.h` are FFmpeg's `nv-codec-headers`
for the CUDA driver API and NVIDIA's Video Codec SDK decode API (NVDEC 13.1), unmodified.
bsp-decode does not compile them: the Rust declarations in
`src/platform/nvdec/cuda_sys.rs` and `cuvid_sys.rs` are transcribed from them, and the layout
test checks them against what a C compiler makes of them. The export names the decoder loads
(`cuCtxPushCurrent_v2`, `cuvidMapVideoFrame64`, ...) are those of the same tag's
`dynlink_loader.h`, which is not vendored.

| | |
|---|---|
| Upstream | https://github.com/FFmpeg/nv-codec-headers, tag `n13.1.15.0` |
| Files | `include/ffnvcodec/dynlink_cuda.h`, `dynlink_cuviddec.h`, `dynlink_nvcuvid.h` |
| SHA-256 | `dynlink_cuda.h` `c970d5817120ea481ba29b9c603bdc9a386985d9fc98a47f6588030dcdba87c1` |
| | `dynlink_cuviddec.h` `0d9f490e8699a2e000904275d9e380e7ee9945e5717b95f920358013153c6377` |
| | `dynlink_nvcuvid.h` `c1290075d5d881e98c8f14dc5a23953a792f56971b172cf84ee0bc7aab6d1aab` |
| License | MIT; the notice is at the top of each header and in `LICENSE` |
| Runtime | `nvcuda.dll` and `nvcuvid.dll` from the NVIDIA driver, loaded from System32 |

## Layout probe

`layout_probe.c` prints the size, alignment, field offsets and constants of every header item
bsp-decode declares. Its output is the fixture `tests/fixtures/nvdec_layout.txt`, which the (not
ignored) test `platform::nvdec::layout_tests::ffi_declarations_match_the_vendored_headers`
compares with `size_of`, `align_of`, `offset_of!` and the constants of the Rust side, both ways.

Regenerate the fixture whenever the headers or the Rust declarations change: add the new items to
`layout_probe.c` and to `src/platform/nvdec/layout_tests.rs`, then, from the repository root in a
`cmd` shell:

```
call "C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat"
cl /nologo /W4 /WX /wd4201 /I crates\bsp-decode\vendor\nvdec /Fo:tmp\ /Fe:tmp\nvdec_layout_probe.exe crates\bsp-decode\vendor\nvdec\layout_probe.c
tmp\nvdec_layout_probe.exe > crates\bsp-decode\tests\fixtures\nvdec_layout.txt
```

`/wd4201` silences "nameless struct/union", an MSVC extension the headers rely on
(`CUVIDEOFORMATEX`, `CUVIDOPERATINGPOINTINFO`). `cmd` writes CRLF; git stores the fixture with LF
(`.gitattributes`), and the test reads either.

## Updating the headers

1. Download the new tag's three files, replace them, update the tag and the SHA-256 values above.
2. Diff the old and new headers for every struct, enum and macro in `cuda_sys.rs` and
   `cuvid_sys.rs`; new fields and changed reserved arrays shift offsets.
3. Regenerate the fixture and run the layout test. A newer API may need a newer driver; an older
   driver then fails to load an entry point and the clip does not play.
