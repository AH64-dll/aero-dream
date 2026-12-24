"""A separately authored planar, coated porcelain above a water feature; no previous finish is changed."""
from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists() else p
 m=r/'presentation/src/lib.rt'; w=r/'renderer/src/world_gpu.rt'
 replace(m,'WindBlades,CoatedMirror,SilverGlass}','WindBlades,CoatedMirror,SilverGlass,WetPorcelain}')
 replace(r/'scene/src/document.rt','"pearlescent"=>Material::Pearl,','"pearlescent"=>Material::Pearl,"wet-porcelain"=>Material::WetPorcelain,')
 replace(w,'Material::CoatedMirror=>13,','Material::WetPorcelain=>15,Material::CoatedMirror=>13,')
 # Substrate and actual dry-side optics, not a water or transparent object. Non-planar
 # parts retain physically rendered diffuse light, not a reflected screen image.
 replace(w,'(surfaceKind==1||surfaceKind==10) && col.a>=1.','(surfaceKind==1||surfaceKind==10||surfaceKind==15) && col.a>=1.')
 replace(w,'coatingOn!=0 && (surfaceKind==1||surfaceKind==2||surfaceKind==10)','coatingOn!=0 && (surfaceKind==1||surfaceKind==2||surfaceKind==10||surfaceKind==15)')
 replace(w,'if(surfaceKind==10 && dayOn!=0){','if((surfaceKind==10||surfaceKind==15) && dayOn!=0){\n vec3 uncoated=result;')
 replace(w,'if(stripCount>0)result+=.56*stripLighting(pos,V,N,vec3(.72,.82,1.),coatR,.28);','if(stripCount>0)result+=.56*stripLighting(pos,V,N,vec3(.72,.82,1.),coatR,.28);\n if(surfaceKind==15)result=mix(uncoated,result,.55);')
 replace(w,'float reflectance=clamp(coatAmount*nearPlane*(.14+.50*metallic+.42*fr)*(1.-.35*roughness),0.,.91);','''float reflectance=clamp(coatAmount*nearPlane*(.14+.50*metallic+.42*fr)*(1.-.35*roughness),0.,.91);
 if(surfaceKind==15){
   // A clear lacquer over a porous porcelain substrate. Capture geometry, not an
   // artist-painted broad band. Grazing rays retain more of the reflected room.
   float v=1.-clamp(dot(V,N),0.,1.);
   float coverage=clamp(coatAmount*nearPlane,0.,1.);
   float fresnel=.055+.945*pow(v,3.15);
   float roughFall=1.-.49*roughness;
   reflectance=clamp(coverage*(.18+.64*fresnel)*roughFall,0.,.88);
   // The thin wet layer reduces diffuse substrate scattering before this reflection.
   // Wavelength dependence of the glaze is restrained and configurable via true tint.
   encoded*=mix(vec3(1.),vec3(.94,.96,.99),coverage*(.48+.52*v));
 }''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
