//! Canonical length-limited Huffman coding and block emission for DEFLATE compression.
use crate::deflate::{BitWriter, Token, CL_ORDER, DIST_BASE, DIST_EXTRA, LEN_BASE, LEN_EXTRA};

pub(crate) fn len_code(len: usize) -> usize {
    for i in (0..29).rev() {
        if len >= LEN_BASE[i] as usize {
            return i;
        }
    }
    0
}

pub(crate) fn dist_code(dist: usize) -> usize {
    for i in (0..30).rev() {
        if dist >= DIST_BASE[i] as usize {
            return i;
        }
    }
    0
}

fn reverse_bits(mut v: u32, len: u8) -> u32 {
    let mut r = 0u32;
    for _ in 0..len {
        r = (r << 1) | (v & 1);
        v >>= 1;
    }
    r
}

fn canonical_codes(lengths: &[u8]) -> Vec<u32> {
    let mut counts = [0u32; 16];
    for &l in lengths {
        if l > 0 {
            counts[l as usize] += 1;
        }
    }
    let mut next_code = [0u32; 16];
    let mut code = 0u32;
    for bits in 1..=15 {
        code = (code + counts[bits - 1]) << 1;
        next_code[bits] = code;
    }
    let mut out = vec![0u32; lengths.len()];
    for (sym, &l) in lengths.iter().enumerate() {
        if l > 0 {
            out[sym] = reverse_bits(next_code[l as usize], l);
            next_code[l as usize] += 1;
        }
    }
    out
}

/// Builds length-limited canonical Huffman bit lengths using package-merge when needed.
fn build_code_lengths(freqs: &[u32], max_bits: u8) -> Vec<u8> {
    let n = freqs.len();
    let mut active: Vec<(u32, usize)> = Vec::new();
    for (i, &f) in freqs.iter().enumerate() {
        if f > 0 {
            active.push((f, i));
        }
    }
    let mut lens = vec![0u8; n];
    if active.is_empty() {
        return lens;
    }
    if active.len() == 1 {
        lens[active[0].1] = 1;
        return lens;
    }
    // Standard Huffman tree using sorted slice (at most 286 symbols).
    let raw = huffman_depths(&active);
    if raw.iter().all(|&d| d <= max_bits) {
        return raw_to_lens(n, &active, &raw);
    }
    // Package-merge exact length-limited code lengths.
    active.sort_by_key(|&(f, s)| (f, s));
    let k = active.len();
    let limit = max_bits as usize;
    let mut prev_pkgs: Vec<(u64, Vec<usize>)> = Vec::new();
    for level in 0..limit {
        let mut cur: Vec<(u64, Vec<usize>)> = Vec::with_capacity(k + prev_pkgs.len() / 2);
        for (idx, &(f, _)) in active.iter().enumerate() {
            cur.push((f as u64, vec![idx]));
        }
        let mut p = 0usize;
        while p + 1 < prev_pkgs.len() {
            let mut merged = prev_pkgs[p].1.clone();
            merged.extend_from_slice(&prev_pkgs[p + 1].1);
            cur.push((prev_pkgs[p].0 + prev_pkgs[p + 1].0, merged));
            p += 2;
        }
        cur.sort_by_key(|item| item.0);
        if level + 1 == limit {
            let take = (2 * k - 2).min(cur.len());
            for item in &cur[..take] {
                for &idx in &item.1 {
                    lens[active[idx].1] += 1;
                }
            }
        }
        prev_pkgs = cur;
    }
    lens
}

fn huffman_depths(active: &[(u32, usize)]) -> Vec<u8> {
    let k = active.len();
    let mut weights: Vec<u64> = active.iter().map(|&(f, _)| f as u64).collect();
    let mut parent: Vec<usize> = vec![usize::MAX; k];
    let mut used: Vec<bool> = vec![false; k];
    for _ in 0..k - 1 {
        let mut a = usize::MAX;
        let mut b = usize::MAX;
        for i in 0..weights.len() {
            if used[i] {
                continue;
            }
            if a == usize::MAX || weights[i] < weights[a] {
                b = a;
                a = i;
            } else if b == usize::MAX || weights[i] < weights[b] {
                b = i;
            }
        }
        used[a] = true;
        used[b] = true;
        let node = weights.len();
        weights.push(weights[a] + weights[b]);
        parent.push(usize::MAX);
        parent[a] = node;
        parent[b] = node;
        used.push(false);
    }
    let mut depths = vec![0u8; k];
    for i in 0..k {
        let mut d = 0u8;
        let mut p = parent[i];
        while p != usize::MAX {
            d = d.saturating_add(1);
            p = parent[p];
        }
        depths[i] = d;
    }
    depths
}

