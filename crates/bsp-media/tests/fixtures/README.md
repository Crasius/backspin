# bsp-media test fixtures

Synthetic test patterns (RS-TEST-07), about 385 KB together. `src/test_support.rs` (the
`test-support` feature) splits them into the samples the writers take and writes them as clips
and recordings, for the tests of bsp-media and of the crates above it.

| File | Holds |
|---|---|
| `testsrc.obu` | AV1, 320x180, 30 fps, 3 s (90 frames), a keyframe every 30 frames, 8-bit 4:2:0, BT.709 limited range; a low-overhead OBU stream with temporal delimiters, as an encoder emits it |
| `sine.aac` | AAC-LC, 48 kHz stereo, 64 kb/s, a 1 kHz sine for 3 s (142 frames), ADTS framing; FFmpeg's native encoder primes 1024 samples |
| `hevc_320x180_36.bin`, `h264_320x180_36.bin` | HEVC (Main) and H.264 (High) as NVENC wrote them: 320x180, 30 fps, 36 frames, a keyframe every 30, 8-bit 4:2:0, 1 Mbit/s CBR of the encoder tests' moving pattern. The session's parameter sets, then every access unit (Annex B, the sets again on keyframes), each behind its length in four big-endian bytes |
| `hevc444_320x180_36.bin` | HEVC in 4:4:4 (the format range extensions profile) as NVENC wrote it from AYUV input: the same shape as `hevc_320x180_36.bin`; the pattern's Cr rises from left to right and its Cb is flat, so swapped chroma planes show |
| `hevc_1440p144_sets.bin`, `h264_1440p144_sets.bin` | The parameter sets alone of a 2560x1440 session at 144 fps and 100 Mbit/s (the same bytes as in `crates/bsp-encode/tests/fixtures/`) |

The NVENC streams come from bsp-encode's GPU test, which writes them to `tmp/codecs-probe/`
\[measured on an RTX 5090, driver 32.0.16.2101\]:

```sh
cargo test -p bsp-encode --test nvenc_gpu -- --ignored --test-threads=1 writes_what_nvenc_produced
```

The AV1 and AAC streams are generated from the repository root with FFmpeg 7.1.1 (libsvtav1 and the native AAC encoder):

```sh
ffmpeg -hide_banner -loglevel error -y -f lavfi -i testsrc2=size=320x180:rate=30 -t 3 \
  -c:v libsvtav1 -g 30 -svtav1-params pred-struct=1 -pix_fmt yuv420p \
  -color_primaries bt709 -color_trc bt709 -colorspace bt709 -color_range tv \
  -f obu crates/bsp-media/tests/fixtures/testsrc.obu
ffmpeg -hide_banner -loglevel error -y -f lavfi -i sine=frequency=1000:sample_rate=48000 -t 3 \
  -ac 2 -c:a aac -b:a 64k -f adts crates/bsp-media/tests/fixtures/sine.aac
```

`pred-struct=1` is SVT-AV1's low-delay structure: no frame is shown later than it is decoded,
like the recorder's encoder output.

bsp-media decodes none of these pictures. bsp-decode's GPU tests decode them and compare
every frame with the `ffmpeg -f framemd5` lists in `crates/bsp-decode/tests/fixtures/` (its
README has the commands).
