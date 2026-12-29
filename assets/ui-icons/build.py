"""Draws the app's own icon set: one SVG per icon next to this script, in a solid glyph
style. Filled silhouettes on a 24 by 24 grid, 3 px strokes where a
shape is a line, details as negative cut-outs (1.5 px seams, 2 to 2.75 px where the cut is the
symbol itself, so it reads at 16 px), one colour: white, which the app tints.

Run: python -I build.py [review.html] (writes the SVGs next to this file; with an argument, also a
review sheet of every icon at 16, 20 and 24 px on the dark and the light ground).

`crates/ui-theme/src/theme/icons.rs` embeds each file by its name; a new icon is a new entry in
ICONS below and a new row in that table.
"""

import math
import sys
from pathlib import Path

HERE = Path(__file__).parent


def f(v):
    s = f"{v:.2f}".rstrip("0").rstrip(".")
    return "0" if s == "-0" else s


def circle_path(cx, cy, r):
    return (f"M{f(cx + r)} {f(cy)}a{f(r)} {f(r)} 0 1 0 {f(-2 * r)} 0"
            f"a{f(r)} {f(r)} 0 1 0 {f(2 * r)} 0z")


def star(cx, cy, ro, ri):
    pts = []
    for i in range(10):
        r = ro if i % 2 == 0 else ri
        a = math.radians(-90 + i * 36)
        pts.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    return "M" + " L".join(f"{f(x)} {f(y)}" for x, y in pts) + "Z"


def gear(cx, cy, n, ro, ri, half_out, half_root, rot=0.0):
    pts = []
    step = 360 / n
    for i in range(n):
        t = rot + i * step - 90
        for ang, r in ((t - half_root, ri), (t - half_out, ro), (t + half_out, ro), (t + half_root, ri)):
            a = math.radians(ang)
            pts.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    return "M" + " L".join(f"{f(x)} {f(y)}" for x, y in pts) + "Z"


def p(d, extra=""):
    return f'<path d="{d}"{extra}/>'


def rect(x, y, w, h, rx=0, extra=""):
    r = f' rx="{f(rx)}"' if rx else ""
    return f'<rect x="{f(x)}" y="{f(y)}" width="{f(w)}" height="{f(h)}"{r}{extra}/>'


def disc(cx, cy, r, extra=""):
    return f'<circle cx="{f(cx)}" cy="{f(cy)}" r="{f(r)}"{extra}/>'


def line(width, cap="round"):
    return (f' fill="none" stroke="#fff" stroke-width="{f(width)}" stroke-linecap="{cap}"'
            ' stroke-linejoin="round"')


def cut(width, cap="round"):
    """A negative stroke inside a mask."""
    return (f' fill="none" stroke="#000" stroke-width="{f(width)}" stroke-linecap="{cap}"'
            ' stroke-linejoin="round"')


BLACK = ' fill="#000"'
LINE3 = line(3)
LINE275 = line(2.75)
LINE25 = line(2.5)
# Filled shapes with softened corners.
SOFT = ' stroke="#fff" stroke-width="1.5" stroke-linejoin="round"'
SOFT1 = ' stroke="#fff" stroke-width="1" stroke-linejoin="round"'
EVENODD = ' fill-rule="evenodd"'

_mask_ids = iter(range(1_000))


def masked(body, cuts, base=""):
    """`body` with the negative cut-outs `cuts` (black in the mask), then `base` on top."""
    mid = f"m{next(_mask_ids)}"
    return (f'<defs><mask id="{mid}" maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24">'
            f'<rect width="24" height="24" fill="#fff"/>{cuts}</mask></defs>'
            f'<g mask="url(#{mid})">{body}</g>{base}')


def mirror(body):
    return f'<g transform="matrix(-1 0 0 1 24 0)">{body}</g>'


def turn(degrees, body):
    return f'<g transform="rotate({f(degrees)} 12 12)">{body}</g>'


# ---------------------------------------------------------------- shared parts
def speaker():
    return p("M3 8.5h4.5L13 4v16l-5.5-4.5H3z", SOFT1)


def speaker_simple():
    return p("M5 9h3.5L14 4.5v15L8.5 15H5z", SOFT1)


def triangle_right(x0, x1, top, bottom):
    return f"M{f(x0)} {f(top)}V{f(bottom)}L{f(x1)} {f((top + bottom) / 2)}z"


