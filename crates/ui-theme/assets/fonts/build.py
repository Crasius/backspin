"""Builds the app's two font files from the official Inter release. Dev-time only: the app embeds
the outputs, nothing runs this at build or run time.

Source: `InterVariable.ttf` of Inter 4.1 (https://github.com/rsms/inter/releases/tag/v4.1,
`Inter-4.1.zip`), SIL OFL 1.1 (`Inter-OFL.txt`, the release's `LICENSE.txt`). The licence
reserves no font name, so the derived files may keep "Inter" in theirs.

Outputs:
- `Inter-Variable.ttf`: Inter with the optical-size axis pinned at 14, its default, which is what
  a Google Fonts link serves when it asks for weights only, and the weight axis cut to 400..700,
  the four weights the app draws (400, 500, 600, 700).
- `InterTabularDigits-Variable.ttf`: the same instance's tabular figures (`tnum`) mapped to the
  plain digit codepoints, nothing else. The app puts it in front of Inter in every text family,
  since every number the app draws is tabular and egui applies no OpenType features.

Run (Python 3.12 with fonttools 4.59):
    python build.py path/to/InterVariable.ttf
"""

import io
import sys
from pathlib import Path

from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

HERE = Path(__file__).parent
DIGITS = [ord(c) for c in "0123456789"]


def instance(source):
    font = TTFont(source)
    cut = instancer.instantiateVariableFont(font, {"opsz": 14, "wght": (400, 700)})
    # A round trip through bytes: the subsetter cannot read the instancer's lazy glyph variations.
    data = io.BytesIO()
    cut.save(data)
    data.seek(0)
    return TTFont(data)


def rename(font, family, postscript):
    for record in font["name"].names:
        if record.nameID in (1, 4, 16):
            record.string = family
        elif record.nameID == 6:
            record.string = postscript


def build_text(source):
    font = instance(source)
    font.save(HERE / "Inter-Variable.ttf")


def build_tabular_digits(source):
    font = instance(source)
    cmap = font.getBestCmap()
    tnum = {}
    gsub = font["GSUB"].table
    for record in gsub.FeatureList.FeatureRecord:
        if record.FeatureTag != "tnum":
            continue
        for index in record.Feature.LookupListIndex:
            for table in gsub.LookupList.Lookup[index].SubTable:
                mapping = getattr(table, "mapping", None) or {}
                tnum.update(mapping)
    assert all(cmap[code] in tnum for code in DIGITS), "every digit has a tabular form"
    for table in font["cmap"].tables:
        if table.isUnicode():
            for code in DIGITS:
                if code in table.cmap and table.cmap[code] in tnum:
                    table.cmap[code] = tnum[table.cmap[code]]
    options = Options()
    options.layout_features = []
    options.name_IDs = ["*"]
    options.notdef_outline = True
    subsetter = Subsetter(options)
    subsetter.populate(unicodes=DIGITS)
    subsetter.subset(font)
    rename(font, "Inter Tabular Digits", "InterTabularDigits")
    font.save(HERE / "InterTabularDigits-Variable.ttf")


def main():
    source = Path(sys.argv[1])
    build_text(source)
    build_tabular_digits(source)


if __name__ == "__main__":
    main()
