//! DDS/KTX2 container tests and long deterministic mutation fuzzing for every codec parser.
use crate::*;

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
        let ops = 1 + (self.next() as usize % 6);
        for _ in 0..ops {
            match self.next() % 5 {
                0 if !out.is_empty() => {
                    let i = self.next() as usize % out.len();
                    out[i] ^= 1u8 << (self.next() as u32 & 7);
                }
                1 if !out.is_empty() => {
                    let i = self.next() as usize % out.len();
                    out[i] = match self.next() % 5 {
                        0 => 0x00,
                        1 => 0xFF,
                        2 => 0x7F,
                        3 => 0x80,
                        _ => (self.next() & 0xFF) as u8,
                    };
                }
                2 if out.len() > 2 => {
                    let len = self.next() as usize % out.len();
                    out.truncate(len);
                }
                3 if !out.is_empty() => {
                    let i = self.next() as usize % out.len();
                    let v = (self.next() & 0xFF) as u8;
                    out.insert(i, v);
                }
                _ if out.len() >= 4 => {
                    let i = self.next() as usize % (out.len() - 3);
                    let w = match self.next() % 4 {
                        0 => 0u32,
                        1 => u32::MAX,
                        2 => 0x1000_0000,
                        _ => self.next() as u32,
                    };
                    out[i..i + 4].copy_from_slice(&w.to_le_bytes());
                }
                _ => {}
            }
        }
    }
}

fn make_dds_dx10(w: u32, h: u32, dxgi: u32, mips: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0u8; 4 + 124 + 20];
    b[0..4].copy_from_slice(b"DDS ");
    b[4..8].copy_from_slice(&124u32.to_le_bytes());
    b[8..12].copy_from_slice(&(0x1 | 0x2 | 0x4 | 0x1000 | 0x20000u32).to_le_bytes());
    b[12..16].copy_from_slice(&h.to_le_bytes());
    b[16..20].copy_from_slice(&w.to_le_bytes());
    b[28..32].copy_from_slice(&(mips.len() as u32).to_le_bytes());
    b[76..80].copy_from_slice(&32u32.to_le_bytes());
    b[80..84].copy_from_slice(&4u32.to_le_bytes());
    b[84..88].copy_from_slice(b"DX10");
    b[128..132].copy_from_slice(&dxgi.to_le_bytes());
    b[132..136].copy_from_slice(&3u32.to_le_bytes());
    b[140..144].copy_from_slice(&1u32.to_le_bytes());
    for m in mips {
        b.extend_from_slice(m);
    }
    b
}

fn make_ktx2(w: u32, h: u32, vk: u32, supercomp: u32, mips: &[Vec<u8>]) -> Vec<u8> {
    let magic = [0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A];
    let mut b = vec![0u8; 80 + mips.len() * 24];
    b[0..12].copy_from_slice(&magic);
    b[12..16].copy_from_slice(&vk.to_le_bytes());
    b[20..24].copy_from_slice(&w.to_le_bytes());
    b[24..28].copy_from_slice(&h.to_le_bytes());
    b[28..32].copy_from_slice(&0u32.to_le_bytes());
    b[32..36].copy_from_slice(&0u32.to_le_bytes());
    b[36..40].copy_from_slice(&1u32.to_le_bytes());
    b[40..44].copy_from_slice(&(mips.len() as u32).to_le_bytes());
    b[44..48].copy_from_slice(&supercomp.to_le_bytes());
    let mut off = b.len() as u64;
    for (i, m) in mips.iter().enumerate() {
        let eo = 80 + i * 24;
        let len = m.len() as u64;
        b[eo..eo + 8].copy_from_slice(&off.to_le_bytes());
        b[eo + 8..eo + 16].copy_from_slice(&len.to_le_bytes());
        b[eo + 16..eo + 24].copy_from_slice(&len.to_le_bytes());
        b.extend_from_slice(m);
        off += len;
    }
    b
}

