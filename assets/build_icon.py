"""Render assets/flexypad.svg into flexypad.ico (Windows resource) and flexypad.png.

Run after editing the SVG:

    uv run --with resvg-py --with pillow assets/build_icon.py
"""

import io
from pathlib import Path

import resvg_py
from PIL import Image

ASSETS = Path(__file__).resolve().parent
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]


def render(svg: str, size: int) -> Image.Image:
    png = resvg_py.svg_to_bytes(svg_string=svg, width=size, height=size)
    return Image.open(io.BytesIO(bytes(png))).convert("RGBA")


def main() -> None:
    svg = (ASSETS / "flexypad.svg").read_text(encoding="utf-8")
    images = [render(svg, size) for size in SIZES]
    largest = images[-1]
    largest.save(ASSETS / "flexypad.png")
    largest.save(
        ASSETS / "flexypad.ico",
        format="ICO",
        sizes=[(size, size) for size in SIZES],
        append_images=images[:-1],
    )


if __name__ == "__main__":
    main()
