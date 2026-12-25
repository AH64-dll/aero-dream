//! Baseline (SOF0) and progressive (SOF2) JPEG entropy scan decoders.
use crate::error::{CodecError, Result};
use crate::jpeg::{Component, ScanComp};
use crate::jpeg_huff::{JpegBits, JpegHuff, ZIGZAG};

#[allow(clippy::too_many_arguments)]
pub(crate) fn decode_scan(
    input: &[u8],
    start_pos: usize,
    progressive: bool,
    max_h: usize,
    max_v: usize,
    w: usize,
    h: usize,
    restart_interval: usize,
    comps: &mut [Component],
    scan_comps: &[ScanComp],
    dc_huff: &[Option<JpegHuff>; 4],
    ac_huff: &[Option<JpegHuff>; 4],
    ss: usize,
    se: usize,
    ah: u32,
    al: u32,
) -> Result<usize> {
    let mut br = JpegBits::new(input, start_pos);
    let mut eob_run = 0u32;
    let mut mcu_until_rst = restart_interval;
    for sc in scan_comps {
        comps[sc.ci].dc_pred = 0;
    }

    if scan_comps.len() == 1 {
        let sc = &scan_comps[0];
        let c = &comps[sc.ci];
        let cw = (w * c.h + max_h - 1) / max_h;
        let ch = (h * c.v + max_v - 1) / max_v;
        let b_cols = ((cw + 7) / 8).min(c.bw);
        let b_rows = ((ch + 7) / 8).min(c.bh);
        for by in 0..b_rows {
            for bx in 0..b_cols {
                if restart_interval > 0 {
                    if mcu_until_rst == 0 {
                        br.consume_restart()?;
                        comps[sc.ci].dc_pred = 0;
                        eob_run = 0;
                        mcu_until_rst = restart_interval;
                    }
                    mcu_until_rst -= 1;
                }
                let bi = by * comps[sc.ci].bw + bx;
                decode_block(
                    &mut br, progressive, sc, comps, bi, dc_huff, ac_huff, ss, se, ah, al, &mut eob_run,
                )?;
            }
        }
    } else {
        let mcu_cols = (w + max_h * 8 - 1) / (max_h * 8);
        let mcu_rows = (h + max_v * 8 - 1) / (max_v * 8);
        for my in 0..mcu_rows {
            for mx in 0..mcu_cols {
                if restart_interval > 0 {
                    if mcu_until_rst == 0 {
                        br.consume_restart()?;
                        for sc in scan_comps {
                            comps[sc.ci].dc_pred = 0;
                        }
                        eob_run = 0;
                        mcu_until_rst = restart_interval;
                    }
                    mcu_until_rst -= 1;
                }
                for sc in scan_comps {
                    let (ch, cv, bw) = (comps[sc.ci].h, comps[sc.ci].v, comps[sc.ci].bw);
                    for v in 0..cv {
                        for h_i in 0..ch {
                            let bi = (my * cv + v) * bw + (mx * ch + h_i);
                            decode_block(
                                &mut br, progressive, sc, comps, bi, dc_huff, ac_huff,
                                ss, se, ah, al, &mut eob_run,
                            )?;
                        }
                    }
                }
            }
        }
    }
    Ok(br.finish_scan())
}

