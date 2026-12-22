import sys
from PIL import Image, ImageDraw, ImageFont, ImageFilter
out = sys.argv[1]
S = 432  # 108 dp at xxxhdpi; the launcher shows the middle 72 dp, keep text in ~66 dp
font = ImageFont.truetype("/usr/share/fonts/gsfonts/NimbusMonoPS-Bold.otf", 98)
ink = (34, 30, 28, 255)
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(img)
text = "KbRd"
adv = font.getlength("K")
w = adv * len(text)
x0, y0 = (S - w) / 2, S / 2
# A typewriter's slugs land slightly off: each letter a little up or down.
for ch, dy in zip(text, (-3, 2, -1, 3)):
    d.text((x0, y0 + dy), ch, font=font, fill=ink, anchor="ls" if False else "lm")
    x0 += adv
# Soften the edges a touch, like ink on paper.
img = img.filter(ImageFilter.GaussianBlur(0.8))
img.save(out)
prev = Image.new("RGBA", (S, S), (243, 234, 216, 255))
prev.alpha_composite(img)
mask = Image.new("L", (S, S), 0)
ImageDraw.Draw(mask).ellipse((S*18/108, S*18/108, S*90/108, S*90/108), fill=255)
circ = Image.new("RGBA", (S, S), (0, 0, 0, 0)); circ.paste(prev, mask=mask)
side = Image.new("RGBA", (S*2+20, S), (255, 255, 255, 255)); side.paste(prev, (0, 0)); side.alpha_composite(circ, (S+20, 0))
side.save(sys.argv[2])
