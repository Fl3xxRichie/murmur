"""Generate the Murmur app icon (1024x1024 RGBA PNG, drawn at 2x and downscaled)."""
from PIL import Image, ImageDraw, ImageFilter

S = 2048  # supersampled canvas
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(img)

# rounded square base
pad = 96
radius = 400
base = Image.new("RGBA", (S, S), (0, 0, 0, 0))
bd = ImageDraw.Draw(base)
# vertical gradient dark panel
top = (20, 22, 30)
bot = (8, 9, 13)
grad = Image.new("RGB", (1, S))
for y in range(S):
    t = y / (S - 1)
    grad.putpixel((0, y), tuple(int(top[i] * (1 - t) + bot[i] * t) for i in range(3)))
grad = grad.resize((S, S))
mask = Image.new("L", (S, S), 0)
ImageDraw.Draw(mask).rounded_rectangle([pad, pad, S - pad, S - pad], radius=radius, fill=255)
base.paste(grad, (0, 0), mask)
img.alpha_composite(base)
d = ImageDraw.Draw(img)

# inner hairline border
d.rounded_rectangle([pad + 6, pad + 6, S - pad - 6, S - pad - 6], radius=radius - 6, outline=(255, 255, 255, 26), width=6)

# waveform bars (7 bars) with violet -> teal vertical gradient
bar_w = 96
gap = 54
heights = [250, 470, 760, 1000, 760, 470, 250]
total_w = len(heights) * bar_w + (len(heights) - 1) * gap
x0 = (S - total_w) // 2
cy = S // 2

bar_mask = Image.new("L", (S, S), 0)
bm = ImageDraw.Draw(bar_mask)
for i, h in enumerate(heights):
    x = x0 + i * (bar_w + gap)
    y = cy - h // 2
    bm.rounded_rectangle([x, y, x + bar_w, y + h], radius=bar_w // 2, fill=255)

# gradient violet top -> teal bottom across the bar region
g2 = Image.new("RGB", (1, S))
c1 = (150, 136, 255)
c2 = (56, 232, 200)
for y in range(S):
    t = y / (S - 1)
    g2.putpixel((0, y), tuple(int(c1[i] * (1 - t) + c2[i] * t) for i in range(3)))
g2 = g2.resize((S, S))

# glow under the bars
glow_mask = bar_mask.filter(ImageFilter.GaussianBlur(70))
glow = Image.new("RGBA", (S, S), (120, 110, 255, 0))
glow.putalpha(glow_mask.point(lambda v: int(v * 0.35)))
img.alpha_composite(glow)

bars = g2.resize((S, S))
bars_rgba = Image.merge("RGBA", (*bars.split(), bar_mask))
img.alpha_composite(bars_rgba)

img = img.resize((1024, 1024), Image.Resampling.LANCZOS)
img.save("app-icon.png")
print("wrote app-icon.png")