def clockwise_arrow():
    """An open circle turning clockwise, its head at the top pointing into the gap."""
    return p("M19 13A7 7 0 1 1 12 6", LINE3) + p("M18 6L11.5 1.75V10.25z", SOFT)


def check_cut():
    return p("M7.25 12.25l3.25 3.25 6.25-6.5", cut(2.5))


def eye():
    return p("M1.75 12C4 7.25 7.75 5 12 5s8 2.25 10.25 7c-2.25 4.75-6 7-10.25 7S4 16.75 1.75 12z")


def slashed(body, slash="M4 3.5l16 17"):
    """`body` with a slash through it, parted from it by a gap on either side."""
    return masked(body, p(slash, cut(5.25))) + p(slash, LINE25)


def exclamation_cut(top, bottom, dot):
    return p(f"M12 {f(top)}V{f(bottom)}", cut(2.75)) + disc(12, dot, 1.6, BLACK)


STAR = star(12, 12.75, 9.25, 4.1)

ICONS = {
    # Arrows: a 3 px shaft and a solid head.
    "arrow_left": p("M10 12h9.75", LINE3) + p("M3.5 12L11 5.25v13.5z", SOFT),
    "arrow_right": mirror(p("M10 12h9.75", LINE3) + p("M3.5 12L11 5.25v13.5z", SOFT)),
    "arrow_up": turn(90, p("M10 12h9.75", LINE3) + p("M3.5 12L11 5.25v13.5z", SOFT)),
    "arrow_down": turn(-90, p("M10 12h9.75", LINE3) + p("M3.5 12L11 5.25v13.5z", SOFT)),
    "arrow_line_left": rect(2.75, 4, 3, 16, 1) + p("M8.5 12L15 6.25v11.5z", SOFT)
                       + p("M14 12h7", LINE3),
    "arrow_line_right": mirror(rect(2.75, 4, 3, 16, 1) + p("M8.5 12L15 6.25v11.5z", SOFT)
                               + p("M14 12h7", LINE3)),
    "arrow_clockwise": clockwise_arrow(),
    "arrow_counter_clockwise": mirror(clockwise_arrow()),
    # Play the clip again from its start: the circle turning back around a small play head.
    "replay": mirror(clockwise_arrow()) + p("M10.25 10v6l5-3z", SOFT1),
    # Loop the kept part: two arrows chasing each other round a rounded square.
    "repeat": p("M4 11.5V10a3.5 3.5 0 0 1 3.5-3.5H17 M20 12.5V14a3.5 3.5 0 0 1-3.5 3.5H7", LINE3)
              + p("M21.75 6.5L16.5 2.5v8z M2.25 17.5l5.25 4v-8z", SOFT1),
    "arrow_square_out": p("M10.5 4.25H6.25a2 2 0 0 0-2 2v11.5a2 2 0 0 0 2 2h11.5a2 2 0 0 0 2-2V13.5",
                          LINE275)
                        + p("M11 13l6.5-6.5", LINE3) + p("M21 3v8l-8-8z", SOFT),
    # Carets: 3 px chevrons; with a bar, a frame step.
    "caret_down": p("M6 9.5l6 6 6-6", LINE3),
    "caret_up": p("M6 14.5l6-6 6 6", LINE3),
    "caret_left": p("M15 5.5L8.5 12l6.5 6.5", LINE3),
    "caret_right": p("M9 5.5l6.5 6.5L9 18.5", LINE3),
    "caret_line_left": rect(4.5, 5, 3, 14, 1) + p("M17.5 6l-6 6 6 6", LINE3),
    "caret_line_right": rect(16.5, 5, 3, 14, 1) + p("M6.5 6l6 6-6 6", LINE3),
    # Transport.
    "play": p("M7 4.75v14.5L19 12z", SOFT),
    "pause": rect(5.75, 4.5, 4.75, 15, 1) + rect(13.5, 4.5, 4.75, 15, 1),
    "stop": rect(5, 5, 14, 14, 2.5),
    "record": disc(12, 12, 8),
    "skip_back": rect(4.5, 5, 3, 14, 1) + p("M19 5.75v12.5L10 12z", SOFT),
    "skip_forward": mirror(rect(4.5, 5, 3, 14, 1) + p("M19 5.75v12.5L10 12z", SOFT)),
    "rewind": mirror(p(triangle_right(2.75, 10.5, 6.25, 17.75), SOFT1)
                     + p(triangle_right(13, 20.75, 6.25, 17.75), SOFT1)),
    "fast_forward": p(triangle_right(2.75, 10.5, 6.25, 17.75), SOFT1)
                    + p(triangle_right(13, 20.75, 6.25, 17.75), SOFT1),
    # Sound.
    "speaker_high": speaker() + p("M16 9a4 4 0 0 1 0 6 M18.75 6.25a8 8 0 0 1 0 11.5", LINE25),
    "speaker_x": speaker() + p("M15.75 8.75l5.5 5.5 M21.25 8.75l-5.5 5.5", LINE25),
    "speaker_simple_high": speaker_simple() + p("M17.5 8.5a5 5 0 0 1 0 7", LINE25),
    "speaker_simple_x": speaker_simple() + p("M17 10l4 4 M21 10l-4 4", LINE25),
    "microphone": rect(8.5, 2.5, 7, 12, 3.5) + p("M5.5 11.5a6.5 6.5 0 0 0 13 0 M12 18v3.25", LINE25),
    "microphone_slash": slashed(rect(8.5, 2.5, 7, 12, 3.5)
                                + p("M5.5 11.5a6.5 6.5 0 0 0 13 0 M12 18v3.25", LINE25)),
    "music_note": p("M8.5 17.5V6.5l10-2.5v11.25", LINE25) + p("M8.5 6.5l10-2.5v3.5l-10 2.5z", SOFT1)
                  + disc(6.25, 17.75, 3.5) + disc(16.25, 15.5, 3.5),
    "headphones": p("M4.75 15v-2.75a7.25 7.25 0 0 1 14.5 0V15", LINE25)
                  + rect(2.5, 13.25, 5.25, 8, 1.75) + rect(16.25, 13.25, 5.25, 8, 1.75),
    # Window and view.
    "corners_out": p("M3 3h7.5L3 10.5z M21 3v7.5L13.5 3z M21 21h-7.5l7.5-7.5z M3 21v-7.5l7.5 7.5z",
                     SOFT1),
    "corners_in": p("M9 3.5V9H3.5 M15 3.5V9h5.5 M15 20.5V15h5.5 M9 20.5V15H3.5", LINE3),
    "x": p("M6 6l12 12 M18 6L6 18", LINE3),
    "plus": p("M12 5v14 M5 12h14", LINE3),
    "minus": p("M5 12h14", LINE3),
    "check": p("M4.5 12.5l5 5L19.5 6.5", LINE3),
    "dots_three": disc(4.75, 12, 2.25) + disc(12, 12, 2.25) + disc(19.25, 12, 2.25),
    # The clip's moments as a list: two marks (the filmstrip's diamond) beside their lines.
    "moments": p("M5 3.5l3.25 3.25L5 10 1.75 6.75z M5 14l3.25 3.25L5 20.5l-3.25-3.25z", SOFT1)
               + p("M12 6.75h9 M12 17.25h9 M12 12h6.5", LINE3),
    # How fast the clip plays: a dial's arc and its needle.
    "gauge": p("M3.75 17.5a8.25 8.25 0 1 1 16.5 0", LINE3) + p("M12 17.5l4.25-5.75", LINE3)
             + disc(12, 17.5, 2.25),
    "dots_three_vertical": disc(12, 4.75, 2.25) + disc(12, 12, 2.25) + disc(12, 19.25, 2.25),
    "circle": disc(12, 12, 8.5, ' fill="none" stroke="#fff" stroke-width="2.5"'),
    "square": rect(4, 4, 16, 16, 3, ' fill="none" stroke="#fff" stroke-width="2.5"'),
    "circle_notch": p("M12 4A8 8 0 1 1 4 12", LINE3),
    "eye": masked(eye(), disc(12, 12, 4.6, BLACK), disc(12, 12, 2.85)),
    "eye_slash": slashed(masked(eye(), disc(12, 12, 4.6, BLACK), disc(12, 12, 2.85))),
    "magnifying_glass": disc(10.25, 10.25, 6, ' fill="none" stroke="#fff" stroke-width="3"')
                        + p("M15 15l5.25 5.25", line(3.5)),
    "funnel_simple": p("M3 5a1.5 1.5 0 0 1 1.5-1.5h15A1.5 1.5 0 0 1 21 5v.6a1.5 1.5 0 0 1-.4 1L14.5 13"
                       "v6.25a1 1 0 0 1-.55.9l-3 1.5a1 1 0 0 1-1.45-.9V13L3.4 6.6a1.5 1.5 0 0 1-.4-1z"),
    "sliders_horizontal": masked(p("M3 7h18 M3 17h18", LINE25),
                                 disc(15, 7, 4.5, BLACK) + disc(9, 17, 4.5, BLACK),
                                 disc(15, 7, 3) + disc(9, 17, 3)),
    "gear": p(gear(12, 12, 8, 10.5, 8, 10, 15, 22.5) + " " + circle_path(12, 12, 3.25),
              EVENODD + ' stroke="#fff" stroke-width="0.75" stroke-linejoin="round"'),
    # Clip actions.
    "star": p(STAR, ' fill="none" stroke="#fff" stroke-width="2.5" stroke-linejoin="round"'),
    "star_fill": p(STAR, SOFT),
    "scissors": masked(p(circle_path(6.75, 17.5, 3.6) + circle_path(6.75, 17.5, 1.6)
                         + circle_path(17.25, 17.5, 3.6) + circle_path(17.25, 17.5, 1.6), EVENODD)
                       + p("M9.2 14.8L17 4.25 M14.8 14.8L7 4.25", line(2.75))
                       + disc(12, 11, 2.75),
                       disc(12, 11, 1.3, BLACK)),
    "copy": masked(rect(3, 3, 12, 12, 2), rect(7.5, 7.5, 15, 15, 3.5, BLACK), rect(9, 9, 12, 12, 2)),
    "folder_simple": masked(p("M2.5 6.5a2 2 0 0 1 2-2h5l2.25 2.5h7.75a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2h-15"
                              "a2 2 0 0 1-2-2z"),
                            p("M1 10.25h22", cut(1.5, "butt"))),
    "folder_open": p("M2.5 6.5a2 2 0 0 1 2-2h5l2.25 2.5h6.75a2 2 0 0 1 2 2v.25H6.9a2.5 2.5 0 0 0-2.35 1.65"
                     "L2.5 14.6z")
                   + p("M6.3 12.2a1.5 1.5 0 0 1 1.4-1h14a1 1 0 0 1 .94 1.33l-2.35 6.6a2 2 0 0 1-1.9 1.37"
                       "H3.6a1 1 0 0 1-.94-1.33z"),
    "trash": masked(rect(3.5, 5, 17, 3, 1) + rect(9, 2.5, 6, 4, 1)
                    + p("M5.5 9.5h13l-1.1 10.6a1 1 0 0 1-1 .9H7.6a1 1 0 0 1-1-.9z"),
                    p("M10 12v6 M14 12v6", cut(1.5))),
    "pencil_simple": turn(-45, masked(rect(6.5, 9, 14.5, 6, 1.25) + p("M6.5 9L1.75 12l4.75 3z", SOFT),
                                      p("M8.25 8v8 M17.25 8v8", cut(1.5, "butt")))),
    "export": p("M8.25 9.5H6.5a2 2 0 0 0-2 2V19a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-7.5a2 2 0 0 0-2-2h-1.75",
                LINE275)
              + p("M12 15V7", LINE3) + p("M12 1.75L17 7.5H7z", SOFT),
    "bookmark_simple": p("M6 4.5A1.5 1.5 0 0 1 7.5 3h9A1.5 1.5 0 0 1 18 4.5V21l-6-4.25L6 21z", SOFT),
    "floppy_disk": masked(p("M3 5a2 2 0 0 1 2-2h11.5L21 7.5V19a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"),
                          rect(7.25, 5, 7.5, 3.5, 0.75, BLACK) + rect(6.5, 12.5, 11, 6, 1.25, BLACK)),
    "link_simple": turn(-45, p("M10 8.5H7a3.5 3.5 0 0 0 0 7h3 M14 8.5h3a3.5 3.5 0 0 1 0 7h-3 M8.5 12h7",
                               LINE3)),
    "tag": p("M2.75 4.5a1.75 1.75 0 0 1 1.75-1.75h6.8a1.75 1.75 0 0 1 1.24.51l8.2 8.2a1.75 1.75 0 0 1 0 2.48"
             "l-6.56 6.56a1.75 1.75 0 0 1-2.48 0l-8.2-8.2a1.75 1.75 0 0 1-.51-1.24z"
             + circle_path(7.75, 7.75, 1.75), EVENODD),
    "file_video": masked(p("M5 3.5A1.5 1.5 0 0 1 6.5 2H14l5 5v13.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1"
                           " 5 20.5z"),
                         p("M13.5 1V7.5h6.5", cut(1.5, "butt")) + p("M9.75 11v7l5.75-3.5z", BLACK)),
    "film_strip": masked(rect(2, 4.5, 20, 15, 2),
                         "".join(rect(x, y, 2.25, 2, 0.5, BLACK)
                                 for x in (4.25, 8.5, 12.75, 17) for y in (6.25, 15.75))
                         + rect(4.25, 9.75, 6.75, 4.5, 0.75, BLACK) + rect(13, 9.75, 6.75, 4.5, 0.75, BLACK)),
    # States.
    "check_circle": masked(disc(12, 12, 10), check_cut()),
    "check_square": masked(rect(3, 3, 18, 18, 3.5), check_cut()),
    "x_circle": masked(disc(12, 12, 10), p("M8.75 8.75l6.5 6.5 M15.25 8.75l-6.5 6.5", cut(2.5))),
    "minus_square": masked(rect(3, 3, 18, 18, 3.5), p("M7.5 12h9", cut(2.75))),
    "info": masked(disc(12, 12, 10), p("M12 11v6", cut(2.75)) + disc(12, 7.5, 1.6, BLACK)),
    "warning": masked(p("M10.27 3.5a2 2 0 0 1 3.46 0l8.4 14.6a2 2 0 0 1-1.73 3H3.6a2 2 0 0 1-1.73-3z"),
                      exclamation_cut(9.25, 13.75, 17.25)),
    "warning_circle": masked(disc(12, 12, 10), exclamation_cut(7, 12.5, 16.5)),
    "prohibit": disc(12, 12, 8.5, ' fill="none" stroke="#fff" stroke-width="3"')
                + p("M6 6l12 12", line(3, "butt")),
    "clock": masked(disc(12, 12, 10), p("M12 6.75v5.5l3.5 2.25", cut(2.25))),
    "clock_counter_clockwise": mirror(clockwise_arrow() + p("M12 9.25v4l2.75 2", LINE275)),
    # Library, recording and settings.
    "broadcast": disc(12, 12, 2.5)
                 + p("M15.9 8.1a5.5 5.5 0 0 1 0 7.8 M8.1 8.1a5.5 5.5 0 0 0 0 7.8"
                     " M18.4 5.6a9 9 0 0 1 0 12.8 M5.6 5.6a9 9 0 0 0 0 12.8", LINE25),
    "crosshair": disc(12, 12, 7, ' fill="none" stroke="#fff" stroke-width="2.5"')
                 + p("M12 2.5v5 M12 16.5v5 M2.5 12h5 M16.5 12h5", LINE3) + disc(12, 12, 1.75),
    "target": disc(12, 12, 9, ' fill="none" stroke="#fff" stroke-width="2.5"')
              + disc(12, 12, 5, ' fill="none" stroke="#fff" stroke-width="2.5"') + disc(12, 12, 1.75),
    "cpu": masked(rect(6, 6, 12, 12, 2)
                  + p("M9.5 2.75V6 M14.5 2.75V6 M9.5 18v3.25 M14.5 18v3.25 M2.75 9.5H6 M2.75 14.5H6"
                      " M18 9.5h3.25 M18 14.5h3.25", line(2)),
                  rect(9, 9, 6, 6, 1, ' fill="none" stroke="#000" stroke-width="1.5"')),
    "graphics_card": masked(rect(5, 5.5, 17, 12, 1.75) + rect(8, 17, 9, 2.75, 0.5)
                            + p("M2.75 4v16.5", line(2.5)),
                            disc(13.5, 11.5, 3.75, BLACK),
                            disc(13.5, 11.5, 1.75)),
    "hard_drives": masked(rect(3, 3, 18, 8, 2) + rect(3, 13, 18, 8, 2),
                          p("M6.75 7h5 M6.75 17h5", cut(1.5)) + disc(16.75, 7, 1.3, BLACK)
                          + disc(16.75, 17, 1.3, BLACK)),
    "monitor": rect(2, 3.5, 20, 13, 2) + p("M12 17v3.5 M7.5 20.75h9", LINE3),
    "keyboard": masked(rect(1.75, 5, 20.5, 14, 2.5),
                       "".join(rect(x, 7.75, 2, 2, 0.4, BLACK) for x in (4.25, 7.75, 11, 14.25, 17.75))
                       + "".join(rect(x, 11, 2, 2, 0.4, BLACK) for x in (6, 9.5, 12.75, 16))
                       + rect(7, 14.5, 10, 2, 0.6, BLACK)),
    "mouse": masked(rect(5.5, 2, 13, 20, 6.5), p("M12 5.75v4", cut(2.25))),
    "game_controller": masked(p("M7 6h10a5 5 0 0 1 4.9 4l.9 5.75a3 3 0 0 1-5.3 2.4L15.6 16H8.4l-1.9 2.15"
                                "a3 3 0 0 1-5.3-2.4L2.1 10A5 5 0 0 1 7 6z"),
                              p("M7.5 9v4.5 M5.25 11.25h4.5", cut(1.75, "butt"))
                              + disc(16, 10, 1.3, BLACK) + disc(18.25, 12.75, 1.3, BLACK)),
    "lightning": p("M13.5 1.75L4.5 13.5h6.25L9.5 22.25l10-12.25h-6.5z", SOFT),
    "fire": masked(p("M12 2c.5 3.5 2.25 5 4 7 1.5 1.75 3 3.75 3 6.5 0 3.9-3.1 6.5-7 6.5s-7-2.6-7-6.5"
                     "c0-2.6 1.25-4.5 2.75-6 .25 1.75 1 3 2.25 3.75C9.5 9.5 10 5.25 12 2z"),
                   p("M12 13.25c1.25 1.4 2.5 2.5 2.5 4.25a2.5 2.5 0 0 1-5 0c0-1.75 1.25-2.85 2.5-4.25z",
                     BLACK)),
    "first_aid": masked(rect(3, 3, 18, 18, 4), p("M12 7.5v9 M7.5 12h9", cut(2.75))),
    "skull": masked(p("M12 2.5c5 0 8.5 3.5 8.5 8 0 2.6-1.2 4.4-3 5.5V19a1.5 1.5 0 0 1-1.5 1.5h-8"
                      "A1.5 1.5 0 0 1 6.5 19v-3C4.7 14.9 3.5 13.1 3.5 10.5c0-4.5 3.5-8 8.5-8z"),
                    disc(8.5, 10.5, 2.25, BLACK) + disc(15.5, 10.5, 2.25, BLACK)
                    + p("M12 13.5l-1.4 2.25h2.8z", BLACK) + p("M10 17.25v3.5 M14 17.25v3.5", cut(1.5, "butt"))),
    "trophy": rect(6.5, 2.5, 11, 1.5, 0.5)
              + p("M6.5 3h11v6.5a5.5 5.5 0 0 1-11 0z")
              + p("M6.5 5.5H4v1.25a3.75 3.75 0 0 0 3.75 3.75 M17.5 5.5H20v1.25a3.75 3.75 0 0 1-3.75 3.75",
                  line(2.25))
              + rect(10.75, 14, 2.5, 4.5) + rect(7, 18.25, 10, 3, 1),
    "users": masked(disc(16.5, 7, 3) + p("M13 13.6a6.5 6.5 0 0 1 9.5 5.9V20a1 1 0 0 1-1 1h-5z"),
                    disc(9.5, 8, 3.5, ' fill="#000" stroke="#000" stroke-width="3"')
                    + p("M2.5 20a7 7 0 0 1 14 0v.25a1 1 0 0 1-1 1h-12a1 1 0 0 1-1-1z",
                        ' fill="#000" stroke="#000" stroke-width="3"'),
                    disc(9.5, 8, 3.5) + p("M2.5 20a7 7 0 0 1 14 0v.25a1 1 0 0 1-1 1h-12a1 1 0 0 1-1-1z")),
    "handshake": masked(p("M3.25 17.5L12.5 10", line(6.5)), p("M20.75 17.5L11.5 10", cut(9.5)))
                 + masked(p("M20.75 17.5L11.5 10", line(6.5)),
                          p("M12.25 6.75l-2.5 3 M15 8.75l-2.5 3 M17.75 10.75l-2.5 3", cut(1.5, "butt"))),
    # Add-ons: cloud storage, a place the clips go to (the manifest's icon "cloud").
    "cloud": rect(2.25, 13.5, 18.5, 6, 3) + disc(6.5, 14, 4.25) + disc(12.5, 10.25, 5.75)
             + disc(17, 15, 4.5),
    # Collections: a collection is a stack of clips, the front one whole; the rail that
    # holds them is a window with its left pane filled.
    "stack": rect(3, 9.5, 18, 11.5, 2.5) + p("M5.5 6h13 M8 2.75h8", LINE25),
    "sidebar_simple": rect(2.75, 4.25, 18.5, 15.5, 2.5, ' fill="none" stroke="#fff" stroke-width="2.5"')
                      + rect(4, 5.5, 6, 13, 1),
    # A game's own picture: a frame with a sun and two hills cut out of it.
    "image": masked(rect(2, 3.5, 20, 17, 2.5),
                    disc(8, 9, 2.25, BLACK)
                    + p("M4.5 18l5.5-6.25 3.5 3.75 2.25-2.25 3.75 4.75z", BLACK + ' stroke="#000"'
                        ' stroke-width="0.5" stroke-linejoin="round"')),
    # A game's page, its badges under the banner: the game languages its auto clips read (a globe,
    # its meridians and parallels cut out) and the colours they need (a palette, its paints cut
    # out).
    "globe": masked(disc(12, 12, 10),
                    p("M12 2.25c-2.9 2.75-4.25 6-4.25 9.75s1.35 7 4.25 9.75"
                      " M12 2.25c2.9 2.75 4.25 6 4.25 9.75s-1.35 7-4.25 9.75"
                      " M2.5 12h19 M4 7.25h16 M4 16.75h16", cut(1.5, "butt"))),
    "palette": masked(p("M12 2a10 10 0 0 0 0 20c1.4 0 2.25-.9 2.25-2 0-.55-.2-1-.55-1.4"
                        "-.35-.4-.55-.85-.55-1.35 0-1.1.9-2 2-2h2.35A4.5 4.5 0 0 0 22 10.75"
                        "C22 5.9 17.5 2 12 2z"),
                      disc(6.75, 11.5, 1.75, BLACK) + disc(9.25, 6.75, 1.75, BLACK)
                      + disc(14.75, 6.75, 1.75, BLACK) + disc(17.5, 11, 1.75, BLACK)),
    # The Settings sidebar's support link: a cup on its saucer, its handle a ring, two curls of
    # steam above it.
    "coffee": p("M3.75 8.5h12.5V13a5.25 5.25 0 0 1-5.25 5.25H9A5.25 5.25 0 0 1 3.75 13z", SOFT1)
              + p("M16.5 10.25h1.25a2.5 2.5 0 0 1 0 5H16", line(2.25))
              + rect(2.5, 19.75, 16, 2, 1)
              + p("M7.75 2c-1.1 1.1 1.1 2.4 0 3.75 M12.25 2c-1.1 1.1 1.1 2.4 0 3.75", line(2)),
}


