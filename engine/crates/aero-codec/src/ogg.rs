//! Ogg container reader and Vorbis I audio decoder (whole-file and streaming).
use crate::error::{CodecError, Result};
use crate::image::AudioBuffer;
use crate::vorbis_bits::{ilog, VorbisBits};
use crate::vorbis_decode::{decode_floor1_curve, decode_residue};
use crate::vorbis_setup::{decode_floor0_curve, parse_ident, parse_setup, Floor, VorbisHeader};

const OGG_CRC_POLY: u32 = 0x04C1_1DB7;

const fn make_ogg_crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut r = (i as u32) << 24;
        let mut b = 0;
        while b < 8 {
            if (r & 0x8000_0000) != 0 {
                r = (r << 1) ^ OGG_CRC_POLY;
            } else {
                r <<= 1;
            }
            b += 1;
        }
        t[i] = r;
        i += 1;
    }
    t
}

const OGG_CRC_TABLE: [u32; 256] = make_ogg_crc_table();

fn ogg_crc(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc = (crc << 8) ^ OGG_CRC_TABLE[((crc >> 24) as u8 ^ b) as usize];
    }
    crc
}

/// Decodes an entire Ogg Vorbis stream into interleaved f32 PCM samples.
pub fn decode_ogg_vorbis(input: &[u8], max_bytes: usize) -> Result<AudioBuffer> {
    let mut stream = OggVorbisStream::new();
    stream.push(input)?;
    let mut samples = Vec::new();
    let mut chunk = vec![0.0f32; 4096];
    loop {
        let n = stream.read_samples(&mut chunk)?;
        if n == 0 {
            break;
        }
        let next_bytes = (samples.len() + n).checked_mul(4)
            .ok_or_else(|| CodecError::limit("Ogg Vorbis output overflow"))?;
        if next_bytes > max_bytes {
            return Err(CodecError::limit("Ogg Vorbis output exceeds limit"));
        }
        samples.extend_from_slice(&chunk[..n]);
    }
    let header = stream.header.ok_or_else(|| CodecError::invalid("missing Vorbis headers"))?;
    Ok(AudioBuffer {
        sample_rate: header.sample_rate,
        channels: header.channels as u16,
        samples,
    })
}

/// Incremental streaming Ogg Vorbis I decoder.
pub struct OggVorbisStream {
    raw: Vec<u8>,
    raw_pos: usize,
    cur_pkt: Vec<u8>,
    pkt_queue: Vec<(Vec<u8>, Option<i64>)>,
    ident: Option<(usize, u32, usize, usize)>,
    saw_comment: bool,
    header: Option<VorbisHeader>,
    prev_pcm: Vec<Vec<f32>>,
    prev_block_flag: bool,
    have_prev: bool,
    out_buf: Vec<f32>,
    out_pos: usize,
    total_written: i64,
    eos: bool,
    serial: Option<u32>,
}

impl Default for OggVorbisStream {
    fn default() -> Self {
        Self::new()
    }
}

impl OggVorbisStream {
    pub fn new() -> Self {
        Self {
            raw: Vec::new(),
            raw_pos: 0,
            cur_pkt: Vec::new(),
            pkt_queue: Vec::new(),
            ident: None,
            saw_comment: false,
            header: None,
            prev_pcm: Vec::new(),
            prev_block_flag: false,
            have_prev: false,
            out_buf: Vec::new(),
            out_pos: 0,
            total_written: 0,
            eos: false,
            serial: None,
        }
    }

    pub fn sample_rate(&self) -> Option<u32> {
        self.header.as_ref().map(|h| h.sample_rate).or_else(|| self.ident.map(|i| i.1))
    }

    pub fn channels(&self) -> Option<u16> {
        self.header.as_ref().map(|h| h.channels as u16).or_else(|| self.ident.map(|i| i.0 as u16))
    }

    pub fn is_finished(&self) -> bool {
        self.eos && self.pkt_queue.is_empty() && self.out_pos >= self.out_buf.len()
    }

    /// Feeds additional Ogg bytes into the streaming decoder.
    pub fn push(&mut self, bytes: &[u8]) -> Result<()> {
        if self.raw_pos > 0 && self.raw_pos >= self.raw.len() {
            self.raw.clear();
            self.raw_pos = 0;
        }
        self.raw.extend_from_slice(bytes);
        self.parse_pages()?;
        Ok(())
    }

    /// Reads up to `dst.len()` interleaved f32 samples, returning the number produced.
    pub fn read_samples(&mut self, dst: &mut [f32]) -> Result<usize> {
        let mut written = 0usize;
        while written < dst.len() {
            if self.out_pos < self.out_buf.len() {
                let avail = self.out_buf.len() - self.out_pos;
                let take = avail.min(dst.len() - written);
                dst[written..written + take]
                    .copy_from_slice(&self.out_buf[self.out_pos..self.out_pos + take]);
                self.out_pos += take;
                written += take;
                continue;
            }
            self.out_buf.clear();
            self.out_pos = 0;
            if self.pkt_queue.is_empty() {
                break;
            }
            let (pkt, granule) = self.pkt_queue.remove(0);
            self.handle_packet(&pkt, granule)?;
        }
        Ok(written)
    }