fn raw_to_lens(n: usize, active: &[(u32, usize)], depths: &[u8]) -> Vec<u8> {
    let mut lens = vec![0u8; n];
    for (i, &(_, sym)) in active.iter().enumerate() {
        lens[sym] = depths[i];
    }
    lens
}

fn rle_lengths(lens: &[u8]) -> Vec<(u8, u8)> {
    let mut out = Vec::with_capacity(lens.len());
    let mut i = 0usize;
    while i < lens.len() {
        let v = lens[i];
        let mut run = 1usize;
        while i + run < lens.len() && lens[i + run] == v {
            run += 1;
        }
        i += run;
        if v == 0 {
            while run >= 11 {
                let take = run.min(138);
                out.push((18, (take - 11) as u8));
                run -= take;
            }
            if run >= 3 {
                out.push((17, (run - 3) as u8));
                run = 0;
            }
            while run > 0 {
                out.push((0, 0));
                run -= 1;
            }
        } else {
            out.push((v, 0));
            run -= 1;
            while run >= 3 {
                let take = run.min(6);
                out.push((16, (take - 3) as u8));
                run -= take;
            }
            while run > 0 {
                out.push((v, 0));
                run -= 1;
            }
        }
    }
    out
}

fn fixed_lengths() -> ([u8; 288], [u8; 30]) {
    let mut ll = [0u8; 288];
    for l in &mut ll[0..=143] {
        *l = 8;
    }
    for l in &mut ll[144..=255] {
        *l = 9;
    }
    for l in &mut ll[256..=279] {
        *l = 7;
    }
    // RFC 1951 reserves 286 and 287 at length 8 so 9-bit codes start at 400.
    for l in &mut ll[280..=287] {
        *l = 8;
    }
    (ll, [5u8; 30])
}

fn block_data_bits(lit_freqs: &[u32], dist_freqs: &[u32], ll: &[u8], dl: &[u8]) -> u64 {
    let mut bits = 0u64;
    for i in 0..286 {
        bits += lit_freqs[i] as u64 * ll[i] as u64;
    }
    for i in 257..286 {
        bits += lit_freqs[i] as u64 * LEN_EXTRA[i - 257] as u64;
    }
    for i in 0..30 {
        bits += dist_freqs[i] as u64 * (dl[i] as u64 + DIST_EXTRA[i] as u64);
    }
    bits
}

