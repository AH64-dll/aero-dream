//! Quadric plane accumulator, heap ordering, and attribute-aware edge-collapse costs.
use crate::types::Vertex;
use aero_math::{Vec2, Vec3, Vec4};
use std::cmp::Ordering;

pub(crate) struct GroupAttrs<'a> {
    pub positions: &'a [Vec3],
    pub normals: &'a [Vec3],
    pub uvs: &'a [Vec2],
    pub colors: &'a [Vec4],
    pub joints: &'a [[u16; 4]],
    pub weights: &'a [Vec4],
    pub is_seam: &'a [bool],
    pub places: &'a [u32],
    pub pasts: &'a Pasts,
}

/// The past of each place that stands for more than itself.
#[derive(Default)]
pub(crate) struct Pasts {
    /// For each place one more than its number in `all`, or 0.
    pub number: Vec<u32>,
    pub all: Vec<Past>,
}

impl Pasts {
    pub fn of(&self, place: u32, at: Vec3) -> Past {
        match self.number.get(place as usize) {
            Some(n) if *n > 0 => self.all[*n as usize - 1],
            _ => Past::new(at),
        }
    }

    /// Two groups may both have something for a place on their border.
    pub fn add(&mut self, place: u32, at: Vec3, past: &Past) {
        if self.number.len() <= place as usize {
            self.number.resize(place as usize + 1, 0);
        }
        match self.number[place as usize] {
            0 => {
                self.all.push(*past);
                self.number[place as usize] = self.all.len() as u32;
            }
            n => self.all[n as usize - 1] = self.all[n as usize - 1].with(past, &[], at),
        }
    }
}

#[derive(Default, Clone)]
pub(crate) struct GroupNewVerts {
    pub vertices: Vec<Vertex>,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub colors: Vec<Vec4>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<Vec4>,
    pub places: Vec<u32>,
    pub is_seam: Vec<bool>,
}

#[derive(Clone)]
pub(crate) struct SimplifyOut {
    pub triangles: Vec<[u32; 3]>,
    pub new_verts: GroupNewVerts,
    pub error: f32,
    /// Whether nothing was left to try, so that a greater limit gives the same again.
    pub is_stuck: bool,
    /// What places stand for now.
    pub pasts: Vec<(u32, Past)>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Planes {
    pub sums: [f64; 10],
    pub weight: f64,
}

impl Planes {
    #[inline]
    pub fn add(&mut self, n: Vec3, p: Vec3, w: f32) {
        let (x, y, z) = (n.x as f64, n.y as f64, n.z as f64);
        let d = -(x * p.x as f64 + y * p.y as f64 + z * p.z as f64);
        let wf = w as f64;
        self.sums[0] += x * x * wf;
        self.sums[1] += x * y * wf;
        self.sums[2] += x * z * wf;
        self.sums[3] += x * d * wf;
        self.sums[4] += y * y * wf;
        self.sums[5] += y * z * wf;
        self.sums[6] += y * d * wf;
        self.sums[7] += z * z * wf;
        self.sums[8] += z * d * wf;
        self.sums[9] += d * d * wf;
        self.weight += wf;
    }

    #[inline]
    pub fn with(mut self, o: Planes) -> Planes {
        for i in 0..10 {
            self.sums[i] += o.sums[i];
        }
        self.weight += o.weight;
        self
    }

    #[inline]
    pub fn dist2(self, p: Vec3) -> f64 {
        if self.weight <= 0.0 {
            return 0.0;
        }
        let (x, y, z) = (p.x as f64, p.y as f64, p.z as f64);
        let s = self.sums;
        let sum = s[0] * x * x + s[4] * y * y + s[7] * z * z + s[9]
            + 2.0 * (s[1] * x * y + s[2] * x * z + s[3] * x + s[5] * y * z + s[6] * y + s[8] * z);
        (sum / self.weight).max(0.0)
    }

