from pathlib import Path
import sys,json
p=Path(sys.argv[1]); presets=[
 ([.98,.017,-.11],[.61,.57,.025]),
 ([.31,.073,.09],[.52,.48,.06]),
 ([.40,.08,.11],[.64,.36,.12]),
 ([.23,.49,.46],[.55,.42,-.025]),
 ([.52,.10,-.06],[.51,.45,.05])]
for i,(sky,lens) in enumerate(presets,1):
 f=p/f'{i:02d}.json'; d=json.loads(f.read_text()); air=d['environment']['atmosphere'];air['sky_response']=sky;air['lens_response']=lens;f.write_text(json.dumps(d,ensure_ascii=False,separators=(',',':')))
