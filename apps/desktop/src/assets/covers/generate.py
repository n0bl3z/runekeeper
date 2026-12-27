"""Собственные обложки Runekeeper: процедурные пейзажи без сторонних изображений.

Запуск из apps/desktop:
  uv run --with numpy --with pillow --with scipy python src/assets/covers/generate.py
"""
import math
import multiprocessing
import pathlib
import random

import numpy as np
from PIL import Image, ImageDraw
from scipy.ndimage import gaussian_filter, map_coordinates, zoom

W, H = 1400, 560
OUT = pathlib.Path(__file__).parent


def fbm(rng, w=W, h=H, base=4, octaves=6, stretch=2.0):
    total, amp = np.zeros((h, w)), 1.0
    for i in range(octaves):
        n = base * 2**i
        small = rng.random((n + 1, max(2, int(n * w / h / stretch)) + 1))
        big = zoom(small, (h / small.shape[0], w / small.shape[1]), order=3)
        layer = np.zeros((h, w))
        layer[: big.shape[0], : big.shape[1]] = big[:h, :w]
        total += layer * amp
        amp *= 0.5
    return (total - total.min()) / (total.max() - total.min())


def rgb(hexa):
    return np.array([int(hexa[i : i + 2], 16) for i in (0, 2, 4)]) / 255


def mix(img, color, alpha):
    return img * (1 - alpha[..., None]) + color * alpha[..., None]


def rough(mask, rng, amount):
    """Рваный край: силуэты перестают выглядеть чертёжными."""
    dx = (fbm(rng, base=24, octaves=3) - 0.5) * amount
    dy = (fbm(rng, base=24, octaves=3) - 0.5) * amount
    yy, xx = np.mgrid[0:H, 0:W]
    return map_coordinates(mask, [yy + dy, xx + dx], order=1, mode="nearest")


def canvas():
    im = Image.new("L", (W, H), 0)
    return im, ImageDraw.Draw(im)


def ridge(rng, level, height, detail=5):
    n = np.zeros(W)
    for i in range(detail):
        k = 3 * 2**i
        n += np.interp(np.linspace(0, k, W), range(k + 1), rng.random(k + 1)) / 2**i
    n = (n - n.min()) / (n.max() - n.min())
    top = level * H - n * height * H
    return np.clip(np.mgrid[0:H, 0:W][0] - top[None, :], 0, 1)


def castle(r, cx, base, s):
    im, d = canvas()
    d.rectangle([cx - 150 * s, base - 60 * s, cx + 150 * s, H], fill=255)
    for i in range(13):
        x = cx + (i - 6) * 25 * s + r.uniform(-6, 6) * s
        w = r.uniform(8, 17) * s
        h = (190 - abs(i - 6) * 20 + r.uniform(-35, 35)) * s
        d.rectangle([x - w, base - h, x + w, H], fill=255)
        if r.random() < 0.65:
            d.polygon([(x - w * 1.25, base - h), (x, base - h - w * r.uniform(3, 5)), (x + w * 1.25, base - h)], fill=255)
        else:
            for k in range(3):
                d.rectangle([x - w + k * w * 0.8, base - h - 6 * s, x - w + (k * 0.8 + 0.4) * w, base - h], fill=255)
    return np.array(im) / 255


def arches(r, cx, base, s, n=4):
    im, d = canvas()
    x = cx - n * 45 * s
    for i in range(n):
        h = r.uniform(150, 215) * s
        d.rectangle([x, base - h, x + 90 * s, H], fill=255)
        if r.random() < 0.6:
            d.polygon([(x + r.uniform(0, 60) * s, base - h), (x + 90 * s, base - h - 38 * s), (x + 90 * s, base - h)], fill=255)
        top = base - h + 42 * s
        d.pieslice([x + 16 * s, top, x + 74 * s, top + 80 * s], 180, 360, fill=0)
        d.rectangle([x + 16 * s, top + 39 * s, x + 74 * s, H], fill=0)
        x += 90 * s
    return np.array(im) / 255


