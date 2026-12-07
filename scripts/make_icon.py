#!/usr/bin/env python3
"""Rasterize the APV icon: assets/icon.svg's geometry -> PNG + Windows ICO.

Draws at 1024px from the same coordinates as the SVG (multiplied by 4),
downsamples with LANCZOS, writes assets/icon-512.png and a multi-size
assets/apv.ico (16-256px, what Windows/mingw resource embedding want).
"""
import os
from PIL import Image, ImageDraw, ImageFont

S = 4  # SVG viewBox 256 -> 1024
FONT = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
OUT = os.path.join(os.path.dirname(__file__), "..", "assets")


def px(v):
    return int(round(v * S))


def vertical_gradient(size, top, bottom):
    img = Image.new("RGBA", (size, size))
    draw = ImageDraw.Draw(img)
    for y in range(size):
        t = y / (size - 1)
        color = tuple(int(round(top[i] + (bottom[i] - top[i]) * t)) for i in range(3)) + (255,)
        draw.line([(0, y), (size, y)], fill=color)
    return img


def main():
    size = 256 * S
    # Red tile, slightly darker toward the bottom.
    img = vertical_gradient(size, (0xE8, 0x45, 0x3C), (0xA8, 0x23, 0x1C))

    # Rounded tile mask.
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, size - 1, size - 1], radius=px(56), fill=255)
    tile = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    tile.paste(img, (0, 0), mask)
    img = tile

    # A4-ish sheet (116 x 164) with its top-right corner cut out (the fold's
    # outside — the SVG path does the same, letting the tile show through).
    mask = Image.new("L", (size, size), 0)
    mdraw = ImageDraw.Draw(mask)
    mdraw.rounded_rectangle([px(70), px(44), px(186), px(208)], radius=px(10), fill=255)
    mdraw.polygon([(px(156), px(44)), (px(186), px(44)), (px(186), px(74))], fill=0)
    sheet = Image.new("RGBA", (size, size), (0xFF, 0xFF, 0xFF, 255))
    img.paste(sheet, (0, 0), mask)

    draw = ImageDraw.Draw(img)
    draw.polygon([(px(156), px(44)), (px(186), px(74)), (px(156), px(74))], fill=(0xDC, 0xDC, 0xD6, 255))
    draw.line([(px(156), px(44)), (px(156), px(74)), (px(186), px(74))], fill=(0xBC, 0xBC, 0xB4, 255), width=px(0.5))

    # Text lines.
    for x, y, w in [(82, 96, 68), (82, 114, 54), (82, 132, 62)]:
        draw.rounded_rectangle([px(x), px(y), px(x + w), px(y + 10)], radius=px(5), fill=(0xCF, 0xCF, 0xC9, 255))

    # PDF badge + text.
    draw.rounded_rectangle([px(86), px(154), px(170), px(194)], radius=px(9), fill=(0xE8, 0x45, 0x3C, 255))
    font = ImageFont.truetype(FONT, px(25))
    draw.text((px(128), px(183)), "PDF", font=font, fill=(0xFF, 0xFF, 0xFF, 255), anchor="ms")

    icon_512 = img.resize((512, 512), Image.LANCZOS)
    icon_512.save(os.path.join(OUT, "icon-512.png"))

    ico_path = os.path.join(OUT, "apv.ico")
    img.save(ico_path, format="ICO", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    print("wrote assets/icon-512.png and assets/apv.ico")


if __name__ == "__main__":
    main()
