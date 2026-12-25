//! Vorbis I header setup parsing (codebooks, floor 0/1, residue 0/1/2, mapping, modes).
use crate::error::{CodecError, Result};
use crate::vorbis_bits::{build_huff_tree, float32_unpack, ilog, Codebook, Imdct, VorbisBits};
use aero_math::{atan2, cos, exp, sin, PI};

#[allow(dead_code)]
#[derive(Clone)]
pub(crate) enum Floor {
    Type0 {
        order: usize,
        rate: u32,
        bark_map_size: usize,
        amp_bits: u32,
        amp_offset: f32,
        books: Vec<usize>,
    },
    Type1 {
        partitions: usize,
        partition_class: Vec<usize>,
        class_dims: Vec<usize>,
        class_subclasses: Vec<u32>,
        class_masterbooks: Vec<i32>,
        subclass_books: Vec<Vec<i32>>,
        multiplier: i32,
        range_bits: u32,
        x_list: Vec<i32>,
        sorted_order: Vec<usize>,
    },
}

#[allow(dead_code)]
#[derive(Clone)]
pub(crate) struct Residue {
    pub kind: u16,
    pub begin: usize,
    pub end: usize,
    pub partition_size: usize,
    pub classifications: usize,
    pub classbook: usize,
    pub cascade: Vec<u8>,
    pub books: Vec<[i32; 8]>,
}

#[derive(Clone)]
pub(crate) struct Coupling {
    pub mag: usize,
    pub ang: usize,
}

#[derive(Clone)]
pub(crate) struct Mapping {
    pub submaps: usize,
    pub couplings: Vec<Coupling>,
    pub mux: Vec<usize>,
    pub submap_floor: Vec<usize>,
    pub submap_residue: Vec<usize>,
}

#[derive(Clone)]
pub(crate) struct Mode {
    pub blockflag: bool,
    pub mapping: usize,
}

pub(crate) struct VorbisHeader {
    pub channels: usize,
    pub sample_rate: u32,
    pub bs: [usize; 2],
    pub imdct: [Imdct; 2],
    pub codebooks: Vec<Codebook>,
    pub floors: Vec<Floor>,
    pub residues: Vec<Residue>,
    pub mappings: Vec<Mapping>,
    pub modes: Vec<Mode>,
}

pub(crate) fn parse_ident(pkt: &[u8]) -> Result<(usize, u32, usize, usize)> {
    if pkt.len() < 30 || pkt[0] != 1 || &pkt[1..7] != b"vorbis" {
        return Err(CodecError::invalid("bad Vorbis identification header"));
    }
    let version = u32::from_le_bytes([pkt[7], pkt[8], pkt[9], pkt[10]]);
    if version != 0 {
        return Err(CodecError::unsupported("unsupported Vorbis version"));
    }
    let channels = pkt[11] as usize;
    let sample_rate = u32::from_le_bytes([pkt[12], pkt[13], pkt[14], pkt[15]]);
    let bs_byte = pkt[28];
    let bs0 = 1usize << (bs_byte & 0x0F);
    let bs1 = 1usize << (bs_byte >> 4);
    let framing = pkt[29] & 1;
    if channels == 0 || sample_rate == 0 || bs0 < 64 || bs1 > 8192 || bs0 > bs1 || framing == 0 {
        return Err(CodecError::invalid("invalid Vorbis ident parameters"));
    }
    Ok((channels, sample_rate, bs0, bs1))
}

pub(crate) fn parse_setup(
    pkt: &[u8],
    channels: usize,
    sample_rate: u32,
    bs0: usize,
    bs1: usize,
) -> Result<VorbisHeader> {
    if pkt.len() < 7 || pkt[0] != 5 || &pkt[1..7] != b"vorbis" {
        return Err(CodecError::invalid("bad Vorbis setup header"));
    }
    let mut br = VorbisBits::new(&pkt[7..]);
    let cb_count = br.read_bits(8)? as usize + 1;
    let mut codebooks = Vec::with_capacity(cb_count);
    for _ in 0..cb_count {
        codebooks.push(parse_codebook(&mut br)?);
    }
    let time_count = br.read_bits(6)? as usize + 1;
    for _ in 0..time_count {
        if br.read_bits(16)? != 0 {
            return Err(CodecError::invalid("nonzero Vorbis time domain placeholder"));
        }
    }
    let fl_count = br.read_bits(6)? as usize + 1;
    let mut floors = Vec::with_capacity(fl_count);
    for _ in 0..fl_count {
        floors.push(parse_floor(&mut br, cb_count)?);
    }
    let rs_count = br.read_bits(6)? as usize + 1;
    let mut residues = Vec::with_capacity(rs_count);
    for _ in 0..rs_count {
        residues.push(parse_residue(&mut br, cb_count)?);
    }
    let mp_count = br.read_bits(6)? as usize + 1;
    let mut mappings = Vec::with_capacity(mp_count);
    for _ in 0..mp_count {
        mappings.push(parse_mapping(&mut br, channels, fl_count, rs_count)?);
    }
    let md_count = br.read_bits(6)? as usize + 1;
    let mut modes = Vec::with_capacity(md_count);
    for _ in 0..md_count {
        let blockflag = br.read_bits(1)? != 0;
        let windowtype = br.read_bits(16)?;
        let transformtype = br.read_bits(16)?;
        let mapping = br.read_bits(8)? as usize;
        if windowtype != 0 || transformtype != 0 || mapping >= mp_count {
            return Err(CodecError::invalid("invalid Vorbis mode entry"));
        }
        modes.push(Mode { blockflag, mapping });
    }
    if br.read_bits(1)? == 0 {
        return Err(CodecError::invalid("Vorbis setup framing bit is 0"));
    }
    Ok(VorbisHeader {
        channels,
        sample_rate,
        bs: [bs0, bs1],
        imdct: [Imdct::new(bs0), Imdct::new(bs1)],
        codebooks,
        floors,
        residues,
        mappings,
        modes,
    })
}

