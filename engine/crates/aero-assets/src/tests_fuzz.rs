//! Mutation fuzz tests for `AMOD`, `ATEX`, `APCK`, `detect_kind`, and DDS/KTX2 end-to-end.
use crate::amod::CookedModelData;
use crate::pack::{build_pack, Pack};
use crate::sniff::detect_kind;
use crate::stream_tex::{encode_atex, AtexHeader};
use crate::types::{AssetKind, AssetState, LoadedAsset};
use crate::Assets;
use aero_codec::BcFormat;
use std::time::Duration;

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
            let i = self.next() as usize % out.len();
            match self.next() % 3 {
                0 => out[i] ^= 1u8 << (self.next() as u32 & 7),
                1 if out.len() > 2 => out.truncate(i.max(1)),
                _ => out[i] = (self.next() & 0xFF) as u8,
            }
        }
    }
}

#[test]
fn fuzz_asset_containers_and_sniff() {
    let atex = encode_atex(8, 8, Some(BcFormat::Bc7), 1, &[vec![0xAA; 64], vec![0x55; 16]]);
    let apck = build_pack(&[("a.txt", b"hello"), ("b.bin", &[1, 2, 3, 4])]);
    let glb = crate::tests_core::sample_glb();
    let mut amod_seed = b"AMOD".to_vec();
    amod_seed.resize(320, 0);

    let mut rng = Rng(0xA55E_F022_7777_3333);
    let mut buf = Vec::with_capacity(1024);
    for _ in 0..4_000 {
        rng.mutate(&atex, &mut buf);
        let _ = AtexHeader::from_bytes_base(&buf);
        let _ = detect_kind(&buf);
        rng.mutate(&apck, &mut buf);
        let _ = Pack::from_bytes(buf.clone());
        rng.mutate(&glb, &mut buf);
        let _ = detect_kind(&buf);
        rng.mutate(&amod_seed, &mut buf);
        let _ = CookedModelData::from_bytes(buf.clone());
    }
}

#[test]
fn dds_bc7_loads_end_to_end_into_assets() {
    let dir = crate::tests_core::temp_dir("dds_e2e");
    let cache = crate::tests_core::temp_dir("dds_e2e_c");
    let mut dds = vec![0u8; 4 + 124 + 20 + 64 + 16];
    dds[0..4].copy_from_slice(b"DDS ");
    dds[4..8].copy_from_slice(&124u32.to_le_bytes());
    dds[8..12].copy_from_slice(&(0x1 | 0x2 | 0x4 | 0x1000 | 0x20000u32).to_le_bytes());
    dds[12..16].copy_from_slice(&8u32.to_le_bytes());
    dds[16..20].copy_from_slice(&8u32.to_le_bytes());
    dds[28..32].copy_from_slice(&2u32.to_le_bytes());
    dds[76..80].copy_from_slice(&32u32.to_le_bytes());
    dds[80..84].copy_from_slice(&4u32.to_le_bytes());
    dds[84..88].copy_from_slice(b"DX10");
    dds[128..132].copy_from_slice(&99u32.to_le_bytes());
    dds[132..136].copy_from_slice(&3u32.to_le_bytes());
    dds[140..144].copy_from_slice(&1u32.to_le_bytes());
    assert_eq!(detect_kind(&dds).unwrap(), AssetKind::Dds);
    std::fs::write(dir.join("wall.dds"), &dds).unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("wall");
    a.wait_idle(Duration::from_secs(5));
    assert_eq!(a.state(h), Some(&AssetState::Ready));
    match a.asset(h).unwrap() {
        LoadedAsset::Texture(t) => {
            assert_eq!(
                (t.width, t.height, t.format, t.srgb, t.mips.len()),
                (8, 8, Some(BcFormat::Bc7), true, 2)
            );
        }
        other => panic!("expected texture, got {other:?}"),
    }
    assert!(a.file(h).is_some());
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}
