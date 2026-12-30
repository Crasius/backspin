# bsp-decode test fixtures

| File | Holds |
|---|---|
| `nvdec_layout.txt` | The C layout of the NVDEC and CUDA declarations (`vendor/nvdec/README.md`, Layout probe) |
| `framemd5/av1.framemd5` | FFmpeg's MD5 of each frame of bsp-media's `testsrc.obu` (AV1 4:2:0, 90 frames) |
| `framemd5/hevc.framemd5`, `framemd5/h264.framemd5` | The same of `hevc_320x180_36.bin` and `h264_320x180_36.bin` (4:2:0, 36 frames) |
| `framemd5/hevc444.framemd5` | The same of `hevc444_320x180_36.bin` (HEVC 4:4:4, 36 frames) |
| `make_large.sh` | Makes the large clips below |
| `annex_b.py` | Writes an NVENC fixture of bsp-media as the Annex B stream FFmpeg reads |

The streams are bsp-media's synthetic fixtures (`crates/bsp-media/tests/fixtures/README.md`); no
recorded clip. FFmpeg hashes each picture's planes as `yuv420p` or `yuv444p` lays them out
(Y, then U, then V, without padding), the layout `bsp_decode::HostPicture` holds, so the ignored
`gpu` tests compare the hardware decoder's frames with these lists bit for bit. FFmpeg decodes
them once here, as the reference; the app and its tests never decode on the CPU.

Regenerate from the repository root with FFmpeg 7.1.1 (`libdav1d` for AV1, FFmpeg's own HEVC and
H.264 decoders):

```sh
M=crates/bsp-media/tests/fixtures F=crates/bsp-decode/tests/fixtures
mkdir -p tmp/annexb
for c in hevc h264 hevc444; do python -I $F/annex_b.py $M/${c}_320x180_36.bin tmp/annexb/$c.bin; done
ffmpeg -hide_banner -loglevel error -y -c:v libdav1d -i $M/testsrc.obu -f framemd5 $F/framemd5/av1.framemd5
ffmpeg -hide_banner -loglevel error -y -f hevc -i tmp/annexb/hevc.bin -f framemd5 $F/framemd5/hevc.framemd5
ffmpeg -hide_banner -loglevel error -y -f h264 -i tmp/annexb/h264.bin -f framemd5 $F/framemd5/h264.framemd5
ffmpeg -hide_banner -loglevel error -y -f hevc -i tmp/annexb/hevc444.bin -f framemd5 $F/framemd5/hevc444.framemd5
```

## The large clips

The ignored `gpu` test `every_frame_of_the_large_clips_matches_ffmpegs_hash_on_every_card` reads the
folder `BSP_DECODE_CLIPS` names (never committed): clips in the recorder's shape (no B-frames, a
keyframe a second) in every codec, depth and chroma it writes, at 2560 x 1440 and 144 fps and at
3840 x 2160 and 60 fps, from NVIDIA's and AMD's encoder, each with FFmpeg's list of its frames'
hashes beside it. `make_large.sh <folder>` makes them.

## The 1440p measurement clips

The ignored `measure` test of ui-player (`frames_shown_against_frames_due_on_the_gpu`) reads
FFmpeg's test pattern at 2560 x 1440 and 144 fps, 5 s, a keyframe every 144 frames (the
recorder's 1 s GOP), from `tmp/still-1440p/` (never committed). It skips a clip that is not
there. Generate them from the repository root (encoding only; about 220 MB):

```sh
out=tmp/still-1440p; mkdir -p $out
src="-f lavfi -i testsrc2=size=2560x1440:rate=144 -t 5"
ffmpeg -y $src -c:v libsvtav1 -preset 10 -g 144 -crf 30 -pix_fmt yuv420p $out/av1.mp4
ffmpeg -y $src -c:v libx265 -preset ultrafast -g 144 -bf 0 -crf 20 -pix_fmt yuv420p -tag:v hvc1 $out/hevc.mp4
ffmpeg -y $src -c:v libx264 -preset ultrafast -g 144 -bf 0 -crf 20 -pix_fmt yuv420p $out/h264.mp4
ffmpeg -y $src -c:v libx265 -preset ultrafast -g 144 -bf 0 -crf 20 -pix_fmt yuv444p -tag:v hvc1 $out/hevc444.mp4
```
