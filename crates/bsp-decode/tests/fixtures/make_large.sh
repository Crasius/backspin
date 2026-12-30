#!/bin/sh
# make_large.sh <folder>: the large clips of the decoder's test and FFmpeg's hashes of their frames
# (README.md, The large clips). What this PC's cards do not encode is left out.
set -u
out=$1; mkdir -p "$out"

# clip <name> <size> <rate> <pixels> <planes> <encoder and its options..>; `way` decodes the reference
clip() {
    name=$1 size=$2 rate=$3 pixels=$4 planes=$5; shift 5
    # HEVC with its parameter sets in the sample entry alone, as the recorder writes it.
    case $name in *hevc*) tag="-tag:v hvc1" ;; *) tag="" ;; esac
    ffmpeg -hide_banner -loglevel error -y -f lavfi -i "testsrc2=size=$size:rate=$rate" -t 2 \
        -vf "format=$pixels" -c:v "$@" -g "$rate" -bf 0 -b:v 40M $tag "$out/$name.mp4" ||
        { echo "$name: not made here"; rm -f "$out/$name.mp4"; return; }
    # shellcheck disable=SC2086
    ffmpeg -hide_banner -loglevel error -y $way -i "$out/$name.mp4" \
        -vf "hwdownload,format=$pixels,format=$planes" -f framemd5 "$out/$name.framemd5"
}

windows="-hwaccel d3d11va -hwaccel_output_format d3d11"
nvidia="-hwaccel cuda -hwaccel_output_format cuda"
for shape in 2560x1440:144 3840x2160:60; do
    size=${shape%:*} rate=${shape#*:}
    way=$windows
    for codec in av1 hevc h264; do
        clip "nvidia-$codec-$size" "$size" "$rate" nv12 yuv420p "${codec}_nvenc"
        clip "amd-$codec-$size" "$size" "$rate" nv12 yuv420p "${codec}_amf"
    done
    for codec in av1 hevc; do
        clip "nvidia-$codec-10-$size" "$size" "$rate" p010le yuv420p10le "${codec}_nvenc"
    done
    way=$nvidia
    clip "nvidia-hevc-444-$size" "$size" "$rate" yuv444p yuv444p hevc_nvenc -profile:v rext
done
