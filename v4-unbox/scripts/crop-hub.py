"""Crop the Android hub captures from the upstream README images at full resolution.

Usage: python scripts/crop-hub.py <upstream docs/images dir>
Removes the generic phone hardware so the screen fits the Galaxy frame.
"""
import sys
from pathlib import Path
import numpy as np
from PIL import Image

source = Path(sys.argv[1])
out = Path(__file__).resolve().parents[1] / 'public' / 'assets'
for locale in ('', '-en'):
    im = Image.open(source / f'android-hub{locale}.png').convert('RGB')
    k = im.width / 560  # Offsets were measured on the 560 px capture.
    m = round(11 * k)
    a = np.array(im.crop((m, m, im.width - m, im.height - m)))
    y0, y1, band = round(184 * k), round(207 * k), round(18 * k)
    for y in range(y0 + 1, y1):
        f = (y - y0) / (y1 - y0)
        a[y, :band] = (1 - f) * a[y0, :band] + f * a[y1, :band]
    r = round(38 * k)
    for corner in (a, a[::-1], a[:, ::-1], a[::-1, ::-1]):
        for x in range(r):
            edge = round(r - np.sqrt(r ** 2 - (r - x) ** 2))
            if edge:
                corner[:edge, x] = corner[edge, x]
    Image.fromarray(a).save(out / f'hub-screen{locale}.webp', quality=92, method=6)
    print(locale or 'zh', a.shape[1], 'x', a.shape[0])
