"""closer.py OUT.png IN.png X Y [SIZE]: a square part of a picture, four times as large, to see its pixels."""
import sys
from PIL import Image

out, name, x, y, size = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), int((sys.argv + ["160"])[5])
part = Image.open(name).convert("RGB").crop((x, y, x + size, y + size))
part.resize((size * 4, size * 4), Image.NEAREST).save(out)
