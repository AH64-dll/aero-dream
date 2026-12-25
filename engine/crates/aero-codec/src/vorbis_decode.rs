//! Vorbis I floor 1 curve reconstruction and residue 0/1/2 decoders.
use crate::error::Result;
use crate::vorbis_bits::{floor1_db, ilog, VorbisBits};
use crate::vorbis_setup::{Floor, Residue};

pub(crate) fn decode_floor1_curve(
    fl: &Floor,
    br: &mut VorbisBits<'_>,
    codebooks: &[crate::vorbis_bits::Codebook],
    out: &mut [f32],
) -> Result<bool> {
    let Floor::Type1 {
        partition_class, class_dims, class_subclasses, class_masterbooks,
        subclass_books, multiplier, x_list, sorted_order, ..
    } = fl else {
        return Ok(false);
    };
    if br.read_bits(1)? == 0 {
        return Ok(false);
    }
    let range_vals = [256i32, 128, 86, 64];
    let range = range_vals[(*multiplier as usize - 1).min(3)];
    let mut y = vec![0i32; x_list.len()];
    let bits = ilog(range - 1);
    y[0] = br.read_bits(bits)? as i32;
    y[1] = br.read_bits(bits)? as i32;
    let mut offset = 2usize;
    for &cls in partition_class {
        let cdim = class_dims[cls];
        let cbits = class_subclasses[cls];
        let csub = 1u32 << cbits;
        let mut cval = 0u32;
        if cbits > 0 {
            cval = codebooks[class_masterbooks[cls] as usize].decode_scalar(br)?;
        }
        for _ in 0..cdim {
            let book_idx = subclass_books[cls][(cval & (csub - 1)) as usize];
            cval >>= cbits;
            if book_idx >= 0 {
                y[offset] = codebooks[book_idx as usize].decode_scalar(br)? as i32;
            } else {
                y[offset] = 0;
            }
            offset += 1;
        }
    }
    // Amplitude prediction step.
    let mut step2_flag = vec![false; x_list.len()];
    step2_flag[0] = true;
    step2_flag[1] = true;
    let mut final_y = y.clone();
    for i in 2..x_list.len() {
        let (low_i, high_i) = neighbors(x_list, i);
        let pred = render_point(x_list[low_i], final_y[low_i], x_list[high_i], final_y[high_i], x_list[i]);
        let val = y[i];
        let highroom = range - pred;
        let lowroom = pred;
        let room = highroom.min(lowroom) * 2;
        if val != 0 {
            step2_flag[low_i] = true;
            step2_flag[high_i] = true;
            step2_flag[i] = true;
            if val >= room {
                final_y[i] = if highroom > lowroom {
                    val - lowroom + pred
                } else {
                    pred - val + highroom - 1
                };
            } else if val & 1 != 0 {
                final_y[i] = pred - ((val + 1) >> 1);
            } else {
                final_y[i] = pred + (val >> 1);
            }
        } else {
            final_y[i] = pred;
        }
    }
    // Line rendering.
    let n = out.len();
    let mut hx = 0usize;
    let mut ly = final_y[sorted_order[0]] * *multiplier;
    let mut lx = 0usize;
    for &idx in &sorted_order[1..] {
        if step2_flag[idx] {
            let hy = final_y[idx] * *multiplier;
            hx = x_list[idx] as usize;
            render_line(lx, ly, hx, hy, out);
            lx = hx;
            ly = hy;
        }
    }
    if hx < n {
        render_line(hx, ly, n, ly, out);
    }
    Ok(true)
}

fn neighbors(xs: &[i32], idx: usize) -> (usize, usize) {
    let x = xs[idx];
    let mut low = 0usize;
    let mut high = 1usize;
    for (j, &xj) in xs[..idx].iter().enumerate() {
        if xj < x && xj >= xs[low] {
            low = j;
        }
        if xj > x && xj <= xs[high] {
            high = j;
        }
    }
    (low, high)
}

fn render_point(x0: i32, y0: i32, x1: i32, y1: i32, x: i32) -> i32 {
    let dy = y1 - y0;
    let adx = (x1 - x0).max(1);
    let ady = dy.abs();
    let err = ady * (x - x0);
    let off = err / adx;
    if dy < 0 { y0 - off } else { y0 + off }
}

fn render_line(x0: usize, y0: i32, x1: usize, y1: i32, out: &mut [f32]) {
    let n = out.len();
    if x0 >= n || x1 <= x0 {
        return;
    }
    let dy = y1 - y0;
    let adx = (x1 - x0) as i32;
    let base = dy / adx;
    let sy = if dy < 0 { base - 1 } else { base + 1 };
    let ady = dy.abs() - base.abs() * adx;
    let mut err = 0i32;
    let mut y = y0;
    out[x0] = floor1_db(y.clamp(0, 255) as usize);
    for x in (x0 + 1)..x1.min(n) {
        err += ady;
        if err >= adx {
            err -= adx;
            y += sy;
        } else {
            y += base;
        }
        out[x] = floor1_db(y.clamp(0, 255) as usize);
    }
}