    pub fn solve_optimal(self, fallback: Vec3) -> Option<Vec3> {
        if self.weight <= 1e-12 {
            return None;
        }
        let s = self.sums;
        let reg = 1e-4 * self.weight;
        let a = [
            [s[0] + reg, s[1], s[2]],
            [s[1], s[4] + reg, s[5]],
            [s[2], s[5], s[7] + reg],
        ];
        let b = [
            -s[3] + reg * fallback.x as f64,
            -s[6] + reg * fallback.y as f64,
            -s[8] + reg * fallback.z as f64,
        ];
        let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
            - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
            + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
        if det.abs() < 1e-18 * self.weight * self.weight * self.weight {
            return None;
        }
        let inv = 1.0 / det;
        let x = (b[0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
            - a[0][1] * (b[1] * a[2][2] - a[1][2] * b[2])
            + a[0][2] * (b[1] * a[2][1] - a[1][1] * b[2]))
            * inv;
        let y = (a[0][0] * (b[1] * a[2][2] - a[1][2] * b[2])
            - b[0] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
            + a[0][2] * (a[1][0] * b[2] - b[1] * a[2][0]))
            * inv;
        let z = (a[0][0] * (a[1][1] * b[2] - b[1] * a[2][1])
            - a[0][1] * (a[1][0] * b[2] - b[1] * a[2][0])
            + b[0] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]))
            * inv;
        let out = Vec3::new(x as f32, y as f32, z as f32);
        out.is_finite().then_some(out)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct HeapItem {
    pub cost: f64,
    pub from: u32,
    pub to: u32,
    pub v_from: u32,
    pub v_to: u32,
    /// Whether the cost knows how far the surface goes from where it was.
    pub is_measured: bool,
}

impl PartialEq for HeapItem {
    fn eq(&self, other: &Self) -> bool {
        self.cost.to_bits() == other.cost.to_bits()
            && self.from == other.from
            && self.to == other.to
    }
}
impl Eq for HeapItem {}
impl PartialOrd for HeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for HeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.from.cmp(&self.from))
            .then_with(|| other.to.cmp(&self.to))
    }
}

const MOST_PAST: usize = 4;

/// Where the surface was that a place stands for now: the points that are farthest from it. The sums of planes are
/// means, and don't see that the end of a thin leg is gone.
#[derive(Clone, Copy)]
pub(crate) struct Past {
    pub points: [Vec3; MOST_PAST],
    pub count: usize,
}

impl Past {
    pub fn new(p: Vec3) -> Past {
        Past { points: [p; MOST_PAST], count: 1 }
    }

    /// The square of the greatest distance to some triangles around `at`.
    pub fn away2(&self, ring: &[[Vec3; 3]], at: Vec3) -> f32 {
        self.points[..self.count].iter().map(|p| near2(*p, ring, at)).fold(0.0, f32::max)
    }

    /// Of both, those that matter most.
    pub fn with(&self, other: &Past, ring: &[[Vec3; 3]], at: Vec3) -> Past {
        let mut out = *self;
        if self.count + other.count <= MOST_PAST {
            out.points[self.count..self.count + other.count].copy_from_slice(&other.points[..other.count]);
            out.count += other.count;
            return out;
        }
        let mut all = [(0.0, Vec3::ZERO); MOST_PAST * 2];
        let points = self.points[..self.count].iter().chain(&other.points[..other.count]);
        all.iter_mut().zip(points).for_each(|(to, p)| *to = (near2(*p, ring, at), *p));
        let all = &mut all[..self.count + other.count];
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        out.count = MOST_PAST;
        out.points.iter_mut().zip(all).for_each(|(to, p)| *to = p.1);
        out
    }
}

fn near2(p: Vec3, ring: &[[Vec3; 3]], at: Vec3) -> f32 {
    ring.iter().map(|t| away2(p, t)).fold(if ring.is_empty() { (p - at).length_squared() } else { f32::MAX }, f32::min)
}

/// The square of the distance between a point and a triangle.
pub(crate) fn away2(p: Vec3, [a, b, c]: &[Vec3; 3]) -> f32 {
    let line = |u: Vec3, v: Vec3| {
        let t = ((p - u).dot(v - u) / (v - u).length_squared().max(1e-20)).clamp(0.0, 1.0);
        (u + (v - u) * t - p).length_squared()
    };
    let n = (*b - *a).cross(*c - *a);
    let is_over = |u: &Vec3, v: &Vec3| (*v - *u).cross(p - *u).dot(n) >= 0.0;
    if is_over(a, b) && is_over(b, c) && is_over(c, a) {
        let d = (p - *a).dot(n);
        return d * d / n.length_squared().max(1e-30);
    }
    line(*a, *b).min(line(*b, *c)).min(line(*c, *a))
}

pub(crate) struct PlaceData {
    pub past: Past,
    pub pos: Vec3,
    pub planes: Planes,
    pub vol_grad: Vec3,
    pub area: f32,
    pub locked: bool,
    pub seam: bool,
    pub version: u32,
}

