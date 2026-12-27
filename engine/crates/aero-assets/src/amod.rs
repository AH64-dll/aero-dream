//! Zero-rebuild cooked model (`AMOD`) binary format: GPU slices plus full scene metadata.
use crate::types::{AssetError, Result};
use aero_cluster::{Cluster, Vertex};
use aero_codec::{hash64, sha256};
use aero_math::{Vec3, Vec4};
use std::mem::size_of;

pub const AMOD_MAGIC: &[u8; 4] = b"AMOD";
pub const AMOD_VERSION: u32 = 2;
pub const AMOD_FLAG_MORPH_LEVEL0_ONLY: u32 = 1;
pub const AMOD_FLAG_FOLIAGE: u32 = 2;
pub(crate) const HEADER_LEN: usize = 64;
pub(crate) const SUMMARY_LEN: usize = 32;
pub(crate) const SECTION_COUNT: usize = 26;
pub(crate) const DIR_LEN: usize = HEADER_LEN + SUMMARY_LEN + SECTION_COUNT * 8; // 304 bytes
pub const NONE_U32: u32 = u32::MAX;

pub(crate) mod sec {
    pub const VERTICES: usize = 0;
    pub const CLUSTERS: usize = 1;
    pub const CORNERS: usize = 2;
    pub const TRIANGLES: usize = 3;
    pub const CLUSTER_MATS: usize = 4;
    pub const COLORS: usize = 5;
    pub const JOINTS: usize = 6;
    pub const WEIGHTS: usize = 7;
    pub const PARTS: usize = 8;
    pub const NODES: usize = 9;
    pub const NODE_CHILDREN: usize = 10;
    pub const SCENE_ROOTS: usize = 11;
    pub const RAW_MATRICES: usize = 12;
    pub const SKINS: usize = 13;
    pub const SKIN_JOINTS: usize = 14;
    pub const INVERSE_BIND: usize = 15;
    pub const MATERIALS: usize = 16;
    pub const TEX_NAMES: usize = 17;
    pub const MORPHS: usize = 18;
    pub const MORPH_DELTAS: usize = 19;
    pub const CLIPS: usize = 20;
    pub const CLIP_CHANNELS: usize = 21;
    pub const CLIP_TIMES: usize = 22;
    pub const CLIP_VALS: usize = 23;
    pub const MISSING_TEX: usize = 24;
    pub const STRINGS: usize = 25;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StrRef {
    pub offset: u32,
    pub len: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CookedPart {
    pub node_index: u32,
    pub material_index: u32,
    pub skin_index: u32,
    pub cluster_first: u32,
    pub cluster_count: u32,
    pub vertex_first: u32,
    pub vertex_count: u32,
    pub morph_first: u32,
    pub morph_count: u32,
    /// Bit 0 = flip_winding, Bit 1 = has_morphs (level 0 only), Bit 2 = is_foliage.
    pub flags: u32,
    pub name: StrRef,
    pub world_transform: [f32; 16],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CookedNode {
    pub parent: u32,
    pub child_first: u32,
    pub child_count: u32,
    pub mesh_index: u32,
    pub skin_index: u32,
    pub name: StrRef,
    pub raw_matrix_idx: u32,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CookedSkin {
    pub skeleton_node: u32,
    pub joint_first: u32,
    pub joint_count: u32,
    pub ibm_first: u32,
    pub ibm_count: u32,
    pub name: StrRef,
    pub pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CookedMaterial {
    pub base_color: [f32; 4],
    pub emissive: [f32; 3],
    pub emissive_strength: f32,
    pub metallic: f32,
    pub roughness: f32,
    pub alpha_cutoff: f32,
    pub clearcoat: f32,
    pub clearcoat_roughness: f32,
    pub transmission: f32,
    /// 0 = Opaque, 1 = Mask, 2 = Blend.
    pub alpha_mode: u32,
    /// Bit 0 = double_sided, Bit 1 = unlit.
    pub flags: u32,
    /// Indices into `tex_names()` (or `NONE_U32`): base, MR, normal, occlusion, emissive,
    /// transmission, clearcoat, clearcoat_roughness, clearcoat_normal.
    pub tex_slots: [u32; 9],
    pub name: StrRef,
    /// Soft fibres that shine at the edges, 0 to 1.
    pub fuzz: f32,
    /// How much light goes in and comes out elsewhere, 0 to 1.
    pub waxy: f32,
    /// How far the wind moves it, if it is leaves.
    pub sway: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CookedMorph {
    pub part_index: u32,
    pub delta_first: u32,
    pub delta_count: u32,
    pub default_weight: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CookedMorphDelta {
    pub vertex_id: u32,
    pub dpos: [f32; 3],
    pub dnorm: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CookedClip {
    pub name: StrRef,
    pub duration: f32,
    pub channel_first: u32,
    pub channel_count: u32,
    pub morph_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CookedChannel {
    pub target_node: u32,
    /// 0=T, 1=R, 2=S, 3=Weights.
    pub path: u8,
    /// 0=Linear, 1=Step, 2=CubicSpline.
    pub interp: u8,
    /// 0=Constant, 1=LinearEndpoints, 2=QuantizedKeys, 3=RawF32.
    pub mode: u8,
    pub pad: u8,
    pub key_count: u32,
    pub times_off: u32,
    pub vals_off: u32,
    pub val_bytes: u32,
}

/// Validated `AMOD` model buffer backed by a single aligned read with zero-rebuild GPU slices.
#[derive(Clone, Debug)]
pub struct CookedModelData {
    words: Vec<u64>,
    len: usize,
    pub version: u32,
    pub flags: u32,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    pub level_count: u32,
    pub triangle_count: u32,
    sections: [(usize, usize); SECTION_COUNT],
}

impl CookedModelData {
    /// Loads and verifies an `AMOD` file in one read directly into an 8-byte-aligned buffer.
    pub fn read_file(path: &std::path::Path, max_bytes: usize) -> Result<Self> {
        use std::io::Read;
        let mut f = std::fs::File::open(path).map_err(|e| {
            AssetError::new(format!("cannot open AMOD '{}': {e}", path.display()), "rebuild cache")
        })?;
        let meta = f.metadata().map_err(|e| {
            AssetError::new(format!("cannot stat AMOD '{}': {e}", path.display()), "rebuild cache")
        })?;
        let len = meta.len() as usize;
        if len > max_bytes || len < DIR_LEN {
            return Err(AssetError::new("AMOD size invalid or exceeds limit", "rebuild cache"));
        }
        let mut words = vec![0u64; (len + 7) / 8];
        let buf = unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr() as *mut u8, len) };
        f.read_exact(buf).map_err(|e| {
            AssetError::new(format!("cannot read AMOD '{}': {e}", path.display()), "rebuild cache")
        })?;
        Self::from_words(words, len)
    }

    /// Validates magic, version, total length, XXH64, SHA-256, and every section & index bound.
    pub fn from_bytes(raw: Vec<u8>) -> Result<Self> {
        let len = raw.len();
        let mut words = vec![0u64; (len + 7) / 8];
        if len > 0 {
            let dst = unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr() as *mut u8, len) };
            dst.copy_from_slice(&raw);
        }
        Self::from_words(words, len)
    }

    fn from_words(words: Vec<u64>, len: usize) -> Result<Self> {
        let bytes = unsafe { std::slice::from_raw_parts(words.as_ptr() as *const u8, len) };
        if bytes.len() < DIR_LEN || &bytes[0..4] != AMOD_MAGIC {
            return Err(err("bad AMOD magic or truncated header"));
        }
        let version = ru32(bytes, 4)?;
        if version != AMOD_VERSION {
            return Err(err(format!("unsupported AMOD version {version} (expected {AMOD_VERSION})")));
        }
        let flags = ru32(bytes, 8)?;
        if flags & !(AMOD_FLAG_MORPH_LEVEL0_ONLY | AMOD_FLAG_FOLIAGE) != 0 {
            return Err(err("unknown AMOD header flags"));
        }
        if ru32(bytes, 12)? != 0 {
            return Err(err("AMOD reserved header field must be zero"));
        }
        let total_len = ru64(bytes, 16)? as usize;
        if total_len != bytes.len() {
            return Err(err("AMOD length mismatch (truncated or trailing bytes)"));
        }
        let body = &bytes[HEADER_LEN..];
        let want64 = ru64(bytes, 24)?;
        if hash64(body) != want64 {
            return Err(err("AMOD hash64 mismatch (corrupted data)"));
        }
        if sha256(body) != bytes[32..64] {
            return Err(err("AMOD SHA-256 mismatch (corrupted data)"));
        }
        let bounds_min = Vec3::new(rf32(bytes, 64)?, rf32(bytes, 68)?, rf32(bytes, 72)?);
        let bounds_max = Vec3::new(rf32(bytes, 76)?, rf32(bytes, 80)?, rf32(bytes, 84)?);
        let level_count = ru32(bytes, 88)?;
        let triangle_count = ru32(bytes, 92)?;
        if !bounds_min.is_finite() || !bounds_max.is_finite() {
            return Err(err("AMOD bounds are non-finite"));
        }

        let elem_sizes = [
            size_of::<Vertex>(), size_of::<Cluster>(), 4, 4, 4, 4, 8, 8,
            size_of::<CookedPart>(), size_of::<CookedNode>(), 4, 4, 64,
            size_of::<CookedSkin>(), 4, 64, size_of::<CookedMaterial>(), size_of::<StrRef>(),
            size_of::<CookedMorph>(), size_of::<CookedMorphDelta>(),
            size_of::<CookedClip>(), size_of::<CookedChannel>(), 2, 1, size_of::<StrRef>(), 1,
        ];
        let mut sections = [(0usize, 0usize); SECTION_COUNT];
        for i in 0..SECTION_COUNT {
            let off = ru32(bytes, HEADER_LEN + SUMMARY_LEN + i * 8)? as usize;
            let cnt = ru32(bytes, HEADER_LEN + SUMMARY_LEN + i * 8 + 4)? as usize;
            let byte_len = cnt.checked_mul(elem_sizes[i]).ok_or_else(|| err("AMOD section overflow"))?;
            let end = off.checked_add(byte_len).ok_or_else(|| err("AMOD offset overflow"))?;
            if off < DIR_LEN || end > bytes.len() || (off & 15) != 0 {
                return Err(err(format!("AMOD section {i} out of bounds or unaligned")));
            }
            sections[i] = (off, cnt);
        }

        let out = Self {
            words, len, version, flags, bounds_min, bounds_max, level_count, triangle_count, sections,
        };
        out.validate_indices()?;
        Ok(out)
    }

    #[inline]
    pub fn raw_bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.words.as_ptr() as *const u8, self.len) }
    }

    pub fn vertices_bytes(&self) -> &[u8] { self.sec_bytes(sec::VERTICES, size_of::<Vertex>()) }
    pub fn clusters_bytes(&self) -> &[u8] { self.sec_bytes(sec::CLUSTERS, size_of::<Cluster>()) }
    pub fn corners_bytes(&self) -> &[u8] { self.sec_bytes(sec::CORNERS, 4) }
    pub fn triangles_bytes(&self) -> &[u8] { self.sec_bytes(sec::TRIANGLES, 4) }
    pub fn cluster_materials_bytes(&self) -> &[u8] { self.sec_bytes(sec::CLUSTER_MATS, 4) }
    pub fn colors_bytes(&self) -> &[u8] { self.sec_bytes(sec::COLORS, 4) }
    pub fn joints_bytes(&self) -> &[u8] { self.sec_bytes(sec::JOINTS, 8) }
    pub fn weights_bytes(&self) -> &[u8] { self.sec_bytes(sec::WEIGHTS, 8) }

    pub fn vertex_count(&self) -> usize { self.sections[sec::VERTICES].1 }
    pub fn cluster_count(&self) -> usize { self.sections[sec::CLUSTERS].1 }
    pub fn part_count(&self) -> usize { self.sections[sec::PARTS].1 }
    pub fn node_count(&self) -> usize { self.sections[sec::NODES].1 }
    pub fn skin_count(&self) -> usize { self.sections[sec::SKINS].1 }
    pub fn material_count(&self) -> usize { self.sections[sec::MATERIALS].1 }
    pub fn clip_count(&self) -> usize { self.sections[sec::CLIPS].1 }
    pub fn morph_count(&self) -> usize { self.sections[sec::MORPHS].1 }

    pub fn vertices(&self) -> &[Vertex] { self.sec_slice(sec::VERTICES) }
    pub fn clusters(&self) -> &[Cluster] { self.sec_slice(sec::CLUSTERS) }
    pub fn corners(&self) -> &[u32] { self.sec_slice(sec::CORNERS) }
    pub fn triangles(&self) -> &[u32] { self.sec_slice(sec::TRIANGLES) }
    pub fn cluster_materials(&self) -> &[u32] { self.sec_slice(sec::CLUSTER_MATS) }
    pub fn colors(&self) -> &[[u8; 4]] { self.sec_slice(sec::COLORS) }
    pub fn joints(&self) -> &[[u16; 4]] { self.sec_slice(sec::JOINTS) }
    pub fn weights(&self) -> &[[u16; 4]] { self.sec_slice(sec::WEIGHTS) }
    pub fn parts(&self) -> &[CookedPart] { self.sec_slice(sec::PARTS) }
    pub fn nodes(&self) -> &[CookedNode] { self.sec_slice(sec::NODES) }
    pub fn node_children(&self) -> &[u32] { self.sec_slice(sec::NODE_CHILDREN) }
    pub fn scene_roots(&self) -> &[u32] { self.sec_slice(sec::SCENE_ROOTS) }
    pub fn raw_matrices(&self) -> &[[f32; 16]] { self.sec_slice(sec::RAW_MATRICES) }
    pub fn skins(&self) -> &[CookedSkin] { self.sec_slice(sec::SKINS) }
    pub fn skin_joints(&self) -> &[u32] { self.sec_slice(sec::SKIN_JOINTS) }
    pub fn inverse_bind(&self) -> &[[f32; 16]] { self.sec_slice(sec::INVERSE_BIND) }
    pub fn materials(&self) -> &[CookedMaterial] { self.sec_slice(sec::MATERIALS) }
    pub fn tex_name_refs(&self) -> &[StrRef] { self.sec_slice(sec::TEX_NAMES) }
    pub fn morphs(&self) -> &[CookedMorph] { self.sec_slice(sec::MORPHS) }
    pub fn morph_deltas(&self) -> &[CookedMorphDelta] { self.sec_slice(sec::MORPH_DELTAS) }
    pub fn clips(&self) -> &[CookedClip] { self.sec_slice(sec::CLIPS) }
    pub fn clip_channels(&self) -> &[CookedChannel] { self.sec_slice(sec::CLIP_CHANNELS) }
    pub fn clip_times(&self) -> &[u16] { self.sec_slice(sec::CLIP_TIMES) }
    pub fn clip_vals(&self) -> &[u8] { self.sec_slice(sec::CLIP_VALS) }
    pub fn missing_texture_refs(&self) -> &[StrRef] { self.sec_slice(sec::MISSING_TEX) }

    pub fn string(&self, r: StrRef) -> &str {
        let (off, _) = self.sections[sec::STRINGS];
        let s = off + r.offset as usize;
        let e = s + r.len as usize;
        std::str::from_utf8(&self.raw_bytes()[s..e]).unwrap_or("")
    }

    pub fn texture_name(&self, index: u32) -> Option<&str> {
        self.tex_name_refs().get(index as usize).map(|&r| self.string(r))
    }

    pub fn missing_textures(&self) -> Vec<&str> {
        self.missing_texture_refs().iter().map(|&r| self.string(r)).collect()
    }

    /// Samples a cooked clip channel at `time` (seconds) into a `[f32; 4]` value.
    pub fn sample_channel(&self, clip_idx: usize, ch_idx: usize, time: f32) -> Option<Vec4> {
        let clip = self.clips().get(clip_idx)?;
        let ch = self.clip_channels().get(clip.channel_first as usize + ch_idx)?;
        crate::amod_clip::sample_cooked_channel(self, clip, ch, time)
    }

    /// Like `sample_channel`, for any number of values.
    pub fn sample_channel_into(&self, clip: usize, channel: usize, time: f32, out: &mut Vec<f32>) -> Option<usize> {
        let clip = self.clips().get(clip)?;
        let ch = self.clip_channels().get(clip.channel_first as usize + channel)?;
        crate::amod_clip::sample_into(self, clip, ch, time, out)
    }

    fn sec_bytes(&self, i: usize, elem: usize) -> &[u8] {
        let (off, cnt) = self.sections[i];
        &self.raw_bytes()[off..off + cnt * elem]
    }

    fn sec_slice<T: Copy>(&self, i: usize) -> &[T] {
        let (off, cnt) = self.sections[i];
        if cnt == 0 {
            return &[];
        }
        // Sound: validated alignment (`off` is 16-byte aligned, `words` is 8-byte aligned) and bounds.
        let ptr = unsafe { self.raw_bytes().as_ptr().add(off) as *const T };
        unsafe { std::slice::from_raw_parts(ptr, cnt) }
    }

    fn validate_indices(&self) -> Result<()> {
        let nv = self.vertex_count();
        let nc = self.corners().len();
        let nt = self.triangles().len();
        let ncl = self.cluster_count();
        let str_len = self.sections[sec::STRINGS].1;
        let bytes = self.raw_bytes();
        let check_str = |r: StrRef| -> Result<()> {
            let s = r.offset as usize;
            let e = s.checked_add(r.len as usize).ok_or_else(|| err("AMOD string overflow"))?;
            if e > str_len {
                return Err(err("AMOD string out of bounds"));
            }
            let base = self.sections[sec::STRINGS].0;
            std::str::from_utf8(&bytes[base + s..base + e]).map_err(|_| err("AMOD bad UTF-8"))?;
            Ok(())
        };
        if self.cluster_materials().len() != ncl {
            return Err(err("AMOD cluster_materials count mismatch"));
        }
        if !self.colors().is_empty() && self.colors().len() != nv {
            return Err(err("AMOD colors count mismatch"));
        }
        if !self.joints().is_empty() && (self.joints().len() != nv || self.weights().len() != nv) {
            return Err(err("AMOD skin attribute count mismatch"));
        }
        for c in self.clusters() {
            let vf = c.first_vertex as usize;
            let tf = c.first_triangle as usize;
            if vf.checked_add(c.vertices as usize).is_none_or(|e| e > nc) {
                return Err(err("AMOD cluster corner span invalid"));
            }
            if tf.checked_add(c.triangles as usize).is_none_or(|e| e > nt) {
                return Err(err("AMOD cluster triangle span invalid"));
            }
        }
        for &v in self.corners() {
            if v as usize >= nv {
                return Err(err("AMOD corner vertex index invalid"));
            }
        }
        for p in self.parts() {
            check_str(p.name)?;
            check_range(p.cluster_first, p.cluster_count, ncl, "part clusters")?;
            check_range(p.vertex_first, p.vertex_count, nv, "part vertices")?;
            check_range(p.morph_first, p.morph_count, self.morph_count(), "part morphs")?;
            if p.material_index != NONE_U32 && p.material_index as usize >= self.material_count() {
                return Err(err("AMOD part material index invalid"));
            }
            if p.skin_index != NONE_U32 && p.skin_index as usize >= self.skin_count() {
                return Err(err("AMOD part skin index invalid"));
            }
        }
        for n in self.nodes() {
            check_str(n.name)?;
            check_range(n.child_first, n.child_count, self.node_children().len(), "node children")?;
            if n.raw_matrix_idx != NONE_U32 && n.raw_matrix_idx as usize >= self.raw_matrices().len() {
                return Err(err("AMOD node matrix index invalid"));
            }
        }
        for &r in self.scene_roots() {
            if r as usize >= self.node_count() {
                return Err(err("AMOD scene root invalid"));
            }
        }
        for &ch in self.node_children() {
            if ch as usize >= self.node_count() {
                return Err(err("AMOD node child invalid"));
            }
        }
        for s in self.skins() {
            check_str(s.name)?;
            check_range(s.joint_first, s.joint_count, self.skin_joints().len(), "skin joints")?;
            check_range(s.ibm_first, s.ibm_count, self.inverse_bind().len(), "skin ibm")?;
        }
        for m in self.materials() {
            check_str(m.name)?;
            for &ts in &m.tex_slots {
                if ts != NONE_U32 && ts as usize >= self.tex_name_refs().len() {
                    return Err(err("AMOD material tex slot invalid"));
                }
            }
        }
        for &r in self.tex_name_refs() {
            check_str(r)?;
        }
        for &r in self.missing_texture_refs() {
            check_str(r)?;
        }
        for mo in self.morphs() {
            if mo.part_index as usize >= self.part_count() {
                return Err(err("AMOD morph part invalid"));
            }
            check_range(mo.delta_first, mo.delta_count, self.morph_deltas().len(), "morph deltas")?;
        }
        for cl in self.clips() {
            check_str(cl.name)?;
            check_range(cl.channel_first, cl.channel_count, self.clip_channels().len(), "clip channels")?;
        }
        for ch in self.clip_channels() {
            if ch.target_node as usize >= self.node_count() {
                return Err(err("AMOD clip target node invalid"));
            }
            check_range(ch.times_off, ch.key_count, self.clip_times().len(), "clip times")?;
            check_range(ch.vals_off, ch.val_bytes, self.clip_vals().len(), "clip vals")?;
        }
        Ok(())
    }
}

fn check_range(first: u32, count: u32, max: usize, label: &str) -> Result<()> {
    let f = first as usize;
    let e = f.checked_add(count as usize).ok_or_else(|| err(format!("AMOD {label} overflow")))?;
    if e > max {
        return Err(err(format!("AMOD {label} out of bounds")));
    }
    Ok(())
}

fn err(msg: impl Into<String>) -> AssetError {
    AssetError::new(msg, "re-cook the model from source")
}

fn ru32(b: &[u8], o: usize) -> Result<u32> {
    let s = b.get(o..o + 4).ok_or_else(|| err("AMOD truncated u32"))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn ru64(b: &[u8], o: usize) -> Result<u64> {
    let s = b.get(o..o + 8).ok_or_else(|| err("AMOD truncated u64"))?;
    Ok(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}
fn rf32(b: &[u8], o: usize) -> Result<f32> {
    let v = f32::from_bits(ru32(b, o)?);
    if v.is_finite() { Ok(v) } else { Err(err("AMOD non-finite header float")) }
}
