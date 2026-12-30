"""Generate the Murmur app icon: a white square with the black in-app waveform mark.

The geometry is copied from the .brand-mark SVG in ui/index.html (40x40 grid): five
sharp bars, no rounding. Writes app-icon.png (1024) and every PNG/ICO in src-tauri/icons.
Usage: python scripts/make_icon.py
"""
import os

from PIL import Image, ImageDraw

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ICONS = os.path.join(ROOT, "src-tauri", "icons")

BG = (255, 255, 255, 255)
FG = (0, 0, 0, 255)
# (x, y, width, height) in the 40x40 grid from ui/index.html .brand-mark
BARS = [
    (9.0, 15.0, 3.2, 10.0),
    (14.2, 11.0, 3.2, 18.0),
    (19.4, 8.0, 3.2, 24.0),
    (24.6, 11.0, 3.2, 18.0),
    (29.8, 15.0, 3.2, 10.0),
]
SCALE = 64  # 40 grid units -> 2560 px, downsampled to each target size


def render(size: int) -> Image.Image:
    big = 40 * SCALE
    img = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rectangle([0, 0, big - 1, big - 1], fill=BG)
    for x, y, w, h in BARS:
        d.rectangle(
            [round(x * SCALE), round(y * SCALE), round((x + w) * SCALE) - 1, round((y + h) * SCALE) - 1],
            fill=FG,
        )
    return img.resize((size, size), Image.Resampling.LANCZOS)


def main() -> None:
    render(1024).save(os.path.join(ROOT, "app-icon.png"))
    sizes = {
        "32x32.png": 32,
        "64x64.png": 64,
        "128x128.png": 128,
        "128x128@2x.png": 256,
        "icon.png": 512,
        "Square30x30Logo.png": 30,
        "Square44x44Logo.png": 44,
        "Square71x71Logo.png": 71,
        "Square89x89Logo.png": 89,
        "Square107x107Logo.png": 107,
        "Square142x142Logo.png": 142,
        "Square150x150Logo.png": 150,
        "Square284x284Logo.png": 284,
        "Square310x310Logo.png": 310,
        "StoreLogo.png": 50,
    }
    for name, size in sizes.items():
        render(size).save(os.path.join(ICONS, name))
    # multi-resolution Windows .ico: exe resource, installer, taskbar, window and tray
    render(256).save(
        os.path.join(ICONS, "icon.ico"),
        format="ICO",
        sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
    )
    print("wrote app-icon.png and", len(sizes) + 1, "files under src-tauri/icons")


if __name__ == "__main__":
    main()
