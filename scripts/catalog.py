"""The catalogue of the SDK for its documentation: a picture of every building block together with
the code that makes it, and a map of the app's own areas.

    python scripts/catalog.py <folder> [--released <rev>] [--sheet <folder>] [--tool <program>]
                              [--taken] [--check]

The specimens are functions of the example add-on `addons/examples/gallery`. Its tests hand each of
them over, `backspin shot` draws them, and this cuts them out, puts the code beside them and writes
`catalog.json` last. It can be run again after every change of the SDK; a picture that is gone goes.

- `--released` is what users have (a tag): what its reference does not name is `next`.
- `--sheet` also writes sheets with all pictures side by side, for somebody to look over.
- `--taken` draws nothing anew, `--check` only says what the SDK has and no specimen shows.

It needs Pillow, and starts cargo, so run it under whatever guards builds on the PC.
"""

import argparse
import json
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFont, ImageSequence

ROOT = Path(__file__).resolve().parent.parent
ADDONS = ROOT / "addons"
GALLERY = ADDONS / "examples" / "gallery"
SHOTS = ADDONS / "target" / "shots" / "gallery"
REFERENCE = "docs/addons/reference.md"
SCALE = 2
# Around a block, in points: enough for the shadow of what floats.
ROOM = 16
# The chapters in which a specimen is one thing, so a state on all of it is a state of it.
ALONE = {"widget", "kit", "hand"}
# A state's name in the file of a picture, and in the catalogue where that says it better.
STATES = {"checked": "picked", "selected": "picked"}
# Of these a picture says nothing that another one does not. Nothing an add-on makes is `mixed`,
# and what is busy looks different by itself in a button alone.
SAME = {"focus-by-pointer", "focus-within", "mixed", "busy", "less-motion", "light", "dark"}
# What a hand does with one of several things: a test then has it on one of them, as
# `kit-tiles--hover`, and a picture of all of them under a hand at once says nothing.
OF_ONE = {"hover", "pressed", "focus", "dragged", "can-drop", "drop-over", "drop-refused", "checked",
          "selected"}
# These show more than the block at rest: its other pictures need no room for that.
LARGER = {"open", "dragged"}


def main():
    args = read_arguments()
    chapters = [read_chapter(own) for own in chapter_names()]
    specimens = [own for chapter in chapters for own in chapter]
    reference = Reference((ROOT / REFERENCE).read_text(encoding="utf-8"))
    missing = coverage(specimens, reference)
    if args.check:
        sys.exit(1 if missing else 0)
    if not args.taken:
        draw(args.tool)
    released = Reference(git("show", f"{args.released}:{REFERENCE}"))
    out = Path(args.folder)
    out.mkdir(parents=True, exist_ok=True)
    before = named_in(out / "catalog.json")
    # Pillow lets go of the interpreter while it packs a picture.
    with ThreadPoolExecutor(6) as many:
        entries = list(many.map(lambda own: entry(own, reference, released, out), specimens))
    if wrong := [own for own in entries if isinstance(own, str)]:
        raise SystemExit("\n".join(wrong))
    screens = [read_screen(own, out) for own in sorted((ROOT / "target/screens").glob("*.json"))]
    catalog = {"commit": git("rev-parse", "HEAD").strip(), "specimens": entries, "screens": screens}
    write_whole(out / "catalog.json", json.dumps(catalog, ensure_ascii=False, indent=2) + "\n")
    now = named_in(out / "catalog.json")
    for gone in before - now:
        (out / gone).unlink(missing_ok=True)
    if args.sheet:
        sheets(entries, out, Path(args.sheet))
    pictures = sum(len(own["pictures"]) for own in entries)
    print(f"{len(entries)} specimens, {pictures} pictures, {len(screens)} screens: {out}")


def read_arguments():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("folder", nargs="?", default=str(ROOT / "target" / "catalog"))
    parser.add_argument("--released", default="HEAD")
    parser.add_argument("--sheet")
    parser.add_argument("--tool")
    parser.add_argument("--taken", action="store_true")
    parser.add_argument("--check", action="store_true")
    return parser.parse_args()


def git(*args):
    done = subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, check=True)
    return done.stdout.decode("utf-8")


def draw(tool):
    """Has the gallery's tests hand their views over and draws them, dark and light."""
    manifest = ["--manifest-path", str(ROOT / "Cargo.toml")]
    start = [tool] if tool else ["cargo", "run", "--quiet", "--locked", *manifest, "-p", "backspin-tool", "--"]
    for light in ([], ["--light"]):
        subprocess.run([*start, "shot", "gallery", "--states", "all", *light], cwd=ADDONS, check=True,
                       stdout=subprocess.DEVNULL)


