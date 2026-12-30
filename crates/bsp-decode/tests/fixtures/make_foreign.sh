#!/bin/sh
# make_foreign.sh <folder> [name..]: small clips in the shapes other programs write and the recorder does not
# (README.md, The foreign clips), each with FFmpeg's hashes of its frames in the order they show.
set -u
out=$1; shift; mkdir -p "$out"
only=" $* "
# wanted <name>: every clip, or those the command names
wanted() { case $only in "  " | *" $1 "*) ;; *) return 1 ;; esac; }
size=320x180
quiet="ffmpeg -hide_banner -loglevel error -y"

# clip <name> <pixels> <encoder and its options..>: 24 frames, a keyframe every 12
clip() {
    name=$1 pixels=$2; shift 2
    wanted "$name" || return 0
    case $name in hevc*) tag="-tag:v hvc1" ;; *) tag="" ;; esac
    # shellcheck disable=SC2086
    $quiet -f lavfi -i "testsrc2=size=$size:rate=30" -frames:v 24 -vf "format=$pixels" \
        -color_primaries bt709 -color_trc bt709 -colorspace bt709 -color_range tv \
        -c:v "$@" $tag -movflags +faststart "$out/$name.mp4" || { echo "$name: not made"; return; }
    hashes "$name"
}
hashes() {
    $quiet -i "$out/$1.mp4" -fps_mode passthrough -f framemd5 "$out/$1.framemd5"
}
# again <name> <from> <filter>: the clip <from> with its headers rewritten
again() {
    wanted "$1" || return 0
    $quiet -i "$out/$2.mp4" -c copy -bsf:v "$3" -movflags +faststart "$out/$1.half.mp4" &&
        $quiet -i "$out/$1.half.mp4" -c copy -movflags +faststart "$out/$1.mp4"
    rm -f "$out/$1.half.mp4"; hashes "$1"
}

x264="libx264 -preset medium -crf 30 -g 12 -keyint_min 12"
x265="libx265 -preset medium -crf 32 -g 12"
own="log-level=error:keyint=12:min-keyint=12:scenecut=0"
svt="libsvtav1 -preset 8 -crf 45 -g 12"
aom="libaom-av1 -cpu-used 6 -crf 45 -b:v 0 -g 12"
# shellcheck disable=SC2086
{
    clip h264-plain yuv420p $x264 -bf 0
    clip h264-slices yuv420p $x264 -bf 0 -x264-params slices=4
    clip h264-b yuv420p $x264 -bf 2 -x264-params open-gop=0
    clip h264-open yuv420p $x264 -bf 2 -x264-params open-gop=1
    clip h264-422 yuv422p $x264 -bf 0
    clip h264-gray gray $x264 -bf 0
    clip h264-lossless yuv420p libx264 -preset medium -qp 0 -g 12 -bf 0 -frames:v 2
    clip h264-fields yuv420p $x264 -bf 0 -flags +ildct+ilme -x264-params tff=1
    clip hevc-plain yuv420p $x265 -x265-params "$own:bframes=0:open-gop=0"
    clip hevc-slices yuv420p $x265 -x265-params "$own:bframes=0:open-gop=0:ctu=32:slices=3"
    clip hevc-b yuv420p $x265 -x265-params "$own:bframes=3:open-gop=0"
    clip hevc-open yuv420p $x265 -x265-params "$own:bframes=3:open-gop=1"
    clip hevc-422 yuv422p10le $x265 -x265-params "$own:bframes=0:open-gop=0"
    clip av1-hidden yuv420p $svt -svtav1-params pred-struct=2
    clip av1-grain yuv420p $svt -svtav1-params pred-struct=1:film-grain=12:film-grain-denoise=0
    clip av1-switch yuv420p $svt -svtav1-params pred-struct=1:sframe-dist=4:sframe-mode=1
    clip av1-ids yuv420p $aom -usage realtime -lag-in-frames 0 -aom-params error-resilient=1
    clip av1-tiles yuv420p $aom -usage realtime -lag-in-frames 0 -tiles 2x2
    # A height SVT-AV1 does not round up beyond what its sequence header allows.
    size=320x192
    clip av1-resized yuv420p $svt -svtav1-params pred-struct=1:resize-mode=1:resize-denom=12
    clip av1-superres yuv420p $svt -svtav1-params pred-struct=2:superres-mode=1:superres-denom=12
}
again h264-crop h264-plain "h264_metadata=crop_left=6:crop_right=10:crop_top=4:crop_bottom=16"
again hevc-crop hevc-plain "hevc_metadata=crop_left=6:crop_right=10:crop_top=4:crop_bottom=16"
wanted h264-gaps || exit 0
# shellcheck disable=SC2086
$quiet -f lavfi -i "testsrc2=size=320x180:rate=30" -frames:v 48 -vf format=yuv420p -c:v $x264 -g 24 \
    -x264-params b-pyramid=strict:bframes=3:b-adapt=0:open-gop=0 -f h264 "$out/layers.h264" &&
    python -I "$(dirname "$0")/drop_layer.py" "$out/layers.h264" "$out/base.h264" &&
    $quiet -framerate 10 -f h264 -i "$out/base.h264" -c copy -bsf:v "setts=ts=N/(10*TB)" -movflags +faststart "$out/h264-gaps.mp4"
rm -f "$out/layers.h264" "$out/base.h264"; hashes h264-gaps
