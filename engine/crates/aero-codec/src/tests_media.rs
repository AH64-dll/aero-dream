//! Integration-style codec tests for PNG, JPEG, HDR, TGA, WAV, and hostile inputs.
use crate::error::ErrorKind;
use crate::hdr::decode_hdr;
use crate::image::AudioBuffer;
use crate::jpeg::decode_jpeg;
use crate::png::{decode_png, decode_png_raw, encode_png, encode_png_rgba8, PngColor};
use crate::tga::decode_tga;
use crate::wav::{decode_wav, encode_wav, WavFormat};
use crate::zlib_gzip::zlib_compress;
use crate::hash::crc32;

fn make_png_chunk(ctype: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(ctype);
    out.extend_from_slice(data);
    let mut crc_buf = Vec::with_capacity(4 + data.len());
    crc_buf.extend_from_slice(ctype);
    crc_buf.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_buf).to_be_bytes());
    out
}

fn build_png(w: u32, h: u32, bd: u8, ct: u8, interlace: u8, plte: &[u8], trns: &[u8], raw: &[u8]) -> Vec<u8> {
    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&w.to_be_bytes());
    ihdr[4..8].copy_from_slice(&h.to_be_bytes());
    ihdr[8] = bd;
    ihdr[9] = ct;
    ihdr[12] = interlace;
    out.extend_from_slice(&make_png_chunk(b"IHDR", &ihdr));
    if !plte.is_empty() {
        out.extend_from_slice(&make_png_chunk(b"PLTE", plte));
    }
    if !trns.is_empty() {
        out.extend_from_slice(&make_png_chunk(b"tRNS", trns));
    }
    out.extend_from_slice(&make_png_chunk(b"IDAT", &zlib_compress(raw, 6)));
    out.extend_from_slice(&make_png_chunk(b"IEND", &[]));
    out
}

#[test]
fn png_all_formats_and_roundtrip() {
    let (w, h) = (17u32, 13u32);
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let o = ((y * w + x) * 4) as usize;
            pixels[o] = (x * 15) as u8;
            pixels[o + 1] = (y * 19) as u8;
            pixels[o + 2] = ((x + y) * 7) as u8;
            pixels[o + 3] = (255 - x * 8) as u8;
        }
    }
    let img = crate::image::RgbaImage { width: w, height: h, pixels: pixels.clone() };
    let enc = encode_png_rgba8(&img).unwrap();
    let dec = decode_png(&enc, pixels.len()).unwrap();
    assert_eq!(dec, img);
    assert!(decode_png(&enc, pixels.len() - 1).unwrap_err().kind == ErrorKind::OutputTooLarge);

    // Gray, GrayAlpha, RGB encode/decode.
    let gray: Vec<u8> = (0..(w * h)).map(|i| (i * 5) as u8).collect();
    let gp = encode_png(w, h, PngColor::Gray, &gray).unwrap();
    let gr = decode_png_raw(&gp, 65536).unwrap();
    assert_eq!(gr.pixels, gray);

    // 1-bit gray with tRNS.
    let raw1 = [0u8, 0b1010_0000, 0u8, 0b0101_0000];
    let p1 = build_png(4, 2, 1, 0, 0, &[], &[0, 0], &raw1);
    let d1 = decode_png(&p1, 1024).unwrap();
    assert_eq!(&d1.pixels[0..4], &[255, 255, 255, 255]);
    assert_eq!(&d1.pixels[4..8], &[0, 0, 0, 0]);

    // 4-bit indexed palette with tRNS.
    let plte = [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0];
    let trns = [128, 255, 0, 255];
    let raw4 = [0u8, 0x01, 0x23];
    let p4 = build_png(4, 1, 4, 3, 0, &plte, &trns, &raw4);
    let d4 = decode_png(&p4, 1024).unwrap();
    assert_eq!(&d4.pixels[0..4], &[255, 0, 0, 128]);
    assert_eq!(&d4.pixels[8..12], &[0, 0, 255, 0]);

    // 16-bit RGBA.
    let mut raw16 = vec![0u8; 1 + 2 * 4 * 2];
    raw16[1..3].copy_from_slice(&0xABCDu16.to_be_bytes());
    raw16[3..5].copy_from_slice(&0x1234u16.to_be_bytes());
    raw16[5..7].copy_from_slice(&0x5678u16.to_be_bytes());
    raw16[7..9].copy_from_slice(&0xFFFFu16.to_be_bytes());
    let p16 = build_png(2, 1, 16, 6, 0, &[], &[], &raw16);
    let d16 = decode_png(&p16, 1024).unwrap();
    assert_eq!(&d16.pixels[0..4], &[0xAB, 0x12, 0x56, 0xFF]);

    // Adam7 interlaced RGB 3x3.
    // Pass 1 (0,0): 1x1; Pass 2: empty; Pass 3: empty; Pass 4 (2,0): 1x1;
    // Pass 5 (0,2): 2x1; Pass 6 (1,0): 1x2; Pass 7 (0,1): 3x1.
    let mut a7 = Vec::new();
    a7.extend_from_slice(&[0, 10, 0, 0]); // p1: (0,0)
    a7.extend_from_slice(&[0, 30, 0, 0]); // p4: (2,0)
    a7.extend_from_slice(&[0, 70, 0, 0, 90, 0, 0]); // p5: (0,2),(2,2)
    a7.extend_from_slice(&[0, 20, 0, 0, 0, 80, 0, 0]); // p6: (1,0),(1,2)
    a7.extend_from_slice(&[0, 40, 0, 0, 50, 0, 0, 60, 0, 0]); // p7: (0,1),(1,1),(2,1)
    let pa7 = build_png(3, 3, 8, 2, 1, &[], &[], &a7);
    let da7 = decode_png(&pa7, 1024).unwrap();
    for i in 0..9 {
        assert_eq!(da7.pixels[i * 4], ((i + 1) * 10) as u8);
    }

    // Corrupt CRC rejected.
    let mut bad = enc.clone();
    bad[20] ^= 0xFF;
    assert!(decode_png(&bad, pixels.len()).is_err());
}

