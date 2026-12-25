//! Tests for `EXT_meshopt_compression`, `EXT_mesh_gpu_instancing`, PBR extensions, and fuzzing.
use crate::gltf::load_gltf;
use crate::meshopt::{decode_meshopt, MeshoptFilter, MeshoptMode};
use crate::obj::load_obj;
use crate::types::ModelError;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn mutate(&mut self, seed: &[u8], out: &mut Vec<u8>) {
        out.clear();
        out.extend_from_slice(seed);
        if out.is_empty() {
            return;
        }
        for _ in 0..(1 + self.next() as usize % 5) {
            let m = self.next() % 3;
            let i = self.next() as usize % out.len();
            if m == 0 {
                out[i] ^= 1u8 << (self.next() as u32 & 7);
            } else if m == 1 && out.len() > 2 {
                out.truncate(i.max(1));
            } else {
                out[i] = (self.next() & 0xFF) as u8;
            }
        }
    }
}

fn zigzag8(v: u8) -> u8 {
    let s = v as i8;
    ((s << 1) ^ (s >> 7)) as u8
}

#[test]
fn meshopt_vertex_and_index_seq_decode() {
    let mut encoded = vec![0xA0u8];
    for _k in 0..4 {
        encoded.push(0x01);
        let d = zigzag8(1);
        encoded.push((d << 6) | (d << 4) | (d << 2) | d);
    }
    encoded.extend_from_slice(&[0u8; 4]);
    let got = decode_meshopt(&encoded, 4, 4, MeshoptMode::Attributes, MeshoptFilter::None).unwrap();
    assert_eq!(got, vec![1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4]);

    let seq = vec![0xD1u8, 0, 4, 4, 4];
    let idx = decode_meshopt(&seq, 4, 2, MeshoptMode::Indices, MeshoptFilter::None).unwrap();
    assert_eq!(idx, [0u16, 1, 2, 3].iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>());
}

#[test]
fn gltf_pbr_extensions_quantization_and_instancing() {
    let mut bin = Vec::new();
    for [x, y, z] in [[0i16, 0, 0], [16384, 0, 0], [0, 16384, 0]] {
        bin.extend_from_slice(&x.to_le_bytes());
        bin.extend_from_slice(&y.to_le_bytes());
        bin.extend_from_slice(&z.to_le_bytes());
        bin.extend_from_slice(&[0, 0]);
    }
    let inst_off = bin.len();
    for [x, y, z] in [[1.0f32, 2.0, 3.0], [4.0, 5.0, 6.0]] {
        bin.extend_from_slice(&x.to_le_bytes());
        bin.extend_from_slice(&y.to_le_bytes());
        bin.extend_from_slice(&z.to_le_bytes());
    }
    let json = format!(
        r#"{{
          "asset":{{"version":"2.0"}},
          "extensionsUsed":["KHR_mesh_quantization","EXT_mesh_gpu_instancing","KHR_materials_ior","KHR_materials_specular","KHR_materials_sheen","KHR_materials_volume"],
          "buffers":[{{"byteLength":{}}}],
          "bufferViews":[
            {{"buffer":0,"byteOffset":0,"byteLength":{inst_off},"byteStride":8}},
            {{"buffer":0,"byteOffset":{inst_off},"byteLength":24}}
          ],
          "accessors":[
            {{"bufferView":0,"componentType":5122,"normalized":true,"count":3,"type":"VEC3"}},
            {{"bufferView":1,"componentType":5126,"count":2,"type":"VEC3"}}
          ],
          "materials":[{{
            "name":"fancy",
            "extensions":{{
              "KHR_materials_ior":{{"ior":1.33}},
              "KHR_materials_specular":{{"specularFactor":0.5,"specularColorFactor":[0.8,0.9,1.0]}},
              "KHR_materials_sheen":{{"sheenColorFactor":[0.2,0.3,0.4],"sheenRoughnessFactor":0.6}},
              "KHR_materials_volume":{{"thicknessFactor":0.25,"attenuationColor":[0.5,0.6,0.7]}}
            }}
          }}],
          "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"material":0}}]}}],
          "nodes":[{{"mesh":0,"extensions":{{"EXT_mesh_gpu_instancing":{{"attributes":{{"TRANSLATION":1}}}}}}}}]
        }}"#,
        bin.len()
    );
    let mut jbytes = json.into_bytes();
    while jbytes.len() % 4 != 0 {
        jbytes.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + jbytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(jbytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    glb.extend_from_slice(&jbytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);

    let m = load_gltf(&glb, &mut |_| Err(ModelError::new("none"))).unwrap();
    let mat = &m.materials[0];
    assert!((mat.ior - 1.33).abs() < 1e-4);
    assert!((mat.specular_factor - 0.5).abs() < 1e-4);
    assert!((mat.sheen_roughness - 0.6).abs() < 1e-4);
    assert!((mat.volume_thickness - 0.25).abs() < 1e-4);
    assert_eq!(m.nodes[0].instances.len(), 2);
    assert!((m.nodes[0].instances[1].position.x - 4.0).abs() < 1e-4);
    assert!((m.meshes[0].primitives[0].mesh.positions[1].x - 0.5).abs() < 1e-3);
}

#[test]
fn fuzz_gltf_glb_and_obj_no_panics() {
    let gltf_seed = br#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":12,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAA"}],"bufferViews":[{"buffer":0,"byteLength":12}],"accessors":[{"bufferView":0,"componentType":5126,"count":1,"type":"VEC3"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]}"#;
    let obj_seed = b"mtllib a.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvn 0 0 1\nf 1/1/1 2/1/1 3/1/1\n";
    let mut rng = Rng(0x30DE_F022_9999_0001);
    let mut buf = Vec::with_capacity(512);
    for _ in 0..4_000 {
        rng.mutate(gltf_seed, &mut buf);
        let _ = load_gltf(&buf, &mut |_| Err(ModelError::new("no ext")));
        rng.mutate(obj_seed, &mut buf);
        if let Ok(s) = std::str::from_utf8(&buf) {
            let _ = load_obj(s, &mut |_| Err(ModelError::new("no mtl")));
        }
    }
    let mseed = [0xA0u8, 0x01, 0xAA, 0x01, 0xAA, 0x01, 0xAA, 0x01, 0xAA, 0, 0, 0, 0];
    for _ in 0..4_000 {
        rng.mutate(&mseed, &mut buf);
        let _ = decode_meshopt(&buf, 4, 4, MeshoptMode::Attributes, MeshoptFilter::None);
        let _ = decode_meshopt(&buf, 6, 2, MeshoptMode::Triangles, MeshoptFilter::None);
        let _ = decode_meshopt(&buf, 4, 2, MeshoptMode::Indices, MeshoptFilter::None);
    }
}
