#!/usr/bin/env python3
"""The Taunus Linux wordmark (Inter Display semibold, the system font)
at the sizes in this directory:
taunus-linux-wordmark-W.png (light text, transparent) and
taunus-linux-wordmark-dark-bg-W.png (on the dark background, 12.5 % margin).
Run from the repository root: python3 res/brand/gen_wordmark.py"""
from PIL import Image, ImageDraw, ImageFont

FONT = "libs/ui/theme/slint/fonts/InterVariable.ttf"
TEXT = "Taunus Linux"
INK = (236, 238, 242)
BG = (15, 16, 20)

def render_mask(width):
    """The text as a grayscale mask, `width` pixels wide."""
    # render big, then scale to the width
    font = ImageFont.truetype(FONT, 1000)
    font.set_variation_by_axes([32, 600])  # optical size (Display), weight (semibold)
    left, top, right, bottom = font.getbbox(TEXT)
    mask = Image.new("L", (right - left, bottom - top), 0)
    ImageDraw.Draw(mask).text((-left, -top), TEXT, font=font, fill=255)
    height = max(1, round(mask.height * width / mask.width))
    return mask.resize((width, height), Image.LANCZOS)

for width in (128, 256, 512, 1024, 2048, 4096):
    mask = render_mask(width)
    img = Image.new("RGBA", mask.size, INK + (0,))
    img.putalpha(mask)
    img.save(f"res/brand/taunus-linux-wordmark-{width}.png")
    pad = width // 8
    mask = render_mask(width - 2 * pad)
    img = Image.new("RGB", (width, mask.height + 2 * pad), BG)
    img.paste(Image.new("RGB", mask.size, INK), (pad, pad), mask)
    img.save(f"res/brand/taunus-linux-wordmark-dark-bg-{width}.png")
    print(width)
