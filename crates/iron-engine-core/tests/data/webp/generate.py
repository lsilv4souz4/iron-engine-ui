"""Writes the WebP conformance fixtures of tests/webp_decode.rs: each NAME.webp
is encoded by libwebp (through Pillow) and NAME.png is libwebp's own decode of
it (RGBA). Run from the repository root:

    uv run --no-project --with pillow python -I crates/iron-engine-core/tests/data/webp/generate.py

Features Pillow's encoder does not expose (the simple loop filter, sharpness,
several token partitions) are made by rewriting the VP8 headers of encoded
files with transcode.py, which keeps every coded decision.
"""
import io, math, os, sys
from PIL import Image

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from transcode import rewrite_file

out = os.path.dirname(os.path.abspath(__file__))
os.makedirs(out, exist_ok=True)

def picture(w, h, alpha):
    img = Image.new("RGBA", (w, h))
    px = img.load()
    for y in range(h):
        for x in range(w):
            r = int(255 * x / max(1, w - 1))
            g = int(255 * y / max(1, h - 1))
            b = int(127.5 + 127.5 * math.sin(x * 0.7) * math.cos(y * 0.45))
            dx, dy = x - w * 0.6, y - h * 0.45
            if dx * dx + dy * dy < (min(w, h) * 0.3) ** 2:
                r, g, b = 250, 220, 30
            a = 255
            if alpha:
                a = int(255 * (0.5 + 0.5 * math.cos((x + 2 * y) * 0.21)))
                if x < w // 5:
                    a = 0
                elif x < w // 4:
                    a = 255
            px[x, y] = (r, g, b, a)
    return img

def few_colors(w, h, n):
    img = Image.new("RGBA", (w, h))
    px = img.load()
    pal = [((i * 67) % 256, (i * 151) % 256, (i * 29 + 40) % 256, 255 if i % 3 else 128) for i in range(n)]
    for y in range(h):
        for x in range(w):
            px[x, y] = pal[((x // 3) + (y // 2) * 5) % n]
    return img

def write(name, img, **kw):
    buf = io.BytesIO()
    img.save(buf, "WEBP", **kw)
    emit(name, buf.getvalue())

def emit(name, data):
    with open(os.path.join(out, name + ".webp"), "wb") as f:
        f.write(data)
    ref = Image.open(io.BytesIO(data))
    ref.load()
    ref.convert("RGBA").save(os.path.join(out, name + ".png"), optimize=True)
    print(name, len(data), ref.mode, ref.size)

base = picture(37, 29, False)
alpha = picture(37, 29, True)
big = picture(130, 67, True)
# Lossless: every transform shows up across methods/content.
write("lossless_rgb", base.convert("RGB"), lossless=True, method=4)
write("lossless_rgba", alpha, lossless=True, method=6, exact=True)
write("lossless_m0", alpha, lossless=True, method=0, quality=0)
write("lossless_big", big, lossless=True, method=5, quality=100)
write("lossless_palette2", few_colors(23, 17, 2), lossless=True)
write("lossless_palette4", few_colors(23, 17, 4), lossless=True)
write("lossless_palette11", few_colors(31, 9, 11), lossless=True)
write("lossless_palette200", few_colors(41, 33, 200), lossless=True)
write("lossless_1x1", alpha.crop((5, 5, 6, 6)), lossless=True)
write("lossless_tall", alpha.crop((10, 0, 13, 29)), lossless=True)
# Lossy, opaque (simple file format: RIFF + VP8).
for q in (5, 30, 75, 95, 100):
    write(f"lossy_q{q}", base.convert("RGB"), quality=q, method=4)
write("lossy_big", big.convert("RGB"), quality=60, method=6)
write("lossy_1x1", base.crop((3, 3, 4, 4)).convert("RGB"), quality=80)
write("lossy_odd", base.crop((0, 0, 17, 3)).convert("RGB"), quality=80)
# Lossy with alpha (VP8X + ALPH + VP8): lossless-compressed and quantized alpha.
write("lossy_alpha", alpha, quality=70, alpha_quality=100)
write("lossy_alpha_q20", alpha, quality=40, alpha_quality=20, method=6)
write("lossy_alpha_big", big, quality=50, alpha_quality=60, method=3)
write("lossy_alpha_m0", alpha, quality=80, method=0, alpha_quality=100)
# Animated: the decoder returns the first frame.
frames = [alpha, picture(37, 29, False).convert("RGBA")]
buf = io.BytesIO()
frames[0].save(buf, "WEBP", save_all=True, append_images=frames[1:], duration=100, loop=0, lossless=True)
data = buf.getvalue()
open(os.path.join(out, "animated.webp"), "wb").write(data)
ref = Image.open(io.BytesIO(data)); ref.seek(0); ref.load()
ref.convert("RGBA").save(os.path.join(out, "animated.png"), optimize=True)
print("animated", len(data), getattr(ref, "n_frames", 1))
# Header rewrites of encoded files (decoded by libwebp for the reference).
def rewrite(name, source, **kw):
    with open(os.path.join(out, source + ".webp"), "rb") as f:
        emit(name, rewrite_file(f.read(), **kw))

rewrite("lossy_simple_filter", "lossy_big", simple=1, level=40, sharp=0)
rewrite("lossy_simple_sharp", "lossy_big", simple=1, level=63, sharp=5)
rewrite("lossy_normal_sharp", "lossy_alpha_big", simple=0, level=50, sharp=3)
rewrite("lossy_partitions4", "lossy_q30", log2parts=2)
rewrite("lossy_partitions8_simple", "lossy_alpha_big", log2parts=3, simple=1, level=20, sharp=7)
