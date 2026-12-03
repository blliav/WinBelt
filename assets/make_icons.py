# Draws the WinBelt icons (muted round badge, gold-grey strap, pale buckle) and the
# Auto-crop menu icon, then writes the .ico files and the package logo.
# Run:  python assets\make_icons.py   (needs Pillow)
from pathlib import Path
from PIL import Image, ImageDraw

HERE = Path(__file__).parent
SLATE = (0x5B, 0x67, 0x66, 255)
KHAKI = (0xA8, 0x9E, 0x8C, 255)
PALE = (0xE4, 0xE7, 0xE6, 255)
SIZES = [16, 20, 24, 32, 40, 48, 64, 256]
SS = 8  # draw large, then shrink, for smooth edges


def belt(px):
    s = px * SS / 64  # design grid is 64 units
    im = Image.new("RGBA", (px * SS, px * SS), (0, 0, 0, 0))
    mask = Image.new("L", im.size, 0)
    ImageDraw.Draw(mask).ellipse([2 * s, 2 * s, 62 * s, 62 * s], fill=255)
    layer = Image.new("RGBA", im.size, (0, 0, 0, 0))
    d = ImageDraw.Draw(layer)
    d.rectangle([0, 0, 64 * s, 64 * s], fill=SLATE)
    d.rectangle([0, 26 * s, 64 * s, 38 * s], fill=KHAKI)
    im.paste(layer, mask=mask)
    d = ImageDraw.Draw(im)
    d.rounded_rectangle([17 * s, 15 * s, 47 * s, 49 * s], radius=6 * s, fill=PALE)
    d.rounded_rectangle([23 * s, 21 * s, 41 * s, 43 * s], radius=2 * s, fill=SLATE)
    return im.resize((px, px), Image.LANCZOS)


def crop(px):
    s = px * SS / 64
    im = Image.new("RGBA", (px * SS, px * SS), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.ellipse([2 * s, 2 * s, 62 * s, 62 * s], fill=SLATE)
    w = 7 * s
    # two crop corners: top-left and bottom-right L shapes
    d.rectangle([16 * s, 12 * s, 16 * s + w, 46 * s], fill=PALE)
    d.rectangle([16 * s, 46 * s - w, 52 * s, 46 * s], fill=PALE)
    d.rectangle([48 * s - w, 18 * s, 48 * s, 52 * s], fill=KHAKI)
    d.rectangle([12 * s, 18 * s, 48 * s, 18 * s + w], fill=KHAKI)
    return im.resize((px, px), Image.LANCZOS)


def save_ico(draw, path):
    imgs = [draw(n) for n in SIZES]
    imgs[-1].save(path, format="ICO", sizes=[(n, n) for n in SIZES], append_images=imgs[:-1])


save_ico(belt, HERE / "winbelt.ico")
save_ico(crop, HERE / "crop.ico")
belt(150).save(HERE.parent / "package" / "content" / "logo.png")


print("icons written")