#[inline]
pub(crate) fn attr_pos(v: u32, base: u32, attrs: &GroupAttrs<'_>, nv: &GroupNewVerts) -> Vec3 {
    if v >= base { nv.positions[(v - base) as usize] } else { attrs.positions[v as usize] }
}
#[inline]
pub(crate) fn attr_norm(v: u32, base: u32, attrs: &GroupAttrs<'_>, nv: &GroupNewVerts) -> Vec3 {
    if v >= base { nv.normals[(v - base) as usize] } else { attrs.normals[v as usize] }
}
#[inline]
pub(crate) fn attr_uv(v: u32, base: u32, attrs: &GroupAttrs<'_>, nv: &GroupNewVerts) -> Vec2 {
    if v >= base { nv.uvs[(v - base) as usize] } else { attrs.uvs[v as usize] }
}
#[inline]
pub(crate) fn attr_col(v: u32, base: u32, attrs: &GroupAttrs<'_>, nv: &GroupNewVerts) -> Vec4 {
    if attrs.colors.is_empty() {
        return Vec4::ONE;
    }
    if v >= base { nv.colors[(v - base) as usize] } else { attrs.colors[v as usize] }
}
#[inline]
pub(crate) fn attr_skin(
    v: u32,
    base: u32,
    attrs: &GroupAttrs<'_>,
    nv: &GroupNewVerts,
) -> ([u16; 4], Vec4) {
    if attrs.joints.is_empty() {
        return ([0; 4], Vec4::new(1.0, 0.0, 0.0, 0.0));
    }
    if v >= base {
        let k = (v - base) as usize;
        (nv.joints[k], nv.weights[k])
    } else {
        (attrs.joints[v as usize], attrs.weights[v as usize])
    }
}

pub(crate) fn eval_edge_cost(
    from: u32,
    to: u32,
    base: u32,
    area_scale: f32,
    attrs: &GroupAttrs<'_>,
    nv: &GroupNewVerts,
    places: &[PlaceData],
    tris: &[[(u32, u32); 3]],
    alive: &[bool],
    adj: &[Vec<u32>],
) -> Option<f64> {
    let pf = &places[from as usize];
    let pt = &places[to as usize];
    if pf.locked {
        return None;
    }
    // Each vertex at `from` becomes one at `to`: the one along the edge, or else, where an edge is hard or a picture
    // has its border, the one that looks most like it.
    let elen = pf.pos.distance(pt.pos).max(1e-6) as f64;
    let looks = |vf: u32, vt: u32, is_along: bool| {
        let ndiff = (1.0 - attr_norm(vf, base, attrs, nv).dot(attr_norm(vt, base, attrs, nv))).max(0.0) as f64;
        // The wrong part of a picture on a few triangles is as bad as something of half their size.
        let has_uv = attr_uv(vf, base, attrs, nv) != attr_uv(vt, base, attrs, nv);
        let uv = if is_along || !has_uv { 0.0 } else { 0.25 };
        let color = if attrs.colors.is_empty() { 0.0 } else { unlike(attr_col(vf, base, attrs, nv), attr_col(vt, base, attrs, nv)) };
        let skin = if attrs.joints.is_empty() {
            0.0
        } else {
            let ((ja, wa), (jb, wb)) = (attr_skin(vf, base, attrs, nv), attr_skin(vt, base, attrs, nv));
            skin_diff(ja, wa, jb, wb) as f64 * 0.25
        };
        (ndiff * NORMALS).powi(2) + uv + color + skin
    };
    let mut worst: Option<f64> = None;
    if pf.seam {
        let mut seen = [u32::MAX; 8];
        let mut count = 0;
        for &ti in adj[from as usize].iter().filter(|t| alive[**t as usize]) {
            let Some(vf) = tris[ti as usize].iter().find(|c| c.1 == from).map(|c| c.0) else { continue };
            if seen[..count].contains(&vf) || count == seen.len() {
                continue;
            }
            seen[count] = vf;
            count += 1;
            let (vt, is_along) = partner(vf, from, to, base, attrs, nv, tris, alive, adj)?;
            let looks = looks(vf, vt, is_along);
            worst = Some(worst.map_or(looks, |w: f64| w.max(looks)));
        }
    } else {
        // Only one vertex, and an edge joins it to `to`.
        for &ti in adj[from as usize].iter().filter(|t| alive[**t as usize]) {
            let t = &tris[ti as usize];
            if let (Some(vf), Some(vt)) = (t.iter().find(|c| c.1 == from), t.iter().find(|c| c.1 == to)) {
                worst = Some(looks(vf.0, vt.0, true));
                break;
            }
        }
    }
    let target_pos = pt.pos;
    let geo = pf.planes.with(pt.planes).dist2(target_pos);
    let dv = (target_pos - pf.pos).dot(pf.vol_grad).abs();
    let vol_err = ((dv / pf.area.max(area_scale * 0.01)) as f64 * 1.2).powi(2);
    let cost = geo + worst? * elen * elen + vol_err;
    cost.is_finite().then_some(cost)
}

