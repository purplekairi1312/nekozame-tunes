#!/usr/bin/env python3
# make.py NOTO_DIR: the pages' fonts, the frontend's (Noto Sans CJK JP Black, Bold and
# Regular, SIL Open Font License 1.1), cut down to whole Latin (ASCII, Latin-1, Latin
# Extended-A: every Spanish and Catalan letter), the usual punctuation and symbols, and the
# Japanese of the fixed headings (text.txt). Titles and names aren't drawn with these: they
# use the phone's own fonts. Renamed, as the licence asks of a changed copy: "Nekozame Black", "Nekozame
# Bold", "Nekozame Regular". Needs fonttools.
import os, sys
from fontTools import subset
from fontTools.ttLib import TTFont

here = os.path.dirname(os.path.abspath(__file__))
text = open(os.path.join(here, "text.txt"), encoding="utf-8").read().replace("\n", "")
ranges = [(0x20, 0x7e), (0xa0, 0x17f), (0x2010, 0x2027), (0x2030, 0x203a), (0x2190, 0x2193), (0x25a0, 0x25cf), (0x2600, 0x266f), (0x3000, 0x3003), (0xff01, 0xff5e)]
text += "".join(chr(c) for a, b in ranges for c in range(a, b + 1))
for weight, src in (("Black", "NotoSansCJKjp-Black.otf"), ("Bold", "NotoSansCJKjp-Bold.otf"), ("Regular", "NotoSansCJKjp-Regular.otf")):
    opts = subset.Options()
    opts.name_IDs = ["*"]
    opts.layout_features = ["*"]
    font = TTFont(os.path.join(sys.argv[1], src))
    s = subset.Subsetter(opts)
    s.populate(text=text)
    s.subset(font)
    family = f"Nekozame {weight}"
    for rec in font["name"].names:
        if rec.nameID in (1, 4, 16):
            rec.string = family
        elif rec.nameID in (2, 17):
            rec.string = "Regular"
        elif rec.nameID == 6:
            rec.string = f"Nekozame{weight}-Regular"
    font["OS/2"].usWeightClass = 400
    font.save(os.path.join(here, f"{weight.lower()}.otf"))
