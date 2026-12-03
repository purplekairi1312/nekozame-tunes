#!/usr/bin/env python3
# make.py: the app's launcher icons from the user's Blender render (nekozame-tunes-icon:
# the bubble with a chrome ♫, on flat plum; and in eighth/ the same with a ♪, the other
# icon you can pick, written as ic_launcher_eighth*): its adaptive layers made 216 and 432 pixels
# across (108dp at 2 and 4 pixels a dp), and its 512-pixel preview. Each density gets its
# own size, scaled nearest-neighbour so the render's pixels stay square; the background is a
# colour (res/values/colors.xml, icon_plum). Writes into app/src/main/res. Needs Pillow.
import os
from PIL import Image, ImageDraw
here = os.path.dirname(os.path.abspath(__file__))
res = os.path.join(here, "..", "..", "app", "src", "main", "res")
D = {"mdpi": 1, "hdpi": 1.5, "xhdpi": 2, "xxhdpi": 3, "xxxhdpi": 4}

def layer(name, size):
    # from the nearest render at or above the size
    src = f"{name}-216.png" if size <= 216 else f"{name}-432.png"
    im = Image.open(os.path.join(here, src)).convert("RGBA")
    return im if im.width == size else im.resize((size, size), Image.NEAREST)

def make(folder, suffix):
    global here
    base = here
    here = os.path.join(base, folder)
    preview = Image.open(os.path.join(here, "nekozame-tunes-preview-512.png")).convert("RGBA")
    for name, f in D.items():
        out = os.path.join(res, f"mipmap-{name}")
        os.makedirs(out, exist_ok=True)
        for old in ("ic_launcher_background.png",):
            p = os.path.join(out, old)
            if os.path.exists(p):
                os.remove(p)
        size = round(108 * f)
        layer("ic_launcher_foreground", size).save(os.path.join(out, f"ic_launcher{suffix}_foreground.png"))
        layer("ic_launcher_monochrome", size).save(os.path.join(out, f"ic_launcher{suffix}_monochrome.png"))
        # the single images older launchers show: the preview, square and round
        small = round(48 * f)
        legacy = preview.resize((small, small), Image.NEAREST)
        for file, shape in ((f"ic_launcher{suffix}.png", "square"), (f"ic_launcher{suffix}_round.png", "round")):
            m = Image.new("L", legacy.size, 0)
            d = ImageDraw.Draw(m)
            if shape == "round":
                d.ellipse((0, 0, small - 1, small - 1), fill=255)
            else:
                # full bleed: the plum to every edge (a launcher's own mask cuts it to its shape)
                d.rectangle((0, 0, small - 1, small - 1), fill=255)
            im = Image.new("RGBA", legacy.size, (0, 0, 0, 0))
            im.paste(legacy, (0, 0), m)
            im.save(os.path.join(out, file))

    here = base


make(".", "")
make("eighth", "_eighth")