#[allow(clippy::too_many_arguments)]
fn decode_block(
    br: &mut JpegBits<'_>,
    progressive: bool,
    sc: &ScanComp,
    comps: &mut [Component],
    bi: usize,
    dc_huff: &[Option<JpegHuff>; 4],
    ac_huff: &[Option<JpegHuff>; 4],
    ss: usize,
    se: usize,
    ah: u32,
    al: u32,
    eob_run: &mut u32,
) -> Result<()> {
    if !progressive {
        let dt = dc_huff[sc.dc_tbl].as_ref().ok_or_else(|| CodecError::invalid("missing DC table"))?;
        let at = ac_huff[sc.ac_tbl].as_ref().ok_or_else(|| CodecError::invalid("missing AC table"))?;
        let s = br.decode(dt)? as u32;
        if s > 15 {
            return Err(CodecError::invalid("JPEG DC category > 15"));
        }
        let diff = br.receive_extend(s)?;
        comps[sc.ci].dc_pred = comps[sc.ci].dc_pred.wrapping_add(diff);
        let blk = &mut comps[sc.ci].blocks[bi];
        blk[0] = comps[sc.ci].dc_pred as i16;
        let mut k = 1usize;
        while k <= 63 {
            let rs = br.decode(at)?;
            let r = (rs >> 4) as usize;
            let sz = (rs & 0x0F) as u32;
            if sz == 0 {
                if r == 15 {
                    k += 16;
                } else {
                    break;
                }
            } else {
                k += r;
                if k >= 64 {
                    return Err(CodecError::invalid("JPEG AC index overflow"));
                }
                blk[ZIGZAG[k]] = br.receive_extend(sz)? as i16;
                k += 1;
            }
        }
        return Ok(());
    }
    // Progressive DC scan.
    if ss == 0 && se == 0 {
        if ah == 0 {
            let dt = dc_huff[sc.dc_tbl].as_ref().ok_or_else(|| CodecError::invalid("missing DC table"))?;
            let s = br.decode(dt)? as u32;
            let diff = br.receive_extend(s)?;
            comps[sc.ci].dc_pred = comps[sc.ci].dc_pred.wrapping_add(diff);
            comps[sc.ci].blocks[bi][0] = (comps[sc.ci].dc_pred << al) as i16;
        } else {
            let bit = br.read_bits(1)? as i16;
            comps[sc.ci].blocks[bi][0] |= bit << al;
        }
        return Ok(());
    }
    // Progressive AC scan (first or refinement).
    let at = ac_huff[sc.ac_tbl].as_ref().ok_or_else(|| CodecError::invalid("missing AC table"))?;
    let blk = &mut comps[sc.ci].blocks[bi];
    if ah == 0 {
        if *eob_run > 0 {
            *eob_run -= 1;
            return Ok(());
        }
        let mut k = ss;
        while k <= se {
            let rs = br.decode(at)?;
            let r = (rs >> 4) as usize;
            let s = (rs & 0x0F) as u32;
            if s == 0 {
                if r == 15 {
                    k += 16;
                } else {
                    let extra = br.read_bits(r as u32)?;
                    *eob_run = ((1u32 << r) + extra) - 1;
                    break;
                }
            } else {
                k += r;
                if k > se {
                    return Err(CodecError::invalid("JPEG prog AC index out of range"));
                }
                blk[ZIGZAG[k]] = (br.receive_extend(s)? << al) as i16;
                k += 1;
            }
        }
    } else {
        let p1 = 1i16 << al;
        let m1 = -p1;
        let mut k = ss;
        if *eob_run == 0 {
            while k <= se {
                let rs = br.decode(at)?;
                let mut r = (rs >> 4) as usize;
                let s = rs & 0x0F;
                let mut new_val = 0i16;
                if s == 0 {
                    if r != 15 {
                        let extra = br.read_bits(r as u32)?;
                        *eob_run = (1u32 << r) + extra;
                        break;
                    }
                } else if s == 1 {
                    new_val = if br.read_bits(1)? != 0 { p1 } else { m1 };
                } else {
                    return Err(CodecError::invalid("JPEG AC refinement size != 1"));
                }
                while k <= se {
                    let z = ZIGZAG[k];
                    if blk[z] != 0 {
                        if br.read_bits(1)? != 0 && (blk[z] & p1) == 0 {
                            blk[z] += if blk[z] > 0 { p1 } else { m1 };
                        }
                    } else {
                        if r == 0 {
                            break;
                        }
                        r -= 1;
                    }
                    k += 1;
                }
                if s != 0 && k <= se {
                    blk[ZIGZAG[k]] = new_val;
                }
                k += 1;
            }
        }
        if *eob_run > 0 {
            while k <= se {
                let z = ZIGZAG[k];
                if blk[z] != 0 && br.read_bits(1)? != 0 && (blk[z] & p1) == 0 {
                    blk[z] += if blk[z] > 0 { p1 } else { m1 };
                }
                k += 1;
            }
            *eob_run -= 1;
        }
    }
    Ok(())
}