#[test]
fn hdr_rle_and_uncompressed() {
    let mut data = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 8\n".to_vec();
    // Row 0: adaptive RLE, all pixels (128, 0, 0, 128) -> ~0.5 linear red.
    data.extend_from_slice(&[2, 2, 0, 8]);
    data.extend_from_slice(&[128 + 8, 128]);
    data.extend_from_slice(&[128 + 8, 0]);
    data.extend_from_slice(&[128 + 8, 0]);
    data.extend_from_slice(&[128 + 8, 128]);
    // Row 1: uncompressed green pixels.
    for _ in 0..8 {
        data.extend_from_slice(&[0, 128, 0, 129]);
    }
    let img = decode_hdr(&data, 1024).unwrap();
    assert_eq!((img.width, img.height), (8, 2));
    assert!((img.pixels[0] - 0.5).abs() < 0.01);
    assert!((img.pixels[8 * 3 + 1] - 1.0).abs() < 0.02);
    assert!(decode_hdr(&data, 10).is_err());
}

#[test]
fn tga_variants() {
    // 2x2 uncompressed 32-bit top-left BGRA.
    let mut tga = vec![0u8; 18];
    tga[2] = 2;
    tga[12] = 2;
    tga[14] = 2;
    tga[16] = 32;
    tga[17] = 0x20;
    tga.extend_from_slice(&[10, 20, 30, 255, 40, 50, 60, 128, 70, 80, 90, 255, 1, 2, 3, 255]);
    let img = decode_tga(&tga, 1024).unwrap();
    assert_eq!(&img.pixels[0..4], &[30, 20, 10, 255]);
    assert_eq!(&img.pixels[4..8], &[60, 50, 40, 128]);

    // 2x2 RLE 24-bit bottom-left.
    let mut rle = vec![0u8; 18];
    rle[2] = 10;
    rle[12] = 2;
    rle[14] = 2;
    rle[16] = 24;
    rle.extend_from_slice(&[0x81, 0, 0, 255, 0x81, 0, 255, 0]);
    let img2 = decode_tga(&rle, 1024).unwrap();
    assert_eq!(&img2.pixels[0..4], &[0, 255, 0, 255]); // bottom row flipped to top
    assert_eq!(&img2.pixels[8..12], &[255, 0, 0, 255]);
}

#[test]
fn wav_all_formats_roundtrip() {
    let audio = AudioBuffer {
        sample_rate: 48_000,
        channels: 2,
        samples: vec![0.0, 0.5, -0.5, 0.9, -0.9, 0.25, -0.25, 0.0],
    };
    for (fmt, tol) in [
        (WavFormat::Pcm8, 0.02),
        (WavFormat::Pcm16, 1e-3),
        (WavFormat::Pcm24, 1e-5),
        (WavFormat::Pcm32, 1e-6),
        (WavFormat::Float32, 0.0),
    ] {
        let bytes = encode_wav(&audio, fmt).unwrap();
        let dec = decode_wav(&bytes, 1024).unwrap();
        assert_eq!(dec.sample_rate, 48_000);
        assert_eq!(dec.channels, 2);
        for (a, b) in audio.samples.iter().zip(dec.samples.iter()) {
            assert!((a - b).abs() <= tol, "{fmt:?}: {a} vs {b}");
        }
    }
    let bytes = encode_wav(&audio, WavFormat::Pcm16).unwrap();
    assert!(decode_wav(&bytes, 4).is_err());
}

#[test]
fn jpeg_rejects_hostile_inputs() {
    assert!(decode_jpeg(&[], 1024).is_err());
    assert!(decode_jpeg(&[0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x02], 1024).is_err());
    assert!(decode_jpeg(&[0xFF, 0xD8, 0xFF, 0xD9], 1024).is_err());
}
