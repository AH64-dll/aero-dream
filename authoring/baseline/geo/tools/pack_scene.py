from pathlib import Path
import sys
p=Path(sys.argv[1]);s=p.read_text()
if 'fn packed(' in s:exit()
s=s.replace('MESHES:usize=16','MESHES:usize=64').replace('TOTAL_VERTICES:usize=8192','TOTAL_VERTICES:usize=30000').replace('TOTAL_INDICES:usize=24576','TOTAL_INDICES:usize=120000')
s=s.replace('pub(crate) fn read',r'''// Bounded interleaved XYZ16/normal8/colour8 vertex stream; index stream is U16LE.
fn hx(v:&Value,cap:usize)->Result<Vec<u8>,String>{
 let s=v.text().map_err(|_|"expected hex")?.as_bytes();if s.len()%2!=0||s.len()/2>cap{return Err("invalid packed mesh length".into())}
 let digit=|b:u8|->Result<u8,String>{match b{b'0'..=b'9'=>Ok(b-b'0'),b'a'..=b'f'=>Ok(b-b'a'+10),b'A'..=b'F'=>Ok(b-b'A'+10),_=>Err("invalid packed digit".into())}};
 let mut o=Vec::with_capacity(s.len()/2);for p in s.chunks_exact(2){o.push(digit(p[0])?*16+digit(p[1])?)}Ok(o)
}
fn packed(x:&Value,n:usize,i:usize)->Result<CpuMesh,String>{
 keys(x,&["id","v12","i16"])?;let v=hx(field(x,"v12")?,n.min(8192)*12)?;let ix=hx(field(x,"i16")?,i.min(24576)*2)?;
 if v.len()<36||v.len()%12!=0||ix.is_empty()||ix.len()%6!=0{return Err("invalid packed triangle data".into())}
 let mut m=CpuMesh::default();for b in v.chunks_exact(12){let(mut p,mut nn)=([0.;3],[0.;3]);for j in 0..3{
 let q=i16::from_le_bytes([b[2*j],b[2*j+1]]);if q==i16::MIN{return Err("invalid packed coordinate".into())}p[j]=q as f32/32767.;nn[j]=b[6+j]as i8 as f32/127.;}
 let l=dot(nn,nn);if !(0.95..=1.05).contains(&l){return Err("invalid packed normal".into())}let l=l.sqrt();m.pos.push(p);m.normal.push([nn[0]/l,nn[1]/l,nn[2]/l]);m.color.push([b[9],b[10],b[11],255]);m.uv.push([0.;2]);}
 for b in ix.chunks_exact(2){let i=u16::from_le_bytes([b[0],b[1]])as usize;if i>=m.pos.len(){return Err("packed index out of bounds".into())}m.ix.push(i as u32)}
 for t in m.ix.chunks_exact(3){let(a,b,c)=(m.pos[t[0]as usize],m.pos[t[1]as usize],m.pos[t[2]as usize]);let n=cross(sub(b,a),sub(c,a));if dot(n,n)<=1e-12{return Err("degenerate packed triangle".into())}}
 Ok(m)
}
pub(crate) fn read''')
k='        keys(item,&["id","positions","normals","indices","uvs","colors"])?;';s=s.replace(k,'').replace('        let ps=list(field(item,"positions")?,TOTAL_VERTICES-verts)?;', '''        if opt(item,"v12")?.is_some(){let m=packed(item,TOTAL_VERTICES-verts,TOTAL_INDICES-indices)?;verts+=m.pos.len();indices+=m.ix.len();meshes.push(m);continue;}
'''+k+'\n        let ps=list(field(item,"positions")?,(TOTAL_VERTICES-verts).min(8192))?;').replace('list(field(item,"indices")?,TOTAL_INDICES-indices)?','list(field(item,"indices")?,(TOTAL_INDICES-indices).min(24576))?');p.write_text(s)