fn parse_codebook(br: &mut VorbisBits<'_>) -> Result<Codebook> {
    if br.read_bits(24)? != 0x56_4342 {
        return Err(CodecError::invalid("bad Vorbis codebook sync pattern"));
    }
    let dims = br.read_bits(16)? as usize;
    let entries = br.read_bits(24)? as usize;
    if entries > 65_536 || dims > 1024 {
        return Err(CodecError::limit("Vorbis codebook exceeds safe limits"));
    }
    let ordered = br.read_bits(1)? != 0;
    let mut lengths = vec![0u8; entries];
    if ordered {
        let mut cur_len = br.read_bits(5)? as u8 + 1;
        let mut cur = 0usize;
        while cur < entries {
            let num = br.read_bits(ilog((entries - cur) as i32))? as usize;
            if cur + num > entries {
                return Err(CodecError::invalid("ordered codebook length overflow"));
            }
            lengths[cur..cur + num].fill(cur_len);
            cur += num;
            cur_len = cur_len.saturating_add(1);
        }
    } else {
        let sparse = br.read_bits(1)? != 0;
        for slot in &mut lengths {
            if sparse {
                if br.read_bits(1)? != 0 {
                    *slot = br.read_bits(5)? as u8 + 1;
                }
            } else {
                *slot = br.read_bits(5)? as u8 + 1;
            }
        }
    }
    let (nodes, single_sym) = build_huff_tree(&lengths)?;
    let lookup_type = br.read_bits(4)? as u8;
    let mut min_val = 0.0f32;
    let mut delta_val = 0.0f32;
    let mut sequence_p = false;
    let mut multiplicands = Vec::new();
    let mut lookup_values = 0usize;
    let mut val_table = Vec::new();
    if lookup_type == 1 || lookup_type == 2 {
        min_val = float32_unpack(br.read_bits(32)?);
        delta_val = float32_unpack(br.read_bits(32)?);
        let value_bits = br.read_bits(4)? + 1;
        sequence_p = br.read_bits(1)? != 0;
        lookup_values = if lookup_type == 1 {
            lookup1_values(entries, dims)
        } else {
            entries.checked_mul(dims).ok_or_else(|| CodecError::limit("codebook overflow"))?
        };
        if lookup_values > 262_144 {
            return Err(CodecError::limit("Vorbis VQ table too large"));
        }
        multiplicands.reserve(lookup_values);
        for _ in 0..lookup_values {
            multiplicands.push(br.read_bits(value_bits)? as f32);
        }
        // Precompute decoded VQ vectors for fast residue decoding.
        if dims > 0 && entries.saturating_mul(dims) <= 262_144 {
            val_table = vec![0.0f32; entries * dims];
            for e in 0..entries {
                let mut last = 0.0f32;
                let mut idx_div = 1usize;
                for d in 0..dims {
                    let mult = if lookup_type == 1 {
                        let off = (e / idx_div) % lookup_values.max(1);
                        idx_div = idx_div.saturating_mul(lookup_values.max(1));
                        multiplicands[off]
                    } else {
                        multiplicands[e * dims + d]
                    };
                    let v = mult * delta_val + min_val + last;
                    val_table[e * dims + d] = v;
                    if sequence_p {
                        last = v;
                    }
                }
            }
        }
    } else if lookup_type != 0 {
        return Err(CodecError::invalid("invalid Vorbis codebook lookup type"));
    }
    Ok(Codebook {
        dims, entries, nodes, single_sym, multiplicands, lookup_type, sequence_p,
        min_val, delta_val, lookup_values, val_table,
    })
}