/// How bad it is that a corner takes another one's colour. Low numbers in the last part are names of surfaces: nothing lies
/// between two of them.
fn unlike(a: Vec4, b: Vec4) -> f64 {
    let sheet = |v: f32| Some((v * 255.0).round()).filter(|n| *n < 32.0).unwrap_or(0.0);
    if sheet(a.w) != sheet(b.w) { 1e12 } else { (a - b).length_squared() as f64 }
}

/// What a normal that turns by 90 degrees along an edge is as bad as, in lengths of the edge.
const NORMALS: f64 = 0.6;

/// What the vertex `vf` at `from` becomes at `to`, and whether an edge joins the two.
#[allow(clippy::too_many_arguments)]
pub(crate) fn partner(
    vf: u32, from: u32, to: u32, base: u32, attrs: &GroupAttrs<'_>, nv: &GroupNewVerts, tris: &[[(u32, u32); 3]], alive: &[bool], adj: &[Vec<u32>],
) -> Option<(u32, bool)> {
    for &ti in adj[from as usize].iter().filter(|t| alive[**t as usize]) {
        let t = &tris[ti as usize];
        if let (true, Some(ct)) = (t.iter().any(|c| c.0 == vf && c.1 == from), t.iter().find(|c| c.1 == to)) {
            return Some((ct.0, true));
        }
    }
    let (normal, uv) = (attr_norm(vf, base, attrs, nv), attr_uv(vf, base, attrs, nv));
    let like = |v: u32| attr_norm(v, base, attrs, nv).dot(normal) - (attr_uv(v, base, attrs, nv) - uv).length().min(1.0);
    let mut best: Option<(f32, u32)> = None;
    for &ti in adj[to as usize].iter().filter(|t| alive[**t as usize]) {
        let Some(ct) = tris[ti as usize].iter().find(|c| c.1 == to) else { continue };
        let own = like(ct.0);
        if best.is_none_or(|b| own > b.0 || (own == b.0 && ct.0 < b.1)) {
            best = Some((own, ct.0));
        }
    }
    best.map(|b| (b.1, false))
}

pub(crate) fn skin_diff(ja: [u16; 4], wa: Vec4, jb: [u16; 4], wb: Vec4) -> f32 {
    let aw = wa.to_array();
    let bw = wb.to_array();
    let mut diff = 0.0f32;
    for i in 0..4 {
        if aw[i] <= 0.0 {
            continue;
        }
        let mut match_w = 0.0f32;
        for k in 0..4 {
            if jb[k] == ja[i] {
                match_w += bw[k];
            }
        }
        diff += (aw[i] - match_w).abs();
    }
    diff.min(1.0)
}

pub(crate) fn blend_skin(ja: [u16; 4], wa: Vec4, jb: [u16; 4], wb: Vec4, w_to: f32) -> ([u16; 4], Vec4) {
    let mut acc: Vec<(u16, f32)> = Vec::with_capacity(8);
    let mut add = |j: u16, w: f32| {
        if w <= 0.0 {
            return;
        }
        if let Some(e) = acc.iter_mut().find(|e| e.0 == j) {
            e.1 += w;
        } else {
            acc.push((j, w));
        }
    };
    let aw = wa.to_array();
    let bw = wb.to_array();
    for i in 0..4 {
        add(ja[i], aw[i] * (1.0 - w_to));
        add(jb[i], bw[i] * w_to);
    }
    acc.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    acc.truncate(4);
    let sum: f32 = acc.iter().map(|e| e.1).sum();
    let mut oj = [0u16; 4];
    let mut ow = [0.0f32; 4];
    if sum > 0.0 {
        for (i, &(j, w)) in acc.iter().enumerate() {
            oj[i] = j;
            ow[i] = w / sum;
        }
    } else {
        ow[0] = 1.0;
    }
    (oj, Vec4::from_array(ow))
}

pub(crate) fn pop_new_vert(nv: &mut GroupNewVerts, has_colors: bool, has_skin: bool) {
    nv.vertices.pop();
    nv.positions.pop();
    nv.normals.pop();
    nv.uvs.pop();
    nv.places.pop();
    nv.is_seam.pop();
    if has_colors {
        nv.colors.pop();
    }
    if has_skin {
        nv.joints.pop();
        nv.weights.pop();
    }
}
