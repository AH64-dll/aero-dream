"""Allow an explicit high, broken fair-weather sky independently from outdoor cumulus and legacy imagery.
Cooked resource is an original deterministic radiative-transfer solve in world coordinates, not the reference's pixels.
"""
import sys
from pathlib import Path
from shutil import copyfile
def apply(base,asset=None):
 base=Path(base)
 r=base/'source/rattle-port' if (base/'source/rattle-port').exists() else base
 def sub(file,old,new,n=1):
  f=r/file;s=f.read_text()
  if s.count(old)!=n:raise ValueError(f'{file}: patch count {s.count(old)} != {n} at {old[:74]}')
  f.write_text(s.replace(old,new))
 f='renderer/src/lib.rt';c='scene/src/document.rt';z='resources/src/lib.rt'
 sub(z,'"fixtures/content/cooked/cumulus-field.rgb",','"fixtures/content/cooked/fair-weather.rgb","fixtures/content/cooked/cumulus-field.rgb",',2)
 sub(f,'struct Sources{cumulus:Vec<u8>,','struct Sources{fair_weather:Vec<u8>,cumulus:Vec<u8>,')
 sub(f,'Ok(Self{cumulus:root.read','Ok(Self{fair_weather:root.read("fixtures/content/cooked/fair-weather.rgb").map_err(|e|format!("fair-weather sky: {e:?}"))?,cumulus:root.read')
 sub(f,'if kind>1{return Err("unknown authored sky"','if kind>2{return Err("unknown authored sky"')
 sub(f,'let hemi=if self.sky_family==1{','let hemi=if self.sky_family==2{self.src.fair_weather.as_slice()}else if self.sky_family==1{')
 sub(c,'Some("cumulus")=>1,_=>return','Some("cumulus")=>1,Some("fair-weather")=>2,_=>return')
 if asset:
  src=Path(asset)
  if src.stat().st_size!=2048*512*3:raise ValueError("unexpected environment asset length")
  copyfile(src,r/'distribution/resources/fixtures/content/cooked/fair-weather.rgb')
if __name__=='__main__':apply(*sys.argv[1:])
