#!/usr/bin/env python3
"""Rasterise the boot screen's labels (Inter, alpha-only) into assets/*.a8: u16 width, u16 height
(little endian), then width*height alpha bytes. Run from system/splash after changing a text:
    python3 assets/gen_labels.py"""
import struct
from PIL import Image, ImageDraw, ImageFont

FONT = "../../libs/ui/theme/slint/fonts/InterVariable.ttf"
LABELS = {
    # name: (text, pixel size, weight)
    "update_title": ("Installing update", 34, 600),
    "update_note": (
        "This can take a few minutes. Do not unplug or switch off the device.", 22, 400),
    "setup_title": ("Setting up your device", 34, 600),
    "setup_note": (
        "The first start takes a few minutes. Do not unplug or switch off the device.", 22, 400),
    "wordmark": ("Taunus Linux", 85, 600),
}
for name, (text, px, weight) in LABELS.items():
    f = ImageFont.truetype(FONT, px)
    try:
        f.set_variation_by_axes([min(max(px, 14), 32), weight])  # optical size, weight
    except Exception as e:  # Pillow without variable-font support: the default instance
        print(f"warning: {name}: cannot set the font's weight: {e}")
    l, t, r, b = f.getbbox(text)
    img = Image.new("L", (r - l + 4, b - t + 8), 0)
    ImageDraw.Draw(img).text((2 - l, 4 - t), text, font=f, fill=255)
    w, h = img.size
    open(f"assets/{name}.a8", "wb").write(struct.pack("<HH", w, h) + img.tobytes())
    print(name, w, h)

# the shell continues the boot screen (BootWindow): the same wordmark as a PNG in the text colour
w, h = struct.unpack("<HH", open("assets/wordmark.a8", "rb").read(4))
a = Image.frombytes("L", (w, h), open("assets/wordmark.a8", "rb").read()[4:])
png = Image.new("RGBA", (w, h), (236, 238, 242, 0))
png.putalpha(a)
png.save("../../session/shell/ui/images/boot-wordmark.png")
print("boot-wordmark.png", w, h)
