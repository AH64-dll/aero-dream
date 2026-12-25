"""picture.py same|differ A.png B.png: compares what is shown. Light is traced with noise, so bytes never agree."""
import sys
import numpy as np
from PIL import Image

want, *files = sys.argv[1:]
a, b = (np.asarray(Image.open(f).convert("RGB")).astype(int) for f in files)
# Noise is small and scattered. A thing that moved changes many pixels a lot.
moved = (abs(a - b).max(2) > 32).mean() if a.shape == b.shape else 1.0
is_same = moved < 0.0005
print(f"{moved:.3%} of the pixels differ clearly")
sys.exit(int(is_same != (want == "same")))