# The specimens and their code


def chapter_names():
    """The chapters in their order, as `CHAPTERS` has them."""
    return re.findall(r'Chapter \{ id: "(\w+)"', (GALLERY / "src/lib.rs").read_text(encoding="utf-8"))


def functions(lines):
    """Every function of a file by its name: its lines, first and last, counted from 0."""
    all = {}
    for at, line in enumerate(lines):
        begins = re.match(r"( *)(?:pub(?:\(crate\))? )?(?:const |async )*fn (\w+)", line)
        if not begins:
            continue
        last = at
        if not line.rstrip().endswith("}"):
            last = next(to for to in range(at + 1, len(lines)) if lines[to] == begins[1] + "}")
        all[begins[2]] = (at, last)
    return all


def types(lines):
    """Every struct of a file by its name, with the `impl`s of it: their lines, first and last. The
    functions in them belong to it and not to the chapter."""
    all, at = {}, 0
    while at < len(lines):
        begins = re.match(r"(?:pub(?:\(crate\))? )?(?:struct|impl(?: \w+ for)?) (\w+)", lines[at])
        if begins and begins[1] != "Gallery":
            last = at if lines[at].endswith(("}", ";")) else lines.index("}", at)
            first = at
            while re.match(r"///|#\[", lines[first - 1]):
                first -= 1
            all.setdefault(begins[1], []).append((first, last))
            at = last
        at += 1
    return all


def fields():
    """What the gallery holds, by its name: the line that declares it."""
    source = (GALLERY / "src/lib.rs").read_text(encoding="utf-8")
    body = re.search(r"pub struct Gallery \{\n(.*?)\n\}", source, re.S)[1]
    return {line.split(":")[0].strip(): line.strip().rstrip(",") for line in body.splitlines()}


def read_chapter(name):
    path = GALLERY / "src" / f"{name}.rs"
    source = path.read_text(encoding="utf-8")
    lines = source.splitlines()
    here, structs = functions(lines), types(lines)
    of_structs = {line for blocks in structs.values() for first, last in blocks for line in range(first, last)}
    here = {name: lasts for name, lasts in here.items() if lasts[0] not in of_structs}
    held = fields()
    table = source[source.index("ALL:"):source.index("];")]
    all = []
    for own in re.finditer(r'specimen!\(\s*(\w+),\s*"([^"]+)"\s*\)((?:\s*\.\w+\([^)]*\))*)', table):
        make, title, more = own.groups()
        shows = re.search(r'\.of\("([^"]+)"\)', more)
        first, last = here[make]
        above = first
        while lines[above - 1].strip().startswith("///"):
            above -= 1
        says = " ".join(line.strip()[3:].strip() for line in lines[above:first])
        code = body_of(lines, first, last)
        parts, seen = [], {make}
        # What the picture is made of besides, by its name: a look, a part of the view, a handler
        # with something in it.
        waiting = [code]
        while waiting:
            text = waiting.pop()
            for called in re.findall(r"(?:Self::|self\.)?\b(\w+)\b", text):
                if called in here and called not in seen and is_called(called, text):
                    seen.add(called)
                    part = dedent(lines[here[called][0]:here[called][1] + 1])
                    parts.append(part)
                    waiting.append(part)
            for struct, blocks in structs.items():
                if struct not in seen and re.search(rf"\b{struct}\b", text):
                    seen.add(struct)
                    part = "\n\n".join("\n".join(lines[begins:ends + 1]) for begins, ends in blocks)
                    parts.append(part)
                    waiting.append(part)
        constants = [line for line in lines if (word := re.match(r"const (\w+)", line)) and
                     re.search(rf"\b{word[1]}\b", code)]
        used = sorted(set(re.findall(r"self\.(\w+)", "\n".join([code, *parts]))) & held.keys())
        all.append({
            "id": f"{name}-{make.replace('_', '-')}",
            "group": name,
            "name": shows[1] if shows else make,
            "title": title,
            "shown_state": state_word(shows[1] if shows else make),
            "says": says,
            "code": "\n\n".join(["\n".join([*constants, "", code]).strip("\n") if constants else code, *parts]),
            "fields": [held[own] for own in used],
            "source": f"{path.relative_to(ROOT).as_posix()}:{first + 1}-{last + 1}",
        })
    return all


def state_word(name):
    """`FocusSeen` as it stands in the name of a picture."""
    words = {"FocusSeen": "focus", "FocusWithin": "focus"}
    return words.get(name) or re.sub(r"(?<!^)([A-Z])", r"-\1", name).lower()


