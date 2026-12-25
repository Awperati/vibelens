"""Makes every picture of the logo from the two drawings below.

    python3 assets/logo/draw.py

Needs Pillow, and resvg (https://github.com/linebender/resvg) on the PATH or in RESVG.
"""

import io
import os
import subprocess
from pathlib import Path

from PIL import Image

HERE = Path(__file__).parent
FONTS = HERE.parent / "fonts"
TILE = "M256 0C452 0 512 60 512 256S452 512 256 512 0 452 0 256 60 0 256 0Z"

DEFS = """
  <defs>
    <linearGradient id="tile" x1="0" y1="0" x2=".7" y2="1"><stop offset="0" stop-color="#6F8CFF"/><stop offset="1" stop-color="#3350D8"/></linearGradient>
    <radialGradient id="glass" cx=".35" cy=".25" r=".95"><stop offset="0" stop-color="#7389D6"/><stop offset=".55" stop-color="#354AA4"/><stop offset="1" stop-color="#1D2660"/></radialGradient>
    <linearGradient id="ring" x1="0" y1="0" x2=".8" y2="1"><stop offset="0" stop-color="#FFF"/><stop offset="1" stop-color="#C3D0FF"/></linearGradient>
    <linearGradient id="code" gradientUnits="userSpaceOnUse" x1="0" y1="154" x2="0" y2="298"><stop offset="0" stop-color="#5CFF8F"/><stop offset="1" stop-color="#1FE36A"/></linearGradient>
    <linearGradient id="grip" gradientUnits="userSpaceOnUse" x1="340" y1="340" x2="420" y2="420"><stop offset="0" stop-color="#22252E"/><stop offset="1" stop-color="#000"/></linearGradient>
  </defs>"""

# Code goes in on the left and comes out as sentences, seen through a magnifying glass.
MARK = """
  <path d="M326 326L404 404" fill="none" stroke="url(#grip)" stroke-width="50" stroke-linecap="round"/>
  <circle cx="226" cy="226" r="142" fill="url(#glass)" stroke="url(#ring)" stroke-width="34"/>
  <path d="M124 189A108 108 0 0 1 189 124" fill="none" stroke="#FFF" stroke-opacity=".55" stroke-width="12" stroke-linecap="round"/>
  <path d="M199 154C171 154 178 179 178 197C178 213 172 221 158 226C172 231 178 239 178 255C178 273 171 298 199 298" fill="none" stroke="url(#code)" stroke-width="26" stroke-linecap="round" stroke-linejoin="round"/>
  <path d="M235 181H280M235 226H298M235 271H268" fill="none" stroke="#FFF" stroke-width="26" stroke-linecap="round"/>"""

# Fewer and thicker parts for sizes where the full drawing would blur.
SMALL = """
  <path d="M330 330L424 424" fill="none" stroke="url(#grip)" stroke-width="72" stroke-linecap="round"/>
  <circle cx="216" cy="216" r="160" fill="url(#glass)" stroke="#FFF" stroke-width="40"/>
  <path d="M196 138C158 138 166 170 166 190C166 206 160 212 146 216C160 220 166 226 166 242C166 262 158 294 196 294" fill="none" stroke="#1FE36A" stroke-width="40" stroke-linecap="round" stroke-linejoin="round"/>
  <path d="M248 178H292M248 254H280" fill="none" stroke="#FFF" stroke-width="40" stroke-linecap="round"/>"""


def svg(body, box="0 0 512 512"):
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{box}">{DEFS}{body}\n</svg>\n'


def icon(mark):
    return svg(f'\n  <path d="{TILE}" fill="url(#tile)"/>{mark}')


def render(drawing, width):
    done = subprocess.run(
        [os.environ.get("RESVG", "resvg"), "-w", str(width), "--use-fonts-dir", FONTS, "-", "-c"],
        input=drawing.encode(), stdout=subprocess.PIPE, check=True,
    )
    return Image.open(io.BytesIO(done.stdout)).convert("RGBA")


def wide(ink, name):
    """The icon and the name side by side, for the top of a page."""
    body = (
        f'\n  <g transform="translate(40 40) scale(.859)"><path d="{TILE}" fill="url(#tile)"/>{MARK}</g>'
        f'\n  <text x="540" y="372" font-family="Noto Sans" font-weight="600" font-size="340" letter-spacing="-6" fill="{ink}">VibeLens</text>'
    )
    im = render(svg(body, "0 0 2300 520"), 1150)
    im.crop((0, 0, im.getbbox()[2] + 20, im.height)).save(HERE / name, optimize=True)


def windows():
    """Small sizes get the small drawing."""
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    pictures = [render(icon(SMALL if s <= 40 else MARK), s * 4).resize((s, s), Image.LANCZOS) for s in sizes]
    pictures[-1].save(HERE / "vibelens.ico", sizes=[(s, s) for s in sizes], append_images=pictures[:-1])


if __name__ == "__main__":
    (HERE / "vibelens.svg").write_text(icon(MARK))
    (HERE / "vibelens-small.svg").write_text(icon(SMALL))
    for size in (256, 512):
        render(icon(MARK), size * 2).resize((size, size), Image.LANCZOS).save(HERE / f"vibelens-{size}.png", optimize=True)
    wide("#191D29", "vibelens-wide.png")
    wide("#E8EAF1", "vibelens-wide-dark.png")
    windows()