#[test]
fn dds_and_ktx2_bc_roundtrip_and_errors() {
    let m0 = vec![0xAAu8; 64];
    let m1 = vec![0x55u8; 16];
    let dds = make_dds_dx10(8, 8, 99, &[m0.clone(), m1.clone()]);
    let tex = decode_dds(&dds, 1024 * 1024).unwrap();
    assert_eq!((tex.width, tex.height, tex.format, tex.srgb), (8, 8, Some(BcFormat::Bc7), true));
    assert_eq!(tex.mips.len(), 2);
    assert_eq!(tex.mips[0], m0);
    assert_eq!(tex.mips[1], m1);
    assert!(decode_dds(&dds[..dds.len() - 1], 1024 * 1024).is_err());

    let ktx = make_ktx2(8, 8, 146, 0, &[m0.clone(), m1.clone()]);
    let kt = decode_ktx2(&ktx, 1024 * 1024).unwrap();
    assert_eq!((kt.width, kt.height, kt.format, kt.srgb), (8, 8, Some(BcFormat::Bc7), true));
    assert_eq!(kt.mips[0], m0);
    assert_eq!(kt.mips[1], m1);
    let ktx_zstd = make_ktx2(8, 8, 146, 2, &[m0, m1]);
    let err = decode_ktx2(&ktx_zstd, 1024 * 1024).unwrap_err();
    assert!(err.message.contains("supercompression scheme 2"), "got {}", err.message);
}

#[test]
fn fuzz_all_codec_parsers_no_panics() {
    let img = RgbaImage { width: 4, height: 4, pixels: vec![128; 64] };
    let png = encode_png_rgba8(&img).unwrap();
    let wav = encode_wav(
        &AudioBuffer { sample_rate: 8000, channels: 1, samples: vec![0.1; 16] },
        WavFormat::Pcm16,
    )
    .unwrap();
    let lz = lz_compress(b"aero fuzz payload aero fuzz payload");
    let def = zlib_compress(b"aero deflate fuzz seed", 6);
    let hdr = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 2\n\x80\x80\x80\x80\x80\x80\x80\x80\x80\x80\x80\x80\x80\x80\x80\x80".to_vec();
    let mut tga = vec![0u8; 18 + 16];
    tga[2] = 2;
    tga[12] = 2;
    tga[14] = 2;
    tga[16] = 32;
    let dds = make_dds_dx10(4, 4, 99, &[vec![0x33; 16]]);
    let ktx = make_ktx2(4, 4, 146, 0, &[vec![0x33; 16]]);
    let jpeg = [
        0xFFu8, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0,
        0xFF, 0xD9,
    ];
    let ogg = b"OggS\x00\x02\x00\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x01\x07\x01vorbis".to_vec();
    let json = b"{\"a\":[1,2,3],\"b\":{\"c\":true,\"d\":\"hi\"}}".to_vec();

    let mut rng = Rng(0xC0DE_F022_1234_5678);
    let mut buf = Vec::with_capacity(256);
    const MAX: usize = 64 * 1024;
    for _ in 0..4_000 {
        rng.mutate(&png, &mut buf);
        let _ = decode_png(&buf, MAX);
        rng.mutate(&jpeg, &mut buf);
        let _ = decode_jpeg(&buf, MAX);
        rng.mutate(&hdr, &mut buf);
        let _ = decode_hdr(&buf, MAX);
        rng.mutate(&tga, &mut buf);
        let _ = decode_tga(&buf, MAX);
        rng.mutate(&dds, &mut buf);
        let _ = decode_dds(&buf, MAX);
        rng.mutate(&ktx, &mut buf);
        let _ = decode_ktx2(&buf, MAX);
        rng.mutate(&wav, &mut buf);
        let _ = decode_wav(&buf, MAX);
        rng.mutate(&ogg, &mut buf);
        let _ = decode_ogg_vorbis(&buf, MAX);
        rng.mutate(&lz, &mut buf);
        let _ = lz_decompress(&buf, MAX);
        rng.mutate(&def, &mut buf);
        let _ = zlib_decompress(&buf, MAX);
        rng.mutate(&json, &mut buf);
        if let Ok(s) = std::str::from_utf8(&buf) {
            let _ = parse_json(s, 32);
        }
    }
    for _ in 0..1_500 {
        let len = rng.next() as usize % 96;
        buf.clear();
        for _ in 0..len {
            buf.push((rng.next() & 0xFF) as u8);
        }
        let _ = decode_png(&buf, MAX);
        let _ = decode_jpeg(&buf, MAX);
        let _ = decode_dds(&buf, MAX);
        let _ = decode_ktx2(&buf, MAX);
        let _ = decode_wav(&buf, MAX);
        let _ = decode_ogg_vorbis(&buf, MAX);
    }
}
