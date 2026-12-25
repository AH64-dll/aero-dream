"""Rebuild authored cast from exact CC0 hero freeze plus the previous editable game scenes.
No reference frames/audio are accessed. Outputs in separate dir, never touches existing B16 inputs."""
from pathlib import Path
import json,subprocess,sys
if len(sys.argv)!=4:raise SystemExit("python author.py HERO_FOLDER B16_SCENES OUTPUT")
_,h,b,o=sys.argv;here=Path(__file__).resolve().parent;o=Path(o);o.mkdir(parents=True,exist_ok=True)
subprocess.run([sys.executable,str(here/'actorcoat.py'),h,b,str(o)],check=True)
with __import__('tempfile').TemporaryDirectory() as tmp:
 subprocess.run([sys.executable,str(here/'marine.py'),h,b,tmp],check=True)
 subprocess.run([sys.executable,str(here/'run_swimfit.py'),str(Path(tmp)/'03.json'),str(o/'03.json'),h],check=True)