    fn parse_pages(&mut self) -> Result<()> {
        while self.raw_pos + 27 <= self.raw.len() {
            let p = self.raw_pos;
            if &self.raw[p..p + 4] != b"OggS" {
                return Err(CodecError::invalid("bad Ogg page capture pattern").at(p));
            }
            if self.raw[p + 4] != 0 {
                return Err(CodecError::unsupported("unsupported Ogg stream version"));
            }
            let header_type = self.raw[p + 5];
            let granule = i64::from_le_bytes([
                self.raw[p + 6], self.raw[p + 7], self.raw[p + 8], self.raw[p + 9],
                self.raw[p + 10], self.raw[p + 11], self.raw[p + 12], self.raw[p + 13],
            ]);
            let serial = u32::from_le_bytes([
                self.raw[p + 14], self.raw[p + 15], self.raw[p + 16], self.raw[p + 17],
            ]);
            let want_crc = u32::from_le_bytes([
                self.raw[p + 22], self.raw[p + 23], self.raw[p + 24], self.raw[p + 25],
            ]);
            let nsegs = self.raw[p + 26] as usize;
            if p + 27 + nsegs > self.raw.len() {
                break;
            }
            let mut body_len = 0usize;
            for i in 0..nsegs {
                body_len += self.raw[p + 27 + i] as usize;
            }
            let page_end = p + 27 + nsegs + body_len;
            if page_end > self.raw.len() {
                break;
            }
            // Verify page CRC with checksum field zeroed.
            let mut page_copy = self.raw[p..page_end].to_vec();
            page_copy[22..26].fill(0);
            if ogg_crc(&page_copy) != want_crc {
                return Err(CodecError::checksum("Ogg page CRC mismatch").at(p));
            }
            if let Some(s) = self.serial {
                if s != serial {
                    self.raw_pos = page_end;
                    continue;
                }
            } else {
                self.serial = Some(serial);
            }
            let is_eos = (header_type & 0x04) != 0;
            let mut body_off = p + 27 + nsegs;
            let mut pkts_in_page: Vec<Vec<u8>> = Vec::new();
            for i in 0..nsegs {
                let slen = self.raw[p + 27 + i] as usize;
                self.cur_pkt.extend_from_slice(&self.raw[body_off..body_off + slen]);
                body_off += slen;
                if slen < 255 {
                    pkts_in_page.push(std::mem::take(&mut self.cur_pkt));
                }
            }
            let count = pkts_in_page.len();
            for (idx, pkt) in pkts_in_page.into_iter().enumerate() {
                let g = if is_eos && idx + 1 == count && granule >= 0 { Some(granule) } else { None };
                self.pkt_queue.push((pkt, g));
            }
            if is_eos {
                self.eos = true;
            }
            self.raw_pos = page_end;
        }
        Ok(())
    }

