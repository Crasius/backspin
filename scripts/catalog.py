"""The catalogue of the SDK for its documentation: a picture of every building block together with
the code that makes it, and a map of the app's window with its areas and places.

    python scripts/catalog.py <folder> [--released <rev>] [--sheet <folder>] [--tool <program>]
                              [--pages docs/addons/pictures] [--taken] [--check]

The specimens are functions of the example add-on `addons/examples/gallery`. Its tests hand each of
them over, `backspin shot` draws them, and this cuts them out, puts the code beside them and writes
`catalog.json` last. The window and the example add-ons in it are drawn by tests of the app
(`map_walkthrough`, `examples_walkthrough`), which say where everything is on them. It can be run again
after every change of the SDK; a picture that is gone goes.

- `--released` is what users have (a tag): what its reference does not name is `next`.
- `--sheet` also writes sheets with all pictures side by side, for somebody to look over.
- `--pages` also cuts the pictures of the pages in `docs/addons` out of those of the window.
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
SCREENS = ROOT / "target" / "screens"
# The tests of the app that draw its window.
WALKS = ("map_walkthrough", "examples_walkthrough")
REFERENCE = "docs/addons/reference.md"
SETUP = "crates/backspin/src/setup/mod.rs"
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
    places = read_places()
    reference = Reference((ROOT / REFERENCE).read_text(encoding="utf-8"))
    missing = coverage(specimens + places, reference)
    if args.check:
        sys.exit(1 if missing else 0)
    out = Path(args.folder)
    out.mkdir(parents=True, exist_ok=True)
    if not args.taken:
        draw(args.tool)
    released = Reference(git("show", f"{args.released}:{REFERENCE}"))
    before = named_in(out / "catalog.json")
    # Pillow lets go of the interpreter while it packs a picture.
    with ThreadPoolExecutor(6) as many:
        entries = list(many.map(lambda own: entry(own, reference, released, out), specimens))
    if wrong := [own for own in entries if isinstance(own, str)]:
        raise SystemExit("\n".join(wrong))
    screens = [Screen(path) for path in sorted(SCREENS.glob("*.json"))]
    entries += [entry_of_place(own, screens, released_places(args.released), out) for own in places]
    window = [own.described(places, out) for own in screens if not own.told["of"]]
    examples = [own.of_example(out) for own in screens if own.told["of"]]
    catalog = {"commit": git("rev-parse", "HEAD").strip(), "specimens": entries, "screens": window,
               "examples": examples}
    write_whole(out / "catalog.json", json.dumps(catalog, ensure_ascii=False, indent=2) + "\n")
    now = named_in(out / "catalog.json")
    for gone in before - now:
        (out / gone).unlink(missing_ok=True)
    if args.sheet:
        sheets(entries, out, Path(args.sheet))
    if args.pages:
        pictures_of_pages(screens, Path(args.pages))
    pictures = sum(len(own["pictures"]) for own in entries)
    print(f"{len(entries)} specimens, {pictures} pictures, {len(screens)} screens: {out}")


def read_arguments():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("folder", nargs="?", default=str(ROOT / "target" / "catalog"))
    parser.add_argument("--released", default="HEAD")
    parser.add_argument("--sheet")
    parser.add_argument("--pages")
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
    for old in SCREENS.glob("*"):
        old.unlink()
    subprocess.run(["cargo", "test", "--quiet", "--locked", *manifest, "-p", "bsp-app", "--", *WALKS],
                   env=os.environ | {"BSP_SHOTS": str(SCREENS)}, check=True, stdout=subprocess.DEVNULL)


# The specimens and their code


def chapter_names():
    """The chapters in their order, as `CHAPTERS` has them."""
    return re.findall(r'Chapter \{\s*id: "(\w+)"', (GALLERY / "src/lib.rs").read_text(encoding="utf-8"))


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


def types(lines, addon):
    """Every struct of a file but the add-on by its name, with the `impl`s of it: their lines, first
    and last. The functions in them belong to it."""
    all, at = {}, 0
    while at < len(lines):
        begins = re.match(r"(?:pub(?:\(crate\))? )?(?:struct|impl(?: \w+ for)?) (\w+)", lines[at])
        if begins and begins[1] != addon:
            last = at if lines[at].endswith(("}", ";")) else lines.index("}", at)
            first = at
            while re.match(r"///|#\[", lines[first - 1]):
                first -= 1
            all.setdefault(begins[1], []).append((first, last))
            at = last
        at += 1
    return all


def fields(file, addon):
    """What an add-on holds, by its name: the line that declares it."""
    source = (GALLERY / "src" / file).read_text(encoding="utf-8")
    body = re.search(rf"pub struct {addon} \{{\n(.*?)\n\}}", source, re.S)[1]
    return {line.split(":")[0].strip(): line.strip().rstrip(",") for line in body.splitlines()}


def fields_used(parts, held):
    """The names of what an add-on holds (`held`) that this code of it uses. In the methods of a struct
    beside the add-on `self` is that struct."""
    own = [part for part in parts if not re.search(r"^(?:pub(?:\(crate\))? )?struct ", part, re.M)]
    return sorted(set(re.findall(r"self\.(\w+)", "\n".join(own))) & held.keys())


def read_chapter(name):
    path = GALLERY / "src" / f"{name}.rs"
    source = path.read_text(encoding="utf-8")
    lines = source.splitlines()
    here, structs = own_functions(lines, "Gallery")
    held = fields("lib.rs", "Gallery")
    table = source[source.index("ALL:"):source.index("];")]
    all = []
    for own in re.finditer(r'specimen!\(\s*(\w+),\s*"([^"]+)"\s*\)((?:\s*\.\w+\([^)]*\))*)', table):
        make, title, more = own.groups()
        shows = re.search(r'\.of\("([^"]+)"\)', more)
        first, last = here[make]
        code = body_of(lines, first, last)
        parts = made_of(code, lines, here, structs, {make})
        constants = [line for line in lines if (word := re.match(r"const (\w+)", line)) and
                     re.search(rf"\b{word[1]}\b", code)]
        used = fields_used([code, *parts], held)
        all.append({
            "id": f"{name}-{make.replace('_', '-')}",
            "group": name,
            "name": shows[1] if shows else make,
            "title": title,
            "shown_state": state_word(shows[1] if shows else make),
            "says": said_above(lines, first),
            "code": "\n\n".join(["\n".join([*constants, "", code]).strip("\n") if constants else code, *parts]),
            "fields": [held[own] for own in used],
            "source": f"{path.relative_to(ROOT).as_posix()}:{first + 1}-{last + 1}",
        })
    return all


def said_above(lines, first):
    """The words of the comment above a line."""
    above = first
    while re.match(r"\s*(///|#\[)", lines[above - 1]):
        above -= 1
    words = [line.strip()[3:].strip() for line in lines[above:first] if line.strip().startswith("///")]
    return " ".join(words)


def own_functions(lines, addon):
    """The functions of an add-on's file that no struct beside the add-on has, and those structs."""
    structs = types(lines, addon)
    of_structs = {line for blocks in structs.values() for first, last in blocks for line in range(first, last)}
    return {name: at for name, at in functions(lines).items() if at[0] not in of_structs}, structs


