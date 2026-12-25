#!/usr/bin/env python3
"""Whether two pictures show the same: python scripts/same-picture.py A.png B.png

Light probes read each other while the GPU refreshes them in any order, so two pictures of one scene differ
by a rounding step or two. More than that is a real difference. Exits with 0 if they are the same, else with 1.
"""
import sys
from PIL import Image, ImageChops

MOST = 3

with Image.open(sys.argv[1]) as a, Image.open(sys.argv[2]) as b:
    if a.size != b.size:
        sys.exit(f"{a.size} and {b.size} pixels")
    most = max(high for _, high in ImageChops.difference(a.convert("RGB"), b.convert("RGB")).getextrema())
if most > MOST:
    print(f"{sys.argv[1]} {sys.argv[2]} differ by up to {most} of 255")
    sys.exit(1)