def figure(cx, base, s):
    im, d = canvas()
    d.polygon([(cx - 13 * s, base - 128 * s), (cx + 13 * s, base - 128 * s), (cx + 34 * s, base - 82 * s), (cx + 46 * s, base + 40 * s), (cx - 48 * s, base + 40 * s), (cx - 34 * s, base - 84 * s)], fill=255)
    d.ellipse([cx - 15 * s, base - 160 * s, cx + 15 * s, base - 120 * s], fill=255)
    d.polygon([(cx - 15 * s, base - 142 * s), (cx, base - 172 * s), (cx + 15 * s, base - 142 * s)], fill=255)
    d.line([(cx + 40 * s, base - 150 * s), (cx + 50 * s, base + 30 * s)], fill=255, width=max(2, int(4 * s)))
    return np.array(im) / 255


def tree(r, cx, base, s):
    """Возвращает (ветви, листва). Крона раскидистая, ствол расщеплён, форма своя."""
    wood, d = canvas()
    leaf, l = canvas()

    def grow(x, y, a, length, width, depth):
        nx, ny = x + math.cos(a) * length, y - math.sin(a) * length
        d.line([(x, y), (nx, ny)], fill=255, width=max(1, int(width)))
        if depth < 4:
            for _ in range(3):
                px, py = nx + r.gauss(0, 30 * s), ny + r.gauss(0, 13 * s)
                q = r.uniform(0.6, 2.1) * s
                l.ellipse([px - q, py - q, px + q, py + q], fill=r.randint(70, 255))
        if depth == 0:
            return
        for _ in range(3 if depth > 5 else 2):
            grow(nx, ny, a + r.uniform(-0.6, 0.6) + (math.pi / 2 - a) * -0.1, length * r.uniform(0.66, 0.93), width * 0.66, depth - 1)

    for off in (-9, 0, 10):
        grow(cx + off * s, base, math.pi / 2 - off * 0.012, 92 * s, 15 * s, 8)
    return np.array(wood) / 255, np.array(leaf) / 255


def scene(name, seed, sky_top, sky_low, fog, ground, glow, gx, gy, motifs, glow_power=0.8):
    rng, r = np.random.default_rng(seed), random.Random(seed)
    yy, xx = np.mgrid[0:H, 0:W]
    img = mix(np.ones((H, W, 3)) * rgb(sky_top), rgb(sky_low), np.clip(yy / (H * 0.72), 0, 1) ** 1.2)
    clouds = fbm(rng, base=3, octaves=7, stretch=2.6)
    img = img * (0.3 + 1.35 * clouds[..., None] ** 1.3)
    dist = np.hypot((xx - gx * W) / 1.35, yy - gy * H)
    img += rgb(glow) * (np.exp(-dist / 150) * 0.55 * glow_power + np.exp(-dist / 420) * 0.32 * glow_power)[..., None] * (0.55 + 0.7 * clouds[..., None])

    layers = 5
    for i in range(layers):
        t = i / (layers - 1)
        color = rgb(fog) * (1 - t) ** 1.4 + rgb(ground) * (1 - (1 - t) ** 1.4)
        near = np.exp(-dist / 380) * (1 - t) * 0.35 * glow_power
        tint = color + rgb(glow) * near[..., None]
        for kind, depth, args in motifs:
            if depth != i:
                continue
            if kind == "tree":
                wood, leaf = tree(r, *args)
                for sigma, k in ((70, 0.42), (18, 0.12), (4, 0.1)):
                    img += rgb(glow) * (gaussian_filter(wood + leaf, sigma) * k * glow_power)[..., None]
                img = mix(img, np.minimum(rgb(glow) * 1.08 + 0.08, 1), np.clip(wood * 0.62 + leaf * 0.5, 0, 1) * (0.55 + 0.45 * fbm(rng, base=6)))
            elif kind == "moon":
                cx, cy, rad = args
                disc = np.clip(rad - np.hypot(xx - cx, yy - cy), 0, 1.5) / 1.5
                img += rgb(glow) * (gaussian_filter(disc, 40) * 0.5)[..., None]
                img = mix(img, rgb(glow) * (0.72 + 0.35 * fbm(rng, base=9)[..., None]), disc * 0.9)
            elif kind == "ember":
                pts, pd = canvas()
                for _ in range(args[0]):
                    x, y, q = r.uniform(0, W), r.uniform(0, H * 0.95), r.uniform(0.6, 2)
                    pd.ellipse([x - q, y - q, x + q, y + q], fill=r.randint(90, 255))
                p = np.array(pts) / 255
                img += rgb(glow) * (p + gaussian_filter(p, 3) * 3)[..., None] * 0.7
            else:
                shape = {"castle": lambda: castle(r, *args), "arches": lambda: arches(r, *args), "figure": lambda: figure(*args)}[kind]()
                shape = np.clip(rough(shape, rng, 5 if kind == "figure" else 13), 0, 1)
                fade = np.clip(1.12 - np.clip((yy - H * 0.45) / (H * 0.6), 0, 1) * (1 - t) * 0.75, 0, 1)
                img = mix(img, tint * (0.72 + 0.4 * fbm(rng, base=20, octaves=4)[..., None]), shape * fade)
        hill = ridge(rng, 0.70 + 0.27 * t, 0.17 - 0.05 * t)
        img = mix(img, tint * (0.66 + 0.6 * fbm(rng, base=10)[..., None]), hill)
        mist = fbm(rng, base=3, octaves=5, stretch=4) ** 2 * np.exp(-(((yy / H) - (0.70 + 0.2 * t)) ** 2) / 0.008)
        img = mix(img, rgb(fog) * 1.25 + rgb(glow) * 0.1, np.clip(mist * 0.75 * (1 - t * 0.6), 0, 1))

    # Мягкое сжатие светов: иначе золото выгорает в лимонный.
    peak = img.max(axis=2, keepdims=True)
    img = np.where(peak > 0.55, img / np.maximum(peak, 1e-6) * (0.55 + 0.4 * np.tanh((peak - 0.55) / 0.7)), img)
    edge = 1 - 0.38 * np.clip(np.hypot((xx / W - 0.5) * 1.5, (yy / H - 0.45) * 1.3), 0, 1) ** 2
    img = img * edge[..., None] + rng.normal(0, 0.011, (H, W, 1))
    Image.fromarray((np.clip(img, 0, 1) * 255).astype("uint8")).save(OUT / f"{name}.webp", quality=80, method=6)


