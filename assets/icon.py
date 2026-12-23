"""Draws the app icon: `python3 assets/icon.py` writes laxy.png and laxy.ico."""
import math
from pathlib import Path

from PIL import Image, ImageDraw

TILE, WHITE, PALE = "#6A56B8", "#FFFFFF", "#C9BCFA"
FINE = 8  # Drawn this many times larger, for smooth edges.


def icon(size):
    """A set of tools, one of them a play button. Measures are in percent."""
    image = Image.new("RGBA", (size * FINE, size * FINE))
    draw = ImageDraw.Draw(image)
    unit = size * FINE / 100

    # A square whose sides curve all the way, not only in the corners.
    def bend(value):
        return 50 + 49.9 * math.copysign(abs(value) ** (2 / 4.6), value)

    turns = [math.radians(i / 2) for i in range(720)]
    draw.polygon([(bend(math.cos(t)) * unit, bend(math.sin(t)) * unit) for t in turns], fill=TILE)

    for x, y in [(25, 25), (25, 53), (53, 53)]:
        draw.rounded_rectangle([v * unit for v in (x, y, x + 22, y + 22)], 6 * unit, fill=WHITE)
    points = [(x * unit, y * unit) for x, y in [(57.5, 29.5), (57.5, 42.5), (70, 36)]]
    r = 3.5 * unit
    draw.polygon(points, fill=PALE)
    draw.line(points + points[:2], fill=PALE, width=round(2 * r), joint="curve")
    for x, y in points:
        draw.ellipse((x - r, y - r, x + r, y + r), fill=PALE)
    return image.resize((size, size), Image.LANCZOS)


if __name__ == "__main__":
    here = Path(__file__).parent
    icon(256).save(here / "laxy.png")
    sizes = [16, 20, 24, 32, 40, 48, 64, 128]
    icon(256).save(here / "laxy.ico", sizes=[(s, s) for s in [*sizes, 256]], append_images=[icon(s) for s in sizes])