pub(crate) fn flush_block(
    bw: &mut BitWriter,
    raw: &[u8],
    tokens: &[Token],
    lit_freqs: &[u32; 286],
    dist_freqs: &[u32; 30],
    bfinal: bool,
) {
    let mut lf = *lit_freqs;
    lf[256] = 1; // end of block
    let df = *dist_freqs;

    let (f_ll, f_dl) = fixed_lengths();
    let fixed_bits = 3 + block_data_bits(&lf, &df, &f_ll, &f_dl);

    let mut dyn_ll = build_code_lengths(&lf, 15);
    let mut dyn_dl = build_code_lengths(&df, 15);
    if dyn_dl.iter().all(|&l| l == 0) {
        dyn_dl[0] = 1;
    }
    let mut hlit = 286usize;
    while hlit > 257 && dyn_ll[hlit - 1] == 0 {
        hlit -= 1;
    }
    let mut hdist = 30usize;
    while hdist > 1 && dyn_dl[hdist - 1] == 0 {
        hdist -= 1;
    }
    dyn_ll.truncate(hlit);
    dyn_dl.truncate(hdist);
    let mut combined = dyn_ll.clone();
    combined.extend_from_slice(&dyn_dl);
    let rle = rle_lengths(&combined);
    let mut cl_freqs = [0u32; 19];
    for &(sym, _) in &rle {
        cl_freqs[sym as usize] += 1;
    }
    let cl_lens = build_code_lengths(&cl_freqs, 7);
    let mut hclen = 19usize;
    while hclen > 4 && cl_lens[CL_ORDER[hclen - 1]] == 0 {
        hclen -= 1;
    }
    let mut header_bits = 14u64 + (hclen as u64) * 3;
    for &(sym, _) in &rle {
        header_bits += cl_lens[sym as usize] as u64;
        if sym == 16 {
            header_bits += 2;
        } else if sym == 17 {
            header_bits += 3;
        } else if sym == 18 {
            header_bits += 7;
        }
    }
    let dyn_bits = 3 + header_bits + block_data_bits(&lf, &df, &pad286(&dyn_ll), &pad30(&dyn_dl));
    let stored_bits = if raw.len() <= 65_535 { 3 + 7 + 32 + raw.len() as u64 * 8 } else { u64::MAX };

    if stored_bits <= fixed_bits && stored_bits <= dyn_bits {
        bw.write_bits(if bfinal { 1 } else { 0 }, 1);
        bw.write_bits(0, 2);
        bw.align_byte();
        let n = raw.len() as u16;
        bw.out.extend_from_slice(&n.to_le_bytes());
        bw.out.extend_from_slice(&(!n).to_le_bytes());
        bw.out.extend_from_slice(raw);
        return;
    }
    if fixed_bits <= dyn_bits {
        bw.write_bits(if bfinal { 1 } else { 0 }, 1);
        bw.write_bits(1, 2);
        let lc = canonical_codes(&f_ll);
        let dc = canonical_codes(&f_dl);
        emit_tokens(bw, tokens, &lc, &f_ll, &dc, &f_dl);
    } else {
        bw.write_bits(if bfinal { 1 } else { 0 }, 1);
        bw.write_bits(2, 2);
        bw.write_bits((hlit - 257) as u32, 5);
        bw.write_bits((hdist - 1) as u32, 5);
        bw.write_bits((hclen - 4) as u32, 4);
        for &idx in &CL_ORDER[..hclen] {
            bw.write_bits(cl_lens[idx] as u32, 3);
        }
        let cl_codes = canonical_codes(&cl_lens);
        for &(sym, extra) in &rle {
            bw.write_bits(cl_codes[sym as usize], cl_lens[sym as usize] as u32);
            if sym == 16 {
                bw.write_bits(extra as u32, 2);
            } else if sym == 17 {
                bw.write_bits(extra as u32, 3);
            } else if sym == 18 {
                bw.write_bits(extra as u32, 7);
            }
        }
        let lc = canonical_codes(&dyn_ll);
        let dc = canonical_codes(&dyn_dl);
        emit_tokens(bw, tokens, &lc, &dyn_ll, &dc, &dyn_dl);
    }
}

fn pad286(v: &[u8]) -> [u8; 286] {
    let mut a = [0u8; 286];
    a[..v.len()].copy_from_slice(v);
    a
}

fn pad30(v: &[u8]) -> [u8; 30] {
    let mut a = [0u8; 30];
    a[..v.len()].copy_from_slice(v);
    a
}

fn emit_tokens(
    bw: &mut BitWriter,
    tokens: &[Token],
    lc: &[u32],
    ll: &[u8],
    dc: &[u32],
    dl: &[u8],
) {
    for &tok in tokens {
        let v = tok.0;
        if (v & 0x8000_0000) == 0 {
            let s = v as usize;
            bw.write_bits(lc[s], ll[s] as u32);
        } else {
            let mlen = ((v >> 16) & 0x7FFF) as usize + 3;
            let dist = (v & 0xFFFF) as usize + 1;
            let lcode = len_code(mlen);
            let ls = 257 + lcode;
            bw.write_bits(lc[ls], ll[ls] as u32);
            let le = LEN_EXTRA[lcode] as u32;
            if le > 0 {
                bw.write_bits((mlen - LEN_BASE[lcode] as usize) as u32, le);
            }
            let dcode = dist_code(dist);
            bw.write_bits(dc[dcode], dl[dcode] as u32);
            let de = DIST_EXTRA[dcode] as u32;
            if de > 0 {
                bw.write_bits((dist - DIST_BASE[dcode] as usize) as u32, de);
            }
        }
    }
    bw.write_bits(lc[256], ll[256] as u32);
}