def is_called(name, text):
    """Whether a function of the chapter is meant, and not one of the SDK that is called alike."""
    return re.search(rf"(Self::|self\.){name}\b", text) or (
        re.search(rf"[(,] ?{name}\)", text) and not re.search(rf"\b(let|\|).*\b{name}\b", text))


def body_of(lines, first, last):
    if first == last:
        return re.search(r"\{ ?(.*?) ?\}$", lines[first])[1]
    start = next(at for at in range(first, last) if lines[at].rstrip().endswith("{")) + 1
    return dedent(lines[start:last])


def dedent(lines):
    least = min(len(line) - len(line.lstrip()) for line in lines if line.strip())
    return "\n".join(line[least:].rstrip() for line in lines)


# What the SDK has


class Reference:
    """The generated reference: every public word with its line and what it is for."""

    def __init__(self, text):
        self.rows = {}
        self.sections = {}
        section = ""
        for line in text.splitlines():
            if line.startswith("## "):
                section = line[3:]
            if about := re.match(r"`(\w+)`: (.+)", line):
                self.rows.setdefault(about[1], (about[1], about[2]))
            row = re.match(r"\| `(.+?)` \| (.*) \|$", line)
            if not row:
                continue
            signature, says = row[1].replace("\\|", "|"), row[2].replace("\\|", "|")
            name = re.match(r"\.?([\w:]+)", signature)
            if name:
                self.rows.setdefault(name[1], (signature, says))
                self.sections.setdefault(section, []).append(name[1])

    def find(self, name):
        last = name.split("::")[-1]
        return self.rows.get(name) or self.rows.get(last)


class Wrong(Exception):
    """What keeps a specimen out of the catalogue."""


def entry(own, reference, released, out):
    """What the catalogue has of a specimen, or what is wrong with it."""
    known = reference.find(own["name"])
    signature, says = known or (own["name"], "")
    is_out = released.find(own["name"]) is not None or not known
    try:
        pictures, film = cut(own, out)
    except Wrong as wrong:
        return f"{own['id']}: {wrong}"
    return {
        "id": own["id"],
        "group": own["group"],
        "name": own["name"],
        "title": own["title"],
        "says": own["says"] or says or own["title"],
        "signature": signature,
        "code": own["code"],
        "fields": own["fields"],
        "source": own["source"],
        "since": "0.8" if is_out else "next",
        "pictures": pictures,
        "frames": film,
    }


# The pictures


def taken(id):
    """The pictures of a specimen: its themes and states. `kit-ring-hover-light.png` is one that
    was forced, `kit-ring--open.png` one its test posed."""
    forced, posed = {}, {}
    for path in SHOTS.glob(f"{id}*.png"):
        rest = path.stem[len(id):]
        theme = "light" if rest.endswith("-light") else "dark"
        rest = rest.removesuffix("-light")
        if rest.startswith("--"):
            # What was posed can be in a state too; a picture of the pose is enough.
            if rest[2:] in POSES:
                posed[(rest[2:], theme)] = path
        elif not rest or rest[1:] in WORDS:
            forced[(rest[1:] or "rest", theme)] = path
    return forced | posed


POSES = {"film", "hover", "open", "turned", "dragged", "refused", "renaming"}


WORDS = {
    "hover", "pressed", "focus", "focus-by-pointer", "focus-within", "dragged", "can-drop",
    "drop-over", "drop-refused", "selected", "checked", "mixed", "open", "renaming", "empty",
    "unsent", "invalid", "read-only", "disabled", "busy", "light", "dark", "less-motion",
    "window-behind", "game-runs", "host-gone",
}


def cut(own, out):
    paths = taken(own["id"])
    if ("rest", "dark") not in paths or ("rest", "light") not in paths:
        raise Wrong("`backspin shot` made no picture of it")
    film = paths.pop(("film", "dark"), None)
    film_light = paths.pop(("film", "light"), None)
    images = {}
    for key, path in paths.items():
        if key[0] == "rest" or is_posed(path, own["id"]) or is_forced_well(own, key[0], paths):
            images[key] = page(Image.open(path))
    images = {key: image for key, image in images.items()
              if key[0] == "rest" or differs(image, images[("rest", key[1])])}
    size = images[("rest", "dark")].size
    box = around([seen(image) for (state, _), image in images.items() if state not in LARGER], size)
    boxes = {state: larger(state, images) for state, _ in images if state in LARGER}
    order = sorted(images, key=lambda key: (key[0] != "rest", key[0], key[1]))
    pictures = []
    for state, theme in order:
        called = STATES.get(state, state)
        name = f"{own['id']}-{'' if state == 'rest' else called + '-'}{theme}.webp"
        room = boxes.get(state, box)
        save(images[(state, theme)].crop(room), out / name)
        pictures.append(described(name, theme, called, room))
    return pictures, moving(own["id"], [("dark", film), ("light", film_light)], out)