def svg(name):
    return ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" '
            f'fill="#fff">{ICONS[name]}</svg>\n')


def review(path):
    names = sorted(ICONS)
    rows = []
    for ground in ("dark", "light"):
        for size in (16, 20, 24):
            cells = "".join(f'<div class="t"><img src="{(HERE / (n + ".svg")).as_uri()}" '
                            f'width="{size}" height="{size}"><span>{n}</span></div>' for n in names)
            rows.append(f'<section class="{ground}"><h2>{ground}, {size} px</h2>'
                        f'<div class="g">{cells}</div></section>')
    css = ("body{margin:0;font:11px Segoe UI,sans-serif;background:#0b0b0d;color:#a1a1aa;padding:12px}"
           "section{padding:10px;margin-bottom:10px;border-radius:8px}"
           ".dark{background:#121214}.light{background:#f6f6f7;color:#555}"
           ".light img{filter:invert(1)}h2{font-size:12px;margin:0 0 6px}"
           ".g{display:grid;grid-template-columns:repeat(auto-fill,minmax(92px,1fr));gap:2px}"
           ".t{display:flex;flex-direction:column;align-items:center;gap:4px;padding:6px 2px}"
           ".t span{font-size:9px}")
    Path(path).write_text(f"<!doctype html><html><head><meta charset='utf-8'><title>Icons</title>"
                          f"<style>{css}</style></head><body>{''.join(rows)}</body></html>",
                          encoding="utf-8")


if __name__ == "__main__":
    for icon in ICONS:
        (HERE / f"{icon}.svg").write_text(svg(icon), encoding="utf-8", newline="\n")
    if len(sys.argv) > 1:
        review(sys.argv[1])
    print(len(ICONS), "icons")
