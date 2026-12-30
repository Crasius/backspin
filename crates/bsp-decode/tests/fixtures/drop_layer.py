"""drop_layer.py <in.h264> <out.h264>: an Annex B stream of x264 without its B-frames, and its sequence parameter
set saying that frame numbers may be missing (gaps_in_frame_num_value_allowed_flag), as a relay leaves a stream whose
upper temporal layer it dropped (README.md, The foreign clips)."""

import re
import sys

SLICE, IDR, SPS = 1, 5, 7


class Bits:
    def __init__(self, data):
        self.bits = "".join(f"{byte:08b}" for byte in data)
        self.at = 0

    def take(self, count):
        self.at += count
        return int(self.bits[self.at - count : self.at] or "0", 2)

    def ue(self):
        zeros = 0
        while self.take(1) == 0:
            zeros += 1
        return (1 << zeros) - 1 + self.take(zeros)


def bare(nal):
    """The payload without its emulation prevention bytes."""
    return re.sub(rb"\x00\x00\x03(?=[\x00-\x03]|$)", b"\x00\x00", nal)


def with_gaps(nal):
    """The parameter set of High profile, 4:2:0 without scaling lists, with the flag set."""
    data = bare(nal)
    b = Bits(data)
    b.take(32)  # the NAL header, the profile, the constraints and the level
    b.ue()
    assert (b.ue(), b.ue(), b.ue()) == (1, 0, 0) and b.take(2) == 0, "8-bit 4:2:0 without lists"
    b.ue()
    assert b.ue() == 0, "picture order type 0"
    b.ue()
    b.ue()  # max_num_ref_frames
    bits = b.bits[: b.at] + "1" + b.bits[b.at + 1 :]
    data = bytes(int(bits[at : at + 8], 2) for at in range(0, len(bits), 8))
    return re.sub(rb"\x00\x00(?=[\x00-\x03])", b"\x00\x00\x03", data)


def is_b(nal):
    b = Bits(bare(nal[1:16]))
    b.ue()
    return b.ue() % 5 == 1


with open(sys.argv[1], "rb") as source:
    units = [unit.rstrip(b"\x00") for unit in source.read().split(b"\x00\x00\x01")[1:]]
with open(sys.argv[2], "wb") as target:
    for unit in units:
        kind = unit[0] & 0x1F
        if kind in (SLICE, IDR) and is_b(unit):
            continue
        target.write(b"\x00\x00\x00\x01" + (with_gaps(unit) if kind == SPS else unit))
