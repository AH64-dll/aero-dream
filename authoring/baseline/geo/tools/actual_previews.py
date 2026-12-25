import pathlib,sys,json,subprocess,os,tempfile,io
from PIL import Image
b=pathlib.Path(sys.argv[1]).resolve(); sc=pathlib.Path(sys.argv[2]);dest=pathlib.Path(sys.argv[3]);dest.mkdir(exist_ok=True,parents=True);cat=pathlib.Path(sys.argv[4]).resolve()
e=dict(os.environ,LIBGL_ALWAYS_SOFTWARE='1',AERO_EGL='surfaceless',AERO_SQUARE_STUDIO='1')
for i,p in enumerate(sorted(sc.glob('*.json'))):
 if len(sys.argv)>5 and not p.name.startswith(sys.argv[5]):continue
 with tempfile.TemporaryDirectory()as tmp:
  msg=dict(op='preview',base=1,tick=77,reduced=False,document=json.loads(p.read_text()))
  r=subprocess.run([str(b),'--scene',tmp,'--catalog',str(cat)],input=json.dumps(msg,separators=(',',':'))+'\n',text=True,capture_output=True,env=e)
  try:x=json.loads(r.stdout);assert x['ok'],x;z=bytes.fromhex(x['result']['ppm_hex'])
  except Exception as exc:print(p.name,str(exc)[:350],r.stderr[:300]);continue
  im=Image.open(io.BytesIO(z));im.save(dest/(p.stem+'.jpg'),quality=95);print(p.name,im.size)
