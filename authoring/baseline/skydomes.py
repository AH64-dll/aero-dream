"""Bounded studio environment resources, authored with physical cloud volume or original environment.
All refractive, reflective, background and Explore views use the same directional image on unit 8; independent from diffuse turf.
"""
from pathlib import Path
import sys
root=Path(sys.argv[1])/'source'
def sub(name,old,new,num=1):
 f=root/name;s=f.read_text();assert s.count(old)==num,(name,old,s.count(old));f.write_text(s.replace(old,new))
res='rattle-port/resources/src/lib.rt';src='rattle-port/renderer/src/lib.rt';world='rattle-port/renderer/src/world_gpu.rt';sc='rattle-port/scene/src/document.rt'
old='"fixtures/content/cooked/sky-hemisphere.rgb","fixtures/content/cooked/turf-detail.rgb"'
sub(res,old,'"fixtures/content/cooked/cumulus-field.rgb",'+old,2)
sub(src,'struct Sources{spectra:','struct Sources{cumulus:Vec<u8>,spectra:')
sub(src,'Ok(Self{spectra:root.read','Ok(Self{cumulus:root.read("fixtures/content/cooked/cumulus-field.rgb").map_err(|e|format!("volume sky: {e:?}"))?,spectra:root.read')
sub(src,'surface_map:Option<[Texture;2]>','surface_map:Option<(u8,[Texture;2])>')
sub(src,'ocean:bool,sky_yaw:Option<f32>','ocean:bool,sky_family:u8,sky_yaw:Option<f32>')
sub(src,'ocean:false,sky_yaw:None','ocean:false,sky_family:0,sky_yaw:None')
sub(src,'    pub fn set_sky_panorama_yaw','    pub fn set_sky_family(&mut self,kind:u8)->Result<(),String>{if kind>1{return Err("unknown authored sky".into())}self.sky_family=kind;self.last_frame=None;Ok(())}\n    pub fn set_sky_panorama_yaw')
sub(src,'if d.surface_map.is_none(){d.surface_map=Some(world_gpu::pinned_surface_maps(&self.src.surfaces)?);}', 'if !d.surface_map.as_ref().is_some_and(|(k,_)|*k==self.sky_family){let hemi=if self.sky_family==1{self.src.cumulus.as_slice()}else{self.src.surfaces[0].as_slice()};d.surface_map=Some((self.sky_family,world_gpu::pinned_surface_maps([hemi,&self.src.surfaces[1]])?));}')
sub(src,'if let Some(textures)=&d.surface_map','if let Some((_,textures))=&d.surface_map')
sub(world,'fn pinned_surface_maps(raw:&[Vec<u8>;2])','fn pinned_surface_maps(raw:[&[u8];2])')
sub(sc,'pub struct AuthoredAir{','pub struct AuthoredAir{pub sky_family:u8,')
sub(sc,'"ocean_horizon","sky_panorama_yaw",','"ocean_horizon","sky_family","sky_panorama_yaw",')
sub(sc,'Ok(Self{scatter_cell,air_scatter,','Ok(Self{sky_family:match opt(v,"sky_family")?.map(string).transpose()?{None|Some("photographic")=>0,Some("cumulus")=>1,_=>return Err(err("unknown sky_family"))},scatter_cell,air_scatter,')
for q in ['rattle-port/aero_lab/src/io_host.rt','explorer/aero_explore/src/render.rt']:
 sub(q,'g.set_sky_panorama_yaw(air.and_then(|a|a.sky_panorama_yaw));','g.set_sky_family(air.map_or(0,|a|a.sky_family))?;g.set_sky_panorama_yaw(air.and_then(|a|a.sky_panorama_yaw));')