pub(crate) fn decode_residue(
    res: &Residue,
    codebooks: &[crate::vorbis_bits::Codebook],
    br: &mut VorbisBits<'_>,
    spec: &mut [Vec<f32>],
    channels: &[usize],
    no_residue: &[bool],
    half: usize,
) -> Result<()> {
    let active_ch: Vec<usize> = channels.iter().copied().filter(|&c| !no_residue[c]).collect();
    if active_ch.is_empty() {
        return Ok(());
    }
    let ch_count = if res.kind == 2 { channels.len() } else { channels.len() };
    let n = if res.kind == 2 { half * ch_count } else { half };
    let r_begin = res.begin.min(n);
    let r_end = res.end.min(n);
    if r_end <= r_begin || res.partition_size == 0 {
        return Ok(());
    }
    let part_vals = r_end - r_begin;
    let part_read = part_vals / res.partition_size;
    let classbook = &codebooks[res.classbook];
    let cwords = classbook.dims.max(1);
    let mut class_buf: Vec<Vec<usize>> = vec![vec![0; part_read + cwords]; channels.len()];
    let mut tmp = Vec::with_capacity(256);

    for pass in 0..8usize {
        let mut p_idx = 0usize;
        while p_idx < part_read {
            if pass == 0 {
                if res.kind == 2 {
                    let Some(sym) = classbook.decode_scalar_opt(br) else { return Ok(()) };
                    let mut v = sym as usize;
                    for k in (0..cwords).rev() {
                        class_buf[0][p_idx + k] = v % res.classifications;
                        v /= res.classifications;
                    }
                } else {
                    for (ci, &ch) in channels.iter().enumerate() {
                        if no_residue[ch] {
                            continue;
                        }
                        let Some(sym) = classbook.decode_scalar_opt(br) else { return Ok(()) };
                        let mut v = sym as usize;
                        for k in (0..cwords).rev() {
                            class_buf[ci][p_idx + k] = v % res.classifications;
                            v /= res.classifications;
                        }
                    }
                }
            }
            for _k in 0..cwords {
                if p_idx >= part_read {
                    break;
                }
                let offset = r_begin + p_idx * res.partition_size;
                if res.kind == 2 {
                    let cls = class_buf[0][p_idx];
                    let b = res.books[cls][pass];
                    if b >= 0 {
                        let cb = &codebooks[b as usize];
                        if cb.dims > 0 && !cb.val_table.is_empty() {
                            tmp.resize(cb.dims, 0.0);
                            let mut i = 0usize;
                            while i < res.partition_size {
                                let Some(e) = cb.decode_scalar_opt(br) else { return Ok(()) };
                                cb.entry_vec(e as usize, &mut tmp);
                                for &v in &tmp {
                                    let pos = offset + i;
                                    let c = channels[pos % ch_count];
                                    let idx = pos / ch_count;
                                    if idx < half {
                                        spec[c][idx] += v;
                                    }
                                    i += 1;
                                    if i >= res.partition_size {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                } else {
                    for (ci, &ch) in channels.iter().enumerate() {
                        if no_residue[ch] {
                            continue;
                        }
                        let cls = class_buf[ci][p_idx];
                        let b = res.books[cls][pass];
                        if b >= 0 {
                            let cb = &codebooks[b as usize];
                            if cb.dims > 0 && !cb.val_table.is_empty() {
                                tmp.resize(cb.dims, 0.0);
                                if res.kind == 0 {
                                    let step = (res.partition_size + cb.dims - 1) / cb.dims;
                                    for s in 0..step {
                                        let Some(e) = cb.decode_scalar_opt(br) else { return Ok(()) };
                                        cb.entry_vec(e as usize, &mut tmp);
                                        for (d, &v) in tmp.iter().enumerate() {
                                            let idx = offset + s + d * step;
                                            if idx < half {
                                                spec[ch][idx] += v;
                                            }
                                        }
                                    }
                                } else {
                                    let mut i = 0usize;
                                    while i < res.partition_size {
                                        let Some(e) = cb.decode_scalar_opt(br) else { return Ok(()) };
                                        cb.entry_vec(e as usize, &mut tmp);
                                        for &v in &tmp {
                                            let idx = offset + i;
                                            if idx < half {
                                                spec[ch][idx] += v;
                                            }
                                            i += 1;
                                            if i >= res.partition_size {
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                p_idx += 1;
            }
        }
    }
    Ok(())
}
