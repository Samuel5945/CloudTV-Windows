"""Generate the NovaPlay app icon (installer/app.ico + docs/novaplay-icon.png).

Usage (from anywhere):
    python tools/make_icon.py

The design is a rounded midnight square with a luminous four-point nova star
and a deep-navy play triangle cut out of its center.
"""

from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
OUT_ICO = ROOT / "installer" / "app.ico"
OUT_PNG = ROOT / "docs" / "novaplay-icon.png"

WORK = 2048


def scaled(points):
    return [(round(x * WORK / 1024), round(y * WORK / 1024)) for x, y in points]


def rounded_mask(size, radius):
    mask = Image.new("L", (size, size), 0)
    draw = ImageDraw.Draw(mask)
    draw.rounded_rectangle((0, 0, size - 1, size - 1), radius=radius, fill=255)
    return mask


def vertical_gradient(top, bottom, size):
    # Indexed by vertical position; used to fill the star mask.
    column = np.linspace(0.0, 1.0, size)[:, None]
    rgb = np.array(top, dtype=np.float32) * (1.0 - column) + np.array(bottom, dtype=np.float32) * column
    rgb = np.repeat(rgb[:, None, :], size, axis=1)
    return Image.fromarray(np.clip(rgb, 0, 255).astype(np.uint8), "RGB")


def main():
    size = WORK
    yy, xx = np.mgrid[0:size, 0:size].astype(np.float32)
    xn = xx / (size - 1)
    yn = yy / (size - 1)

    # Diagonal midnight gradient.
    t = np.clip(0.52 * xn + 0.48 * yn, 0.0, 1.0)[..., None]
    top = np.array([5, 17, 34], dtype=np.float32)
    bottom = np.array([11, 65, 108], dtype=np.float32)
    rgb = top * (1.0 - t) + bottom * t

    # Aurora glow behind the star.
    cx, cy = size * 0.5, size * 0.49
    dist = np.sqrt((xx - cx) ** 2 + (yy - cy) ** 2) / (size * 0.46)
    glow = np.clip(1.0 - dist, 0.0, 1.0) ** 2.2
    rgb += glow[..., None] * np.array([26, 150, 230], dtype=np.float32) * 0.52

    # Very subtle top-left sheen.
    sheen = np.clip(1.0 - np.sqrt(xn**2 + yn**2) / 0.62, 0.0, 1.0) ** 3
    rgb += sheen[..., None] * np.array([48, 96, 140], dtype=np.float32) * 0.32
    base = Image.fromarray(np.clip(rgb, 0, 255).astype(np.uint8), "RGB").convert("RGBA")
    base.putalpha(rounded_mask(size, round(232 * WORK / 1024)))
    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    canvas.alpha_composite(base)

    # Thin orbit ellipse.
    orbit = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    od = ImageDraw.Draw(orbit)
    od.ellipse(
        (round(128 * WORK / 1024), round(385 * WORK / 1024), round(896 * WORK / 1024), round(625 * WORK / 1024)),
        outline=(126, 226, 255, 92),
        width=round(8 * WORK / 1024),
    )
    orbit = orbit.rotate(-18, resample=Image.Resampling.BICUBIC, center=(size / 2, size / 2))
    canvas.alpha_composite(orbit)

    # Four-point nova star.
    star_points = [
        (512, 112),
        (575, 398),
        (918, 500),
        (575, 602),
        (512, 888),
        (449, 602),
        (106, 500),
        (449, 398),
    ]
    star_mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(star_mask).polygon(scaled(star_points), fill=255)
    # Soft outer glow.
    star_glow = star_mask.filter(ImageFilter.GaussianBlur(round(26 * WORK / 1024)))
    glow_layer = Image.new("RGBA", (size, size), (118, 225, 255, 0))
    glow_layer.putalpha(star_glow.point(lambda value: int(value * 0.52)))
    canvas.alpha_composite(glow_layer)

    star_gradient = vertical_gradient((250, 254, 255), (116, 222, 255), size).convert("RGBA")
    star_gradient.putalpha(star_mask)
    canvas.alpha_composite(star_gradient)

    # Deep-navy play triangle cut from the center of the star.
    play_mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(play_mask).polygon(
        scaled([(424, 340), (424, 660), (692, 500)]), fill=255
    )
    # Round the triangle slightly by blur+threshold-free overlay: draw with
    # tiny border of same dark color using ImageFilter on the mask.
    play_mask = play_mask.filter(ImageFilter.GaussianBlur(round(7 * WORK / 1024)))
    play_mask = play_mask.point(lambda value: 255 if value > 110 else 0)
    play_fill = Image.new("RGBA", (size, size), (4, 15, 29, 255))
    play_fill.putalpha(play_mask)
    canvas.alpha_composite(play_fill)

    # A tiny bright spark at the upper-right for a nova feel.
    dot_mask = Image.new("L", (size, size), 0)
    dot_center = (round(788 * WORK / 1024), round(248 * WORK / 1024))
    dot_radius = round(14 * WORK / 1024)
    ImageDraw.Draw(dot_mask).ellipse(
        (dot_center[0] - dot_radius, dot_center[1] - dot_radius,
         dot_center[0] + dot_radius, dot_center[1] + dot_radius),
        fill=255,
    )
    dot_glow = dot_mask.filter(ImageFilter.GaussianBlur(round(12 * WORK / 1024)))
    dot_layer = Image.new("RGBA", (size, size), (189, 244, 255, 0))
    dot_layer.putalpha(dot_glow.point(lambda value: int(value * 0.75)))
    canvas.alpha_composite(dot_layer)
    dot_fill = Image.new("RGBA", (size, size), (230, 251, 255, 255))
    dot_fill.putalpha(dot_mask)
    canvas.alpha_composite(dot_fill)

    icon = canvas.resize((1024, 1024), Image.Resampling.LANCZOS)
    OUT_PNG.parent.mkdir(parents=True, exist_ok=True)
    OUT_ICO.parent.mkdir(parents=True, exist_ok=True)
    icon.resize((512, 512), Image.Resampling.LANCZOS).save(OUT_PNG)
    icon.save(OUT_ICO, format="ICO", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    print(f"wrote {OUT_ICO} ({OUT_ICO.stat().st_size} bytes)")
    print(f"wrote {OUT_PNG} ({OUT_PNG.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