    fn handle_packet(&mut self, pkt: &[u8], eos_granule: Option<i64>) -> Result<()> {
        if self.ident.is_none() {
            self.ident = Some(parse_ident(pkt)?);
            return Ok(());
        }
        if !self.saw_comment {
            if pkt.len() < 7 || pkt[0] != 3 || &pkt[1..7] != b"vorbis" {
                return Err(CodecError::invalid("bad Vorbis comment header"));
            }
            self.saw_comment = true;
            return Ok(());
        }
        if self.header.is_none() {
            let (ch, sr, bs0, bs1) = self.ident.unwrap();
            let hdr = parse_setup(pkt, ch, sr, bs0, bs1)?;
            self.prev_pcm = vec![vec![0.0; bs1]; ch];
            self.header = Some(hdr);
            return Ok(());
        }
        if pkt.is_empty() {
            return Ok(());
        }
        let hdr = self.header.as_ref().unwrap();
        let mut br = VorbisBits::new(pkt);
        if br.read_bits(1)? != 0 {
            return Err(CodecError::invalid("Vorbis audio packet missing leading 0 bit"));
        }
        let mode_bits = ilog(hdr.modes.len() as i32 - 1);
        let mode_idx = br.read_bits(mode_bits)? as usize;
        let mode = hdr.modes.get(mode_idx).ok_or_else(|| CodecError::invalid("bad Vorbis mode index"))?;
        let bs_idx = if mode.blockflag { 1 } else { 0 };
        let n = hdr.bs[bs_idx];
        let half = n / 2;
        let prev_flag = if mode.blockflag { br.read_bits(1)? != 0 } else { false };
        let _next_flag = if mode.blockflag { br.read_bits(1)? != 0 } else { false };

        let mapping = &hdr.mappings[mode.mapping];
        let ch = hdr.channels;
        let mut no_residue = vec![false; ch];
        let mut floor_curves: Vec<Vec<f32>> = vec![vec![0.0; half]; ch];
        for c in 0..ch {
            let sub = mapping.mux[c];
            let fl = &hdr.floors[mapping.submap_floor[sub]];
            let active = match fl {
                Floor::Type0 { .. } => decode_floor0_curve(
                    fl, &mut br, &hdr.codebooks, hdr.sample_rate, &mut floor_curves[c],
                )?,
                Floor::Type1 { .. } => {
                    decode_floor1_curve(fl, &mut br, &hdr.codebooks, &mut floor_curves[c])?
                }
            };
            no_residue[c] = !active;
        }
        // Propagate coupling non-zero flags.
        for cp in &mapping.couplings {
            if !no_residue[cp.mag] || !no_residue[cp.ang] {
                no_residue[cp.mag] = false;
                no_residue[cp.ang] = false;
            }
        }
        let mut spec: Vec<Vec<f32>> = vec![vec![0.0; half]; ch];
        for s in 0..mapping.submaps {
            let mut sub_ch = Vec::new();
            for c in 0..ch {
                if mapping.mux[c] == s {
                    sub_ch.push(c);
                }
            }
            let res = &hdr.residues[mapping.submap_residue[s]];
            decode_residue(res, &hdr.codebooks, &mut br, &mut spec, &sub_ch, &no_residue, half)?;
        }
        // Inverse polar channel coupling.
        for cp in mapping.couplings.iter().rev() {
            for i in 0..half {
                let m = spec[cp.mag][i];
                let a = spec[cp.ang][i];
                let (nl, nr) = if m > 0.0 {
                    if a > 0.0 { (m, m - a) } else { (m + a, m) }
                } else if a > 0.0 {
                    (m, m + a)
                } else {
                    (m - a, m)
                };
                spec[cp.mag][i] = nl;
                spec[cp.ang][i] = nr;
            }
        }
        // Floor * residue -> IMDCT -> window & overlap-add.
        let imdct = &hdr.imdct[bs_idx];
        let mut cur_pcm: Vec<Vec<f32>> = vec![vec![0.0; n]; ch];
        for c in 0..ch {
            if !no_residue[c] {
                for i in 0..half {
                    spec[c][i] *= floor_curves[c][i];
                }
                imdct.transform(&spec[c], &mut cur_pcm[c]);
            }
        }
        if self.have_prev {
            let prev_n = hdr.bs[if self.prev_block_flag { 1 } else { 0 }];
            let (win_left_n, left_start, cur_left_start) = match (self.prev_block_flag, mode.blockflag) {
                (false, false) => (hdr.bs[0], 0, 0),
                (true, true) => (hdr.bs[1], 0, 0),
                (true, false) => (hdr.bs[0], (hdr.bs[1] - hdr.bs[0]) / 4, 0),
                (false, true) => (hdr.bs[0], 0, (hdr.bs[1] - hdr.bs[0]) / 4),
            };
            let _ = prev_flag;
            let ov_half = win_left_n / 2;
            let win_idx = if win_left_n == hdr.bs[1] { 1 } else { 0 };
            let win = &hdr.imdct[win_idx].window;
            let out_frames = (prev_n / 2 + n / 2) / 2;
            let _ = out_frames;
            // Lead zeros for long-to-short transition.
            if self.prev_block_flag && !mode.blockflag {
                for i in 0..left_start {
                    for c in 0..ch {
                        self.out_buf.push(self.prev_pcm[c][prev_n / 2 + i]);
                    }
                }
            }
            for i in 0..ov_half {
                let w_l = win[ov_half - 1 - i];
                let w_r = win[i];
                for c in 0..ch {
                    let s = self.prev_pcm[c][prev_n / 2 + left_start + i] * w_l
                        + cur_pcm[c][cur_left_start + i] * w_r;
                    self.out_buf.push(s);
                }
            }
            // Tail flat samples for short-to-long transition.
            if !self.prev_block_flag && mode.blockflag {
                let right_end = n / 2 - cur_left_start;
                for i in ov_half..right_end {
                    for c in 0..ch {
                        self.out_buf.push(cur_pcm[c][cur_left_start + i]);
                    }
                }
            }
            let produced = (self.out_buf.len() / ch) as i64;
            if let Some(g) = eos_granule {
                let allowed = (g - self.total_written).max(0);
                if produced > allowed {
                    self.out_buf.truncate(allowed as usize * ch);
                }
            }
            self.total_written += (self.out_buf.len() / ch) as i64;
        }
        self.prev_pcm = cur_pcm;
        self.prev_block_flag = mode.blockflag;
        self.have_prev = true;
        Ok(())
    }
}