def made_of(code, lines, here, structs, seen):
    """What of the same file some code is made of besides, from the outside in: first the functions
    some code names (a look, a part of the view, a handler with something in it), then the structs."""
    parts, waiting = [], [code]

    def meet(part):
        parts.append(part)
        waiting.append(part)

    while waiting:
        text = waiting.pop(0)
        for name in re.findall(r"(?:Self::|self\.)?\b(\w+)\b", text):
            if name in here and name not in seen:
                is_free = not lines[here[name][0]].startswith(" ")
                if is_called(name, text, is_free):
                    seen.add(name)
                    meet(dedent(lines[here[name][0]:here[name][1] + 1]))
        for name, blocks in structs.items():
            if name not in seen and re.search(rf"\b{name}\b", text):
                seen.add(name)
                meet("\n\n".join("\n".join(lines[first:last + 1]) for first, last in blocks))
    return parts


def state_word(name):
    """`FocusSeen` as it stands in the name of a picture."""
    words = {"FocusSeen": "focus", "FocusWithin": "focus"}
    return words.get(name) or re.sub(r"(?<!^)([A-Z])", r"-\1", name).lower()


def is_called(name, text, is_free):
    """Whether a function of the chapter is meant, and not one of the SDK that is called alike: no
    free function of the chapter is (`is_free`)."""
    return re.search(rf"(Self::|self\.){name}\b", text) or (
        is_free and re.search(rf"(?<![\w.:]){name}\(", text)) or (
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
    """The generated reference: every public word with its line and what it is for. Words of several types
    are called the same, and some like a function, so a method is known with its dot and with its type:
    `picture`, `.picture` and `Player::picture`."""

    def __init__(self, text):
        self.sections = {}
        words = []
        section, type = "", ""
        for line in text.splitlines():
            if line.startswith("## "):
                section, type = line[3:], ""
            if about := re.match(r"`(\w+)`: (.+)", line):
                type = about[1]
                words.append((section, type, (type, about[2])))
            row = re.match(r"\| `(.+?)` \| (.*) \|$", line)
            if not row:
                continue
            signature, says = row[1].replace("\\|", "|"), row[2].replace("\\|", "|")
            name = re.match(r"(\.?)([\w:]+)", signature)
            if name:
                words.append((section, name[0], (signature, says)))
                words.append((section, f"{type}::{name[2]}", (signature, says)))
                self.sections.setdefault(section, []).append(name[2])
        # Without a type it is what a view has, not what is called the same where nothing is seen.
        words.sort(key=lambda word: not word[0].startswith(SEEN))
        self.rows = {}
        for _, name, row in words:
            self.rows.setdefault(name, row)

    def find(self, name, code):
        """The line of a word a specimen shows. Its code tells `columns(..)` from `.columns(..)`."""
        is_method = f".{name}(" in code and not re.search(rf"(?<![.\w]){name}\(", code)
        first, second = (f".{name}", name) if is_method else (name, f".{name}")
        return self.rows.get(first) or self.rows.get(second)


class Wrong(Exception):
    """What keeps a specimen out of the catalogue."""


def entry(own, reference, released, out):
    """What the catalogue has of a specimen, or what is wrong with it."""
    known = reference.find(own["name"], own["code"])
    signature, says = known or (own["name"], "")
    is_out = released.find(own["name"], own["code"]) is not None or not known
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


# The window: its areas and places

# What a method in an area takes, by what the area is about.
ABOUT = {"Nothing": "", "Game": "&str", "Clip": "&Clip", "Clips": "&[Clip]", "Wall": "&OnWall"}
BESIDE = {"Above": "above", "Below": "below", "InLine": "in line", None: None}
# The room around a place in its picture, and the least its picture shows, in points.
AROUND_PLACE = 36
LEAST_PLACE = (420, 180)


def read_places():
    """The places as `src/place.rs` has them: the line of `setup` and what it names."""
    path = GALLERY / "src" / "place.rs"
    source = path.read_text(encoding="utf-8")
    lines = source.splitlines()
    here, structs = own_functions(lines, "Places")
    held = fields("place.rs", "Places")
    all = []
    for call, title in re.findall(r'place\("(\w+)", "([^"]+)"', source):
        added = re.search(rf"^ *app\.{call}\b.*?;$", source, re.S | re.M)
        line = dedent(added[0].splitlines())
        parts = made_of(line, lines, here, structs, {"setup"})
        used = fields_used(parts, held)
        all.append({
            "id": f"place-{call.replace('_', '-')}",
            "name": call,
            "title": title,
            "says": next(filter(None, said_of(line, lines, here, structs)), title),
            "code": "\n\n".join([line, *parts]),
            "fields": [held[own] for own in used],
            "source": f"{path.relative_to(ROOT).as_posix()}:{source.count(chr(10), 0, added.start()) + 1}",
        })
    return all


def said_of(line, lines, here, structs):
    """The words above the first function or struct a line names that has some."""
    for name in re.findall(r"\b(\w+)\b", line):
        if name in structs:
            first, last = structs[name][0]
            yield said_above(lines, next(at for at in range(first, last) if "struct " in lines[at]))
        elif name in here:
            yield said_above(lines, here[name][0])


def place_signature(call, source):
    """`app.card(card: fn(&self, &Clip) -> ..)`, from the method of `Setup`; `None` where it has none."""
    declared = re.search(rf"    pub fn {call}(<[^(]*>)?\(\s*&mut self,?", source)
    if not declared:
        return None
    if call == "settings":
        return "app.settings::<Prefs>()"
    inputs = [" ".join(own.split()) for own in inputs_of(source[declared.end():])]
    return f"app.{call}({', '.join(as_written(own) for own in inputs if own)})"


def inputs_of(source):
    """What stands before the end of the round brackets, cut at the commas between the inputs."""
    depth, begin = 0, 0
    for at, sign in enumerate(source.replace("->", "  ")):
        if sign in "([<{":
            depth += 1
        elif sign == "," and depth == 0:
            yield source[begin:at]
            begin = at + 1
        elif sign in ")]>}":
            if depth == 0:
                yield source[begin:at]
                return
            depth -= 1


# What a type of `Setup` stands for.
TYPES = {"V": "View", "impl IntoView": "View", "C": "CardFace", "Option<K>": "Option<String>"}


def as_written(own):
    """An input as an author thinks of it: the method they hand over, not the trait it has to be."""
    name, kind = own.split(": ", 1)
    kind = kind.removesuffix(" + 'static").replace("&'static ", "&")
    if handed := re.match(r"impl Fn\(&T(?:, )?(.*)\) -> (.*)", kind):
        about = ", ".join(filter(None, ["&self", handed[1]]))
        gives = TYPES.get(handed[2], handed[2])
        return f"{name}: fn({about}) -> {gives}"
    if fills := re.match(r"impl Fills<T, (.*?), M", kind):
        about = "&self" if fills[1] == "()" else f"&self, &{fills[1]}"
        return f"{name}: fn({about}) -> View, or a component"
    return f"{name}: a handler" if kind.startswith("impl Action<") else own


def released_places(released):
    return git("show", f"{released}:{SETUP}")


class Screen:
    """A screen of the app as the test drew it."""

    def __init__(self, path):
        self.told = json.loads(path.read_text(encoding="utf-8"))
        self.id = self.told["id"]
        self.images = {theme: Image.open(path.with_name(f"{self.id}-{theme}.png")).convert("RGB")
                       for theme in ("dark", "light")}

    def described(self, places, out):
        """A screen of the map: the areas of the app on it, and the places of add-ons."""
        says = {own["name"]: own["says"] for own in places}
        stood = [{"call": f"app.{own['call']}(..)", "specimen": f"place-{own['call'].replace('_', '-')}",
                  "says": says[own["call"]], **placed(own["rect"])} for own in self.told["places"]]
        return {**self.written("screen", out), "places": stood}

    def of_example(self, out):
        """A picture of an example add-on: what of it is where, and the line of code that puts it there."""
        parts = [{"call": own["call"], "says": own["title"], **placed(own["rect"])}
                 for own in self.told["places"]]
        return {"example": self.told["of"], **self.written("example", out), "parts": parts}

    def written(self, group, out):
        size = {"width": round(self.told["width"]), "height": round(self.told["height"])}
        pictures = []
        for theme, image in self.images.items():
            name = f"{group}-{self.id}-{theme}.webp"
            image.save(out / name, "WEBP", quality=84, method=4)
            pictures.append({"file": name, "theme": theme, **size, "scale": SCALE})
        constants = area_constants()
        areas = [{"const": constants[own["name"]], "name": own["name"], "says": own["said"],
                  **placed(own["rect"]), "beside": BESIDE[own["beside"]],
                  "replace": own["is_replaced"], "about": ABOUT[own["gives"]]}
                 for own in self.told["areas"]]
        return {"id": self.id, "title": self.told["title"], "pictures": pictures, "areas": areas}

    def rect_of(self, call):
        return next((own["rect"] for own in self.told["places"] if own["call"] == call), None)


def placed(rect):
    return dict(zip("xywh", (round(side, 1) for side in rect)))


def area_constants():
    """The constant of each area by its name: `backspin/player` is `PLAYER`."""
    source = (ROOT / "crates/backspin/src/area.rs").read_text(encoding="utf-8")
    pairs = re.findall(r'pub const (\w+): AreaOf<.*?AreaOf::named\("([^"]+)"\)', source, re.S)
    return {name: constant for constant, name in pairs}


def entry_of_place(own, screens, released, out):
    """What the catalogue has of a place: cut out of the first screen it is on."""
    signature = place_signature(own["name"], (ROOT / SETUP).read_text(encoding="utf-8"))
    pictures = []
    on = [screen for screen in screens if screen.rect_of(own["name"])]
    if on:
        # The screen on which it is what the eye is to find: a page on its own one.
        screen = next((screen for screen in on if screen.id == own["name"]), on[0])
        room = around_place(screen.rect_of(own["name"]), screen.told)
        for theme, image in screen.images.items():
            name = f"{own['id']}-{theme}.webp"
            box = [round(side * SCALE) for side in room]
            save(image.crop(box), out / name)
            pictures.append(described(name, theme, "rest", box))
    return {
        "id": own["id"], "group": "place", "name": own["name"], "title": own["title"],
        "says": own["says"], "signature": signature, "code": own["code"], "fields": own["fields"],
        "source": own["source"], "since": "0.8" if place_signature(own["name"], released) else "next",
        "pictures": pictures, "frames": None,
    }


def around_place(rect, told):
    """The part of the window that shows a place, in whole points."""
    room = []
    for at, least, most in zip((0, 1), LEAST_PLACE, (told["width"], told["height"])):
        begin, size = rect[at] - AROUND_PLACE, rect[at + 2] + 2 * AROUND_PLACE
        begin -= max(0, least - size) / 2
        size = max(size, least)
        begin = max(0, min(begin, most - size))
        room.append((round(begin), round(min(begin + size, most))))
    return room[0][0], room[1][0], room[0][1], room[1][1]


# The pictures in the pages of `docs/addons`: the screen each is cut out of, and which part of it, in points.
PAGES = {
    "wall": ("library", (0, 0, 1500, 545)),
    "menu": ("clip-menu", (256, 165, 1250, 444)),
    "player": ("player-panel", (60, 60, 1500, 860)),
}


def pictures_of_pages(screens, folder):
    """Those a page shows: `wall.webp` in the dark, `wall-light.webp` in the light."""
    for name, (id, part) in PAGES.items():
        screen = next(screen for screen in screens if screen.id == id)
        for theme, image in screen.images.items():
            cut = image.crop([side * SCALE for side in part])
            cut = cut.resize((part[2] - part[0], part[3] - part[1]), Image.LANCZOS)
            save(cut, folder / f"{name}{'' if theme == 'dark' else '-light'}.webp")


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
        "keyed_list showing when_empty alone titled arrange",
    "it takes something away that another specimen has":
        "no_fill flat closed off",
    "it is a bound, seen where it is reached":
        "at_most at_least below between max_height min_height room_for shown_count",
    "it is a word beside one that is shown, or the value behind it":
        "split_down in_one_line draws lay each_part struck slanted in_minutes Corners::Tile "
        "Scrolls::down Pads::each Pads::top Pads::left Pads::right Fill::Along Fill::Around "
        "Fill::Follows Fill::Turning Fill::Picture Color::Of Shape::Line Shape::Part "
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
