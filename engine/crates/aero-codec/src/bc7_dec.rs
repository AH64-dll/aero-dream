//! BC7 block texture decoder covering all 8 BC7 modes (0..=7).
use crate::bc::{block_dims, store_block};
use crate::bc7::{
    interp, rotate_pixel, unquant, BitIn, ANCHOR2, ANCHOR3_2, ANCHOR3_3, PART2, PART3, W2, W3, W4,
};
use crate::error::{CodecError, Result};
use crate::image::{checked_image_bytes, RgbaImage};

/// Decodes BC7 blocks (all modes 0..=7) into an RGBA8 image.
pub fn decode_bc7(width: u32, height: u32, data: &[u8], max_bytes: usize) -> Result<RgbaImage> {
    let total = checked_image_bytes(width, height, 4, max_bytes)?;
    let (bx, by) = block_dims(width, height)?;
    if data.len() != bx * by * 16 {
        return Err(CodecError::invalid("BC7 data length mismatch"));
    }
    let mut pixels = vec![0u8; total];
    for y in 0..by {
        for x in 0..bx {
            let blk = decode_bc7_block(&data[(y * bx + x) * 16..][..16]);
            store_block(&mut pixels, width as usize, height as usize, x, y, &blk);
        }
    }
    Ok(RgbaImage { width, height, pixels })
}

struct ModeSpec {
    subsets: u8,
    part_bits: u32,
    rot_bits: u32,
    idx_sel: bool,
    cbits: u32,
    abits: u32,
    ep_pbit: bool,
    sh_pbit: bool,
    cidx_bits: u32,
    aidx_bits: u32,
}

const MODES: [ModeSpec; 8] = [
    ModeSpec {
        subsets: 3, part_bits: 4, rot_bits: 0, idx_sel: false, cbits: 4,
        abits: 0, ep_pbit: true, sh_pbit: false, cidx_bits: 3, aidx_bits: 0,
    },
    ModeSpec {
        subsets: 2, part_bits: 6, rot_bits: 0, idx_sel: false, cbits: 6,
        abits: 0, ep_pbit: false, sh_pbit: true, cidx_bits: 3, aidx_bits: 0,
    },
    ModeSpec {
        subsets: 3, part_bits: 6, rot_bits: 0, idx_sel: false, cbits: 5,
        abits: 0, ep_pbit: false, sh_pbit: false, cidx_bits: 2, aidx_bits: 0,
    },
    ModeSpec {
        subsets: 2, part_bits: 6, rot_bits: 0, idx_sel: false, cbits: 7,
        abits: 0, ep_pbit: true, sh_pbit: false, cidx_bits: 2, aidx_bits: 0,
    },
    ModeSpec {
        subsets: 1, part_bits: 0, rot_bits: 2, idx_sel: true, cbits: 5,
        abits: 6, ep_pbit: false, sh_pbit: false, cidx_bits: 2, aidx_bits: 3,
    },
    ModeSpec {
        subsets: 1, part_bits: 0, rot_bits: 2, idx_sel: false, cbits: 7,
        abits: 8, ep_pbit: false, sh_pbit: false, cidx_bits: 2, aidx_bits: 2,
    },
    ModeSpec {
        subsets: 1, part_bits: 0, rot_bits: 0, idx_sel: false, cbits: 7,
        abits: 7, ep_pbit: true, sh_pbit: false, cidx_bits: 4, aidx_bits: 0,
    },
    ModeSpec {
        subsets: 2, part_bits: 6, rot_bits: 0, idx_sel: false, cbits: 5,
        abits: 5, ep_pbit: true, sh_pbit: false, cidx_bits: 2, aidx_bits: 0,
    },
];

fn weights_for(bits: u32) -> &'static [u16] {
    match bits {
        2 => &W2,
        3 => &W3,
        _ => &W4,
    }
}