def larger(state, images):
    """The box of a picture that shows more than the block at rest. What opens over all of the app stands
    alone there, on a ground of its own; anything else is seen with the block."""
    shown = {theme: image for (other, theme), image in images.items() if other == state}
    theme, image = next(iter(shown.items()))
    is_over_all = corner(image) != corner(images[("rest", theme)])
    beside = [] if is_over_all else [images[("rest", theme)] for theme in shown]
    return around([seen(own) for own in [*shown.values(), *beside]], image.size)


def is_forced_well(own, state, paths):
    """Whether a picture in which all of the specimen is in this state says something about it."""
    if own["group"] == "state":
        # One of these shows one state.
        return state == own["shown_state"]
    if own["id"].startswith("widget-button") and state == "busy":
        return True
    if own["group"] not in ALONE or state in SAME:
        return False
    is_of_several = any(is_posed(path, own["id"]) for (posed, _), path in paths.items() if posed == "hover")
    return not (is_of_several and state in OF_ONE)


def is_posed(path, id):
    return path.stem[len(id):].startswith("--")


def described(name, theme, state, box):
    left, top, right, foot = box
    size = {"width": (right - left) // SCALE, "height": (foot - top) // SCALE, "scale": SCALE}
    return {"file": name, "theme": theme, "state": state, **size}


def page(image):
    """Without what the tool leaves free around the page."""
    edge = 8 * SCALE
    return image.crop((edge, edge, image.width - edge, image.height - edge)).convert("RGB")


def corner(image):
    return image.getpixel((image.width - 1, image.height - 1))


def ground(image):
    return Image.new("RGB", image.size, corner(image))


def seen(image):
    """Where something is drawn that is not the page under it."""
    changed = ImageChops.difference(image, ground(image)).convert("L").point(lambda own: 255 * (own > 2))
    return changed.getbbox()


def differs(one, other):
    changed = ImageChops.difference(one, other).convert("L").point(lambda own: 255 * (own > 1))
    return changed.getbbox() is not None


def around(boxes, size):
    boxes = [own for own in boxes if own]
    if not boxes:
        raise Wrong("nothing is seen in its picture")
    room = ROOM * SCALE
    left, top = (min(own[at] for own in boxes) - room for at in (0, 1))
    right, foot = (max(own[at] for own in boxes) + room for at in (2, 3))
    # Whole points, so a picture is as sharp as it was drawn.
    left, top = (max(0, own) // SCALE * SCALE for own in (left, top))
    right, foot = (-(-min(own, most) // SCALE) * SCALE for own, most in zip((right, foot), size))
    return left, top, right, foot


def save(image, path):
    """Without a loss where that is small, as it is for all but photos."""
    image.save(path, "WEBP", lossless=True, quality=60, method=4)
    if path.stat().st_size > 90_000:
        image.save(path, "WEBP", quality=88, method=4)


def moving(id, films, out):
    all = []
    for theme, path in films:
        if path is None:
            continue
        film = Image.open(path)
        frames = [page(own.convert("RGBA")) for own in ImageSequence.Iterator(film)]
        box = around([seen(own) for own in frames], frames[0].size)
        name = f"{id}-moves-{theme}.webp"
        frames = [own.crop(box) for own in frames]
        frames[0].save(out / name, "WEBP", save_all=True, append_images=frames[1:], duration=40,
                       loop=0, quality=85, method=4)
        shape = described(name, theme, "moves", box)
        all.append({"file": name, "theme": theme, "ms": 40 * len(frames),
                    **{key: shape[key] for key in ("width", "height", "scale")}})
    return all or None


def read_screen(path, out):
    raise SystemExit(f"{path}: no screens yet")


def write_whole(path, text):
    aside = path.with_suffix(".tmp")
    aside.write_text(text, encoding="utf-8", newline="\n")
    os.replace(aside, path)


def named_in(path):
    """Every picture a catalogue names."""
    if not path.is_file():
        return set()
    return set(re.findall(r'"file": "([^"]+)"', path.read_text(encoding="utf-8")))


# What nothing shows

# The sections of the reference whose words are seen in a window, by how they begin.
SEEN = ("Widgets", "What follows a widget", "How a view, an area", "The room of a view", "States, motion",
        "Words with a look", "What stands between", "How round", "A ground that is", "How words are set",
        "The letters themselves", "Which way a `scroll`", "A drawing", "A colour in it", "A shape in it",
        "A part of a drawing", "A line or an outline", "A number the user turns", "How the pointer turns",
        "A place the user moves", "On or off, in the app", "A number in the app", "Two numbers in the app",
        "Time that runs", "The pointer over a group", "What each of them")
# What of them needs no specimen, by the reason.
UNSEEN = {
    "it answers the user, and nothing of it is seen":
        "on_arrive on_return on_leave on_double_click on_remove on_change on_set on_end takes_moved_clips",
    "it says what a hand or a key may do, and the picture is the same":
        "drags_with takes_beside overlapping picks_one keeps by_itself found_within told_at_the_end "
        "snapping following markable cursor comes_into_view focused shortcut listed_as create_hint signs "
        "suggests stops picks",
    "it is seen in a place of the window or a region alone":
        "keyed_list shows showing when_empty alone about titled arrange",
    "it takes something away that another specimen has":
        "no_fill flat closed off",
    "it is a bound, seen where it is reached":
        "at_most at_least below between max_height min_height room_for shown_count",
    "it is a word beside one that is shown, or the value behind it":
        "split_down in_one_line draws lay start each_part struck slanted in_minutes Corners::Tile "
        "Scrolls::down Pads::each Pads::top Pads::left Pads::right Fill::Along Fill::Around "
        "Fill::Follows Fill::Turning Fill::Picture Color::Of Color::SCRIM Shape::Line Shape::Part "
        "Fill::Color Turn::Across Turn::Around Turn::Cells Turn::Drag",
    "this version draws nothing for it":
        "Shape::Blur",
}


def coverage(specimens, reference):
    """Names every word of the SDK that is seen in a window and in no specimen, and has no reason."""
    code = "\n".join(own["code"] for own in specimens)
    shown = {own["name"] for own in specimens}
    excused = {name for names in UNSEEN.values() for name in names.split()}
    missing, unneeded, count = [], set(excused), 0
    for section, names in reference.sections.items():
        if not section.startswith(SEEN):
            continue
        # The fields of a type are what its methods fill.
        for name in dict.fromkeys(own for own in names if not own.endswith(":")):
            count += 1
            is_shown = name in shown or re.search(rf"\b{re.escape(name)}\b", code)
            if not is_shown:
                unneeded.discard(name)
                if name not in excused:
                    missing.append(name)
    print(f"{count} words are seen in a window, {len(excused - unneeded)} have a reason for no specimen")
    if unneeded:
        print("shown, or gone, and still excused:", ", ".join(sorted(unneeded)))
    if missing:
        print("no specimen shows:", ", ".join(missing))
    return missing or unneeded


# To look over


def sheets(entries, out, folder):
    folder.mkdir(parents=True, exist_ok=True)
    font = ImageFont.load_default(20)
    groups = {}
    for own in entries:
        groups.setdefault(own["group"], []).append(own)
    for group, all in groups.items():
        for theme in ("dark", "light"):
            cells = [(own["id"].removeprefix(group + "-"), shot) for own in all
                     for shot in own["pictures"] if shot["theme"] == theme]
            sheet(cells, out, folder / f"{group}-{theme}", font, theme)


def sheet(cells, out, name, font, theme, wide=2400, high=2400):
    paper, words = ((40, 42, 48), (255, 220, 120)) if theme == "dark" else ((205, 208, 214), (120, 40, 0))
    page = Image.new("RGB", (wide, high), paper)
    pen, x, y, line, number = ImageDraw.Draw(page), 10, 10, 0, 1
    for id, shot in cells:
        image = Image.open(out / shot["file"]).convert("RGB")
        width = max(image.width, 220)
        if x + width > wide:
            x, y, line = 10, y + line + 14, 0
        if y + image.height + 30 > high:
            page.crop((0, 0, wide, y)).save(f"{name}-{number}.png")
            page, number = Image.new("RGB", (wide, high), paper), number + 1
            pen, x, y, line = ImageDraw.Draw(page), 10, 10, 0
        state = "" if shot["state"] == "rest" else f" [{shot['state']}]"
        pen.text((x, y), id + state, fill=words, font=font)
        page.paste(image, (x, y + 26))
        x, line = x + width + 14, max(line, image.height + 26)
    page.crop((0, 0, wide, min(high, y + line + 10))).save(f"{name}-{number}.png")


if __name__ == "__main__":
    main()