SCENES = [
    ("radiance", 11, "10191c", "3b4a49", "4a5654", "0a0e0f", "d79a45", 0.70, 0.30,
     [("tree", 1, (980, 400, 0.98)), ("arches", 2, (1240, 440, 0.62, 5)), ("castle", 1, (520, 400, 0.5)), ("arches", 3, (610, 500, 1.0, 2))]),
    ("pilgrims", 23, "121b1f", "4a5450", "525a55", "090c0d", "d29a4c", 0.62, 0.25,
     [("tree", 1, (900, 390, 0.85)), ("castle", 2, (1180, 420, 0.6)), ("figure", 4, (520, 520, 1.35)), ("figure", 4, (680, 530, 1.15))]),
    ("citadel", 37, "191c20", "6a5f50", "5d5a53", "0c0d0e", "d8a868", 0.66, 0.42,
     [("castle", 1, (930, 400, 1.15)), ("arches", 3, (330, 500, 1.0, 3))]),
    ("moonlit", 41, "0b1524", "31486a", "3b5272", "070b12", "a9c8ea", 0.72, 0.26,
     [("moon", 0, (1000, 150, 78)), ("castle", 1, (700, 410, 0.85)), ("figure", 4, (430, 520, 1.2)), ("ember", 4, (90,))], 0.6),
    ("ashen", 59, "14191b", "566062", "5b6564", "0b0e0f", "b9c4bd", 0.55, 0.35,
     [("castle", 1, (1040, 420, 0.7)), ("arches", 2, (640, 440, 0.95, 4))], 0.45),
    ("ember", 67, "160f10", "4d2f2b", "4c3532", "0c0909", "b8402a", 0.68, 0.32,
     [("tree", 1, (950, 410, 0.95)), ("arches", 3, (330, 500, 0.8, 3)), ("ember", 4, (240,))], 0.75),
    ("vigil", 71, "120f0c", "4a3a24", "4b3f2c", "0b0906", "f0a945", 0.60, 0.66,
     [("arches", 2, (840, 450, 1.25, 3)), ("figure", 3, (845, 480, 0.8)), ("ember", 4, (170,))], 0.95),
    ("wanderer", 83, "12171b", "57595a", "595c5b", "090b0c", "cfae7c", 0.42, 0.40,
     [("castle", 1, (1010, 410, 0.75)), ("figure", 4, (700, 560, 2.2)), ("ember", 4, (60,))], 0.55),
]

if __name__ == "__main__":
    with multiprocessing.Pool(4) as pool:
        pool.starmap(scene, SCENES)