fn decode_bc7_block(b: &[u8]) -> [[u8; 4]; 16] {
    let mut bi = BitIn::new(b);
    let mut mode = 0usize;
    while mode < 8 && bi.read(1) == 0 {
        mode += 1;
    }
    if mode >= 8 {
        return [[0, 0, 0, 0]; 16];
    }
    let ms = &MODES[mode];
    let pid = bi.read(ms.part_bits) as usize;
    let rot = bi.read(ms.rot_bits);
    let idx_swap = if ms.idx_sel { bi.read(1) != 0 } else { false };
    let num_ep = ms.subsets as usize * 2;
    let mut ep = [[0u8; 4]; 6];
    for c in 0..3 {
        for e in 0..num_ep {
            ep[e][c] = bi.read(ms.cbits);
        }
    }
    if ms.abits > 0 {
        for e in 0..num_ep {
            ep[e][3] = bi.read(ms.abits);
        }
    }
    let mut cb = ms.cbits;
    let mut ab = ms.abits;
    if ms.ep_pbit {
        for e in 0..num_ep {
            let p = bi.read(1);
            for c in 0..3 {
                ep[e][c] = (ep[e][c] << 1) | p;
            }
            if ms.abits > 0 {
                ep[e][3] = (ep[e][3] << 1) | p;
            }
        }
        cb += 1;
        if ab > 0 {
            ab += 1;
        }
    } else if ms.sh_pbit {
        for s in 0..ms.subsets as usize {
            let p = bi.read(1);
            for k in 0..2 {
                for c in 0..3 {
                    ep[s * 2 + k][c] = (ep[s * 2 + k][c] << 1) | p;
                }
            }
        }
        cb += 1;
    }
    for e in 0..num_ep {
        for c in 0..3 {
            ep[e][c] = unquant(ep[e][c], cb);
        }
        ep[e][3] = if ab > 0 { unquant(ep[e][3], ab) } else { 255 };
    }
    let mut cidx = [0u8; 16];
    let mut aidx = [0u8; 16];
    let (a2, a3) = match ms.subsets {
        2 => (ANCHOR2[pid] as usize, 99),
        3 => (ANCHOR3_2[pid] as usize, ANCHOR3_3[pid] as usize),
        _ => (99, 99),
    };
    for i in 0..16 {
        let bits = if i == 0 || i == a2 || i == a3 { ms.cidx_bits - 1 } else { ms.cidx_bits };
        cidx[i] = bi.read(bits);
    }
    if ms.aidx_bits > 0 {
        for i in 0..16 {
            let bits = if i == 0 { ms.aidx_bits - 1 } else { ms.aidx_bits };
            aidx[i] = bi.read(bits);
        }
    }
    let cw = weights_for(if idx_swap { ms.aidx_bits } else { ms.cidx_bits });
    let aw = if ms.aidx_bits > 0 {
        weights_for(if idx_swap { ms.cidx_bits } else { ms.aidx_bits })
    } else {
        cw
    };
    let mut out = [[0u8; 4]; 16];
    for i in 0..16 {
        let s = match ms.subsets {
            1 => 0usize,
            2 => ((PART2[pid] >> i) & 1) as usize,
            _ => ((PART3[pid] >> (i * 2)) & 3) as usize,
        };
        let ci = if idx_swap { aidx[i] } else { cidx[i] };
        let ai = if ms.aidx_bits > 0 {
            if idx_swap { cidx[i] } else { aidx[i] }
        } else {
            ci
        };
        let e0 = ep[s * 2];
        let e1 = ep[s * 2 + 1];
        let w_c = cw[ci as usize];
        let w_a = aw[ai as usize];
        let px = [
            interp(e0[0], e1[0], w_c),
            interp(e0[1], e1[1], w_c),
            interp(e0[2], e1[2], w_c),
            if ms.abits > 0 { interp(e0[3], e1[3], w_a) } else { 255 },
        ];
        out[i] = rotate_pixel(px, rot);
    }
    out
}
