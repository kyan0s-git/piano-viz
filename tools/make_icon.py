"""Draw the app icon at every size the platforms want.

usage: python3 tools/make_icon.py packaging/icons
A dark tile, a strip of keys, and one ember note landing on a lit key:
the app in one picture. Flat shapes only, so it stays crisp at 16 px.
"""
import sys
from PIL import Image, ImageDraw

TILE = (0x16, 0x15, 0x14, 255)
IVORY = (0xec, 0xe6, 0xda, 255)
EBONY = (0x12, 0x12, 0x11, 255)
EMBER = (0xff, 0x8a, 0x3d, 255)
GAP = (0x16, 0x15, 0x14, 255)


def draw(size):
    s = size * 4  # draw large, then downsample for clean edges
    im = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    u = s / 64
    d.rounded_rectangle([2 * u, 2 * u, 62 * u, 62 * u], radius=14 * u, fill=TILE)
    # Keys: four white keys across the bottom.
    top, bottom, left, w = 33 * u, 54 * u, 10 * u, 11 * u
    for i in range(4):
        x0 = left + i * w
        fill = EMBER if i == 1 else IVORY
        d.rounded_rectangle([x0 + 0.6 * u, top, x0 + w - 0.6 * u, bottom], radius=2 * u, fill=fill)
    # Black keys between them, over the top half.
    for i in (1, 3):
        cx = left + i * w
        d.rounded_rectangle([cx - 2.6 * u, top - 0.5 * u, cx + 2.6 * u, top + 11 * u], radius=1.2 * u, fill=EBONY)
    # The falling note, about to land on the lit key.
    nx0, nx1 = left + w + 1.2 * u, left + 2 * w - 1.2 * u
    d.rounded_rectangle([nx0, 10 * u, nx1, 27 * u], radius=2.5 * u, fill=EMBER)
    return im.resize((size, size), Image.LANCZOS)


def main(out):
    import os
    os.makedirs(out, exist_ok=True)
    sizes = [16, 24, 32, 48, 64, 128, 256, 512]
    imgs = {n: draw(n) for n in sizes}
    for n, im in imgs.items():
        im.save(f"{out}/piano-viz-{n}.png", optimize=True)
    imgs[256].save(f"{out}/piano-viz.ico", sizes=[(n, n) for n in (16, 24, 32, 48, 64, 128, 256)])
    imgs[512].save(f"{out}/piano-viz.icns")


if __name__ == "__main__":
    main(sys.argv[1])
