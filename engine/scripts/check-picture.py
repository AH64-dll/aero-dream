#!/usr/bin/env python3
"""Whether a picture of the game that `aero new` makes shows it: python scripts/check-picture.py FILE.png
Blue sky above, bricks in the middle, grey ground below. It needs OpenCV."""
import sys

import cv2

picture = cv2.imread(sys.argv[1])
if picture is None:
    sys.exit(f"FAILED {sys.argv[1]} is no picture")
high, wide = picture.shape[:2]


def colour(x, y):
    """Red, green and blue around a place, given in parts of the picture."""
    x, y = int(x * wide), int(y * high)
    return [round(float(v)) for v in picture[y - 8:y + 8, x - 8:x + 8].mean(axis=(0, 1))[::-1]]


sky, wall, ground = colour(0.2, 0.08), colour(0.5, 0.55), colour(0.5, 0.9)
said = f"{wide}x{high}, sky {sky}, wall {wall}, ground {ground}"
if not (sky[2] > sky[0] + 20 and wall[0] > wall[2] + 20 and max(ground) - min(ground) < 25 and min(ground) > 20):
    sys.exit(f"FAILED this isn't the first game: {said}")
print(f"ok: the first game is there: {said}")
