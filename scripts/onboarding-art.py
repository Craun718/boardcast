"""Pieces of the iPad's first-run pictures, for scripts/onboarding-art.sh.

  onboarding-art.py ground <out.gray>             the dark halftone: dots every 12 px, brighter towards the middle

Raw 8-bit grey pixels out (ImageMagick's gray:), 1040 x 1668.
"""
import math
import sys

W, H = 1040, 1668


def ground(out):
    """Dots on near black, each as bright as a soft oval of light centred on the picture makes it."""
    background, peak, low = 11, 100, 13
    pixels = bytearray([background]) * (W * H)
    for cy in range(5, H, 12):
        for cx in range(7, W, 12):
            dx, dy = (cx - W / 2) / 310, (cy - H / 2) / 520
            value = low + (peak - low) * math.exp(-(dx * dx + dy * dy))
            for y in range(cy - 4, cy + 5):
                for x in range(cx - 4, cx + 5):
                    if 0 <= x < W and 0 <= y < H:
                        a = max(0.0, min(1.0, 3.4 - math.hypot(x - cx, y - cy)))
                        if a > 0:
                            pixels[y * W + x] = max(pixels[y * W + x], int(background + (value - background) * a))
    open(out, 'wb').write(bytes(pixels))


if __name__ == '__main__':
    {'ground': lambda: ground(sys.argv[2])}[sys.argv[1]]()
