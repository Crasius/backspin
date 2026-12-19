"""Writes one of bsp-media's NVENC fixtures (`crates/bsp-media/tests/fixtures/*_36.bin`: units behind
their length in four big-endian bytes) as the Annex B byte stream FFmpeg reads, for the frame
hashes in `framemd5/` (README.md beside this file). Usage: annex_b.py <in.bin> <out>."""

import struct
import sys


def main() -> None:
    source, target = sys.argv[1], sys.argv[2]
    data = open(source, "rb").read()
    out = bytearray()
    at = 0
    while at < len(data):
        (length,) = struct.unpack(">I", data[at:at + 4])
        out += data[at + 4:at + 4 + length]
        at += 4 + length
    open(target, "wb").write(out)


if __name__ == "__main__":
    main()
