"""sheet.py OUT.png IN.png..: puts pictures side by side, three in a row."""
import sys
from PIL import Image

out, *files = sys.argv[1:]
all_ = [Image.open(f).convert("RGB") for f in files]
w, h = all_[0].size
wide = min(3, len(all_))
sheet = Image.new("RGB", (w * wide, h * -(-len(all_) // wide)))
for i, picture in enumerate(all_):
    sheet.paste(picture.resize((w, h)), (i % wide * w, i // wide * h))
sheet.save(out)