fn lookup1_values(entries: usize, dims: usize) -> usize {
    if dims == 0 || entries == 0 {
        return 0;
    }
    let mut r = (entries as f64).powf(1.0 / dims as f64).floor() as usize;
    while r.checked_pow(dims as u32).is_some_and(|p| p <= entries) {
        r += 1;
    }
    r.saturating_sub(1)
}

fn parse_floor(br: &mut VorbisBits<'_>, cb_count: usize) -> Result<Floor> {
    let ftype = br.read_bits(16)?;
    if ftype == 0 {
        let order = br.read_bits(8)? as usize;
        let rate = br.read_bits(16)?;
        let bark_map_size = br.read_bits(16)? as usize;
        let amp_bits = br.read_bits(6)?;
        let amp_offset = br.read_bits(8)? as f32;
        let nbooks = br.read_bits(4)? as usize + 1;
        let mut books = Vec::with_capacity(nbooks);
        for _ in 0..nbooks {
            let b = br.read_bits(8)? as usize;
            if b >= cb_count {
                return Err(CodecError::invalid("floor0 book out of range"));
            }
            books.push(b);
        }
        Ok(Floor::Type0 { order, rate, bark_map_size, amp_bits, amp_offset, books })
    } else if ftype == 1 {
        let partitions = br.read_bits(5)? as usize;
        let mut partition_class = Vec::with_capacity(partitions);
        let mut max_class = 0usize;
        for _ in 0..partitions {
            let c = br.read_bits(4)? as usize;
            max_class = max_class.max(c);
            partition_class.push(c);
        }
        let nclass = max_class + 1;
        let mut class_dims = Vec::with_capacity(nclass);
        let mut class_subclasses = Vec::with_capacity(nclass);
        let mut class_masterbooks = Vec::with_capacity(nclass);
        let mut subclass_books = Vec::with_capacity(nclass);
        for _ in 0..nclass {
            class_dims.push(br.read_bits(3)? as usize + 1);
            let sub = br.read_bits(2)?;
            class_subclasses.push(sub);
            if sub > 0 {
                let mb = br.read_bits(8)? as i32;
                if mb as usize >= cb_count {
                    return Err(CodecError::invalid("floor1 masterbook out of range"));
                }
                class_masterbooks.push(mb);
            } else {
                class_masterbooks.push(-1);
            }
            let nsub = 1usize << sub;
            let mut sbooks = Vec::with_capacity(nsub);
            for _ in 0..nsub {
                let sb = br.read_bits(8)? as i32 - 1;
                if sb >= cb_count as i32 {
                    return Err(CodecError::invalid("floor1 subclass book out of range"));
                }
                sbooks.push(sb);
            }
            subclass_books.push(sbooks);
        }
        let multiplier = br.read_bits(2)? as i32 + 1;
        let range_bits = br.read_bits(4)?;
        let mut x_list = vec![0i32, 1i32 << range_bits];
        for &cls in &partition_class {
            for _ in 0..class_dims[cls] {
                x_list.push(br.read_bits(range_bits)? as i32);
            }
        }
        let mut sorted_order: Vec<usize> = (0..x_list.len()).collect();
        sorted_order.sort_by_key(|&i| (x_list[i], i));
        Ok(Floor::Type1 {
            partitions, partition_class, class_dims, class_subclasses, class_masterbooks,
            subclass_books, multiplier, range_bits, x_list, sorted_order,
        })
    } else {
        Err(CodecError::invalid("unsupported Vorbis floor type"))
    }
}

fn parse_residue(br: &mut VorbisBits<'_>, cb_count: usize) -> Result<Residue> {
    let kind = br.read_bits(16)? as u16;
    if kind > 2 {
        return Err(CodecError::invalid("invalid Vorbis residue type"));
    }
    let begin = br.read_bits(24)? as usize;
    let end = br.read_bits(24)? as usize;
    let partition_size = br.read_bits(24)? as usize + 1;
    let classifications = br.read_bits(6)? as usize + 1;
    let classbook = br.read_bits(8)? as usize;
    if classbook >= cb_count {
        return Err(CodecError::invalid("residue classbook out of range"));
    }
    let mut cascade = vec![0u8; classifications];
    for slot in &mut cascade {
        let low = br.read_bits(3)? as u8;
        let high = if br.read_bits(1)? != 0 { br.read_bits(5)? as u8 } else { 0 };
        *slot = (high << 3) | low;
    }
    let mut books = vec![[-1i32; 8]; classifications];
    for c in 0..classifications {
        for bit in 0..8 {
            if (cascade[c] & (1 << bit)) != 0 {
                let b = br.read_bits(8)? as i32;
                if b as usize >= cb_count {
                    return Err(CodecError::invalid("residue book out of range"));
                }
                books[c][bit] = b;
            }
        }
    }
    Ok(Residue { kind, begin, end, partition_size, classifications, classbook, cascade, books })
}

fn parse_mapping(
    br: &mut VorbisBits<'_>,
    channels: usize,
    fl_count: usize,
    rs_count: usize,
) -> Result<Mapping> {
    if br.read_bits(16)? != 0 {
        return Err(CodecError::invalid("unsupported Vorbis mapping type"));
    }
    let submaps = if br.read_bits(1)? != 0 { br.read_bits(4)? as usize + 1 } else { 1 };
    let mut couplings = Vec::new();
    if br.read_bits(1)? != 0 {
        let steps = br.read_bits(8)? as usize + 1;
        let cbits = ilog((channels as i32) - 1);
        for _ in 0..steps {
            let mag = br.read_bits(cbits)? as usize;
            let ang = br.read_bits(cbits)? as usize;
            if mag >= channels || ang >= channels || mag == ang {
                return Err(CodecError::invalid("invalid Vorbis coupling pair"));
            }
            couplings.push(Coupling { mag, ang });
        }
    }
    if br.read_bits(2)? != 0 {
        return Err(CodecError::invalid("nonzero Vorbis mapping reserved bits"));
    }
    let mut mux = vec![0usize; channels];
    if submaps > 1 {
        for m in &mut mux {
            *m = br.read_bits(4)? as usize;
            if *m >= submaps {
                return Err(CodecError::invalid("Vorbis mux index out of range"));
            }
        }
    }
    let mut submap_floor = Vec::with_capacity(submaps);
    let mut submap_residue = Vec::with_capacity(submaps);
    for _ in 0..submaps {
        let _ = br.read_bits(8)?; // discarded time config
        let fl = br.read_bits(8)? as usize;
        let rs = br.read_bits(8)? as usize;
        if fl >= fl_count || rs >= rs_count {
            return Err(CodecError::invalid("mapping floor/residue out of range"));
        }
        submap_floor.push(fl);
        submap_residue.push(rs);
    }
    Ok(Mapping { submaps, couplings, mux, submap_floor, submap_residue })
}

/// Evaluates Floor 0 LSP curve directly onto `out[0..half]`.
pub(crate) fn decode_floor0_curve(
    floor: &Floor,
    br: &mut VorbisBits<'_>,
    codebooks: &[Codebook],
    rate: u32,
    out: &mut [f32],
) -> Result<bool> {
    let Floor::Type0 { order, bark_map_size, amp_bits, amp_offset, books, .. } = floor else {
        return Ok(false);
    };
    let amp_raw = br.read_bits(*amp_bits)?;
    if amp_raw == 0 {
        return Ok(false);
    }
    let max_amp = ((1u32 << *amp_bits) - 1) as f32;
    let amp = amp_raw as f32 / max_amp * (*amp_offset);
    let book_idx = br.read_bits(ilog(books.len() as i32))? as usize;
    if book_idx >= books.len() {
        return Ok(false);
    }
    let cb = &codebooks[books[book_idx]];
    let mut coeffs = Vec::with_capacity(*order + cb.dims);
    let mut last = 0.0f32;
    let mut tmp = vec![0.0f32; cb.dims];
    while coeffs.len() < *order {
        let e = cb.decode_scalar(br)? as usize;
        cb.entry_vec(e, &mut tmp);
        for &v in &tmp {
            coeffs.push(v + last);
        }
        if let Some(&l) = coeffs.last() {
            last = l;
        }
    }
    coeffs.truncate(*order);
    let n = out.len();
    let bark = |f: f32| 13.1 * atan2(0.00074 * f, 1.0) + 2.24 * atan2(0.0000000185 * f * f, 1.0);
    let max_bark = bark(0.5 * rate as f32);
    for (i, dst) in out.iter_mut().enumerate() {
        let f = 0.5 * rate as f32 * i as f32 / n as f32;
        let omega = PI * (bark(f) / max_bark * (*bark_map_size as f32)).floor() / (*bark_map_size as f32);
        let cw = cos(omega);
        let (mut p, mut q) = (1.0f32, 1.0f32);
        let odd = order & 1 == 1;
        let mut j = 0usize;
        while j + 1 < *order {
            q *= 4.0 * (cos(coeffs[j]) - cw) * (cos(coeffs[j]) - cw);
            p *= 4.0 * (cos(coeffs[j + 1]) - cw) * (cos(coeffs[j + 1]) - cw);
            j += 2;
        }
        if odd {
            p *= 2.0 * (1.0 - cw * cw);
            q *= 2.0 * (1.0 + cw);
        } else {
            p *= 1.0 - cw;
            q *= 1.0 + cw;
        }
        let lin = (p + q).sqrt().max(1e-12);
        *dst = exp(0.115_129_25 * (amp / lin - *amp_offset));
    }
    let _ = sin(0.0);
    Ok(true)
}
