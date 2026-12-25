//! Procedural closed-manifold primitives with outward CCW winding, real-world UVs, and tangents.
use crate::mesh::ShapeMesh;
use crate::spline::Spline;
use crate::triangulate::{polygon_area2d, triangulate_with_holes};
use aero_math::{cos, sin, Vec2, Vec3, PI, TAU};
use std::collections::BTreeMap;

pub(crate) fn finalize(mut m: ShapeMesh, crease: Option<f32>, uv_metres: f32) -> ShapeMesh {
    if let Some(ang) = crease {
        m.recompute_normals_crease(ang);
    } else {
        m.recompute_normals();
    }
    m.apply_box_uvs(uv_metres);
    m.recompute_tangents();
    m
}

fn push_quad(m: &mut ShapeMesh, a: u32, b: u32, c: u32, d: u32) {
    m.indices.extend_from_slice(&[a, b, c, a, c, d]);
}

/// Box centered at origin with half-extents `half` and optional corner bevel radius `bevel`.
pub fn beveled_box(half: Vec3, bevel: f32, segs: usize) -> ShapeMesh {
    let hx = half.x.abs().max(1e-4);
    let hy = half.y.abs().max(1e-4);
    let hz = half.z.abs().max(1e-4);
    let r = bevel.max(0.0).min(hx.min(hy).min(hz) * 0.99);
    if r <= 1e-5 || segs == 0 {
        let mut m = ShapeMesh::new();
        let corners = [
            Vec3::new(-hx, -hy, hz), Vec3::new(hx, -hy, hz),
            Vec3::new(hx, hy, hz), Vec3::new(-hx, hy, hz),
            Vec3::new(-hx, -hy, -hz), Vec3::new(hx, -hy, -hz),
            Vec3::new(hx, hy, -hz), Vec3::new(-hx, hy, -hz),
        ];
        m.positions.extend_from_slice(&corners);
        // Outward CCW faces.
        push_quad(&mut m, 0, 1, 2, 3); // +Z
        push_quad(&mut m, 5, 4, 7, 6); // -Z
        push_quad(&mut m, 1, 5, 6, 2); // +X
        push_quad(&mut m, 4, 0, 3, 7); // -X
        push_quad(&mut m, 3, 2, 6, 7); // +Y
        push_quad(&mut m, 4, 5, 1, 0); // -Y
        return finalize(m, Some(0.5), 1.0);
    }
    // Rounded box = Minkowski sum of inner box (half - r) and sphere of radius r.
    // Build a welded 6-face grid concentrating `segs` strips near each border of width `r`.
    let n = segs.clamp(1, 16);
    let steps = 2 * n + 1;
    let inner = Vec3::new(hx - r, hy - r, hz - r);
    let mut m = ShapeMesh::new();
    let mut map: BTreeMap<(i64, i64, i64), u32> = BTreeMap::new();
    let axis_coord = |k: usize, h_in: f32| -> f32 {
        if k <= n {
            let a = (PI * 0.5) * (k as f32 / n as f32);
            -(h_in + r * cos(a))
        } else {
            let a = (PI * 0.5) * ((k - (n + 1)) as f32 / n as f32);
            h_in + r * sin(a)
        }
    };
    let mut add_vert = |p: Vec3| -> u32 {
        let clamped = Vec3::new(
            p.x.clamp(-inner.x, inner.x),
            p.y.clamp(-inner.y, inner.y),
            p.z.clamp(-inner.z, inner.z),
        );
        let dir = (p - clamped).normalize_or(Vec3::Y);
        let q = clamped + dir * r;
        let key = ((q.x * 1e5).round() as i64, (q.y * 1e5).round() as i64, (q.z * 1e5).round() as i64);
        *map.entry(key).or_insert_with(|| {
            let id = m.positions.len() as u32;
            m.positions.push(q);
            id
        })
    };
    // Build 6 faces using `(u_dir, v_dir, n_dir)` forming right-handed basis (u x v = n).
    let faces: [(Vec3, Vec3, Vec3, f32, f32, f32); 6] = [
        (Vec3::X, Vec3::Y, Vec3::Z, inner.x, inner.y, hz),
        (-Vec3::X, Vec3::Y, -Vec3::Z, inner.x, inner.y, hz),
        (-Vec3::Z, Vec3::Y, Vec3::X, inner.z, inner.y, hx),
        (Vec3::Z, Vec3::Y, -Vec3::X, inner.z, inner.y, hx),
        (Vec3::X, -Vec3::Z, Vec3::Y, inner.x, inner.z, hy),
        (Vec3::X, Vec3::Z, -Vec3::Y, inner.x, inner.z, hy),
    ];
    for (u_ax, v_ax, n_ax, hu, hv, fn_d) in faces {
        let mut grid = vec![0u32; (steps + 1) * (steps + 1)];
        for j in 0..=steps {
            let cv = axis_coord(j, hv);
            for i in 0..=steps {
                let cu = axis_coord(i, hu);
                grid[j * (steps + 1) + i] = add_vert(u_ax * cu + v_ax * cv + n_ax * fn_d);
            }
        }
        for j in 0..steps {
            for i in 0..steps {
                let a = grid[j * (steps + 1) + i];
                let b = grid[j * (steps + 1) + i + 1];
                let c = grid[(j + 1) * (steps + 1) + i + 1];
                let d = grid[(j + 1) * (steps + 1) + i];
                if a != b && b != c && c != a { m.indices.extend_from_slice(&[a, b, c]); }
                if a != c && c != d && d != a { m.indices.extend_from_slice(&[a, c, d]); }
            }
        }
    }
    finalize(m, Some(1.0), 1.0)
}

/// Geodesic icosphere centered at origin.
pub fn icosphere(radius: f32, subdiv: usize) -> ShapeMesh {
    let r = radius.abs().max(1e-4);
    let t = (1.0 + 5.0f32.sqrt()) * 0.5;
    let mut pos = vec![
        Vec3::new(-1.0, t, 0.0), Vec3::new(1.0, t, 0.0),
        Vec3::new(-1.0, -t, 0.0), Vec3::new(1.0, -t, 0.0),
        Vec3::new(0.0, -1.0, t), Vec3::new(0.0, 1.0, t),
        Vec3::new(0.0, -1.0, -t), Vec3::new(0.0, 1.0, -t),
        Vec3::new(t, 0.0, -1.0), Vec3::new(t, 0.0, 1.0),
        Vec3::new(-t, 0.0, -1.0), Vec3::new(-t, 0.0, 1.0),
    ];
    for p in &mut pos { *p = p.normalize(); }
    let mut tris: Vec<[u32; 3]> = vec![
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11],
        [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
        [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9],
        [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ];
    for _ in 0..subdiv.min(5) {
        let mut cache: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        let mut next = Vec::with_capacity(tris.len() * 4);
        let mut mid = |a: u32, b: u32| -> u32 {
            let key = if a < b { (a, b) } else { (b, a) };
            *cache.entry(key).or_insert_with(|| {
                let id = pos.len() as u32;
                pos.push(((pos[a as usize] + pos[b as usize]) * 0.5).normalize());
                id
            })
        };
        for &[a, b, c] in &tris {
            let (ab, bc, ca) = (mid(a, b), mid(b, c), mid(c, a));
            next.push([a, ab, ca]);
            next.push([b, bc, ab]);
            next.push([c, ca, bc]);
            next.push([ab, bc, ca]);
        }
        tris = next;
    }
    let mut m = ShapeMesh::new();
    m.positions = pos.into_iter().map(|p| p * r).collect();
    for [a, b, c] in tris { m.indices.extend_from_slice(&[a, b, c]); }
    m.recompute_normals();
    m.apply_box_uvs(1.0);
    m.recompute_tangents();
    m
}

/// Closed capsule along the Y axis with hemisphere radius `radius` and cylindrical height `body_height`.
pub fn capsule(radius: f32, body_height: f32, segs: usize, rings: usize) -> ShapeMesh {
    let r = radius.abs().max(1e-4);
    let hh = body_height.abs() * 0.5;
    let ns = segs.clamp(6, 128);
    let nr = rings.clamp(2, 32);
    let mut m = ShapeMesh::new();
    let bot_pole = 0u32;
    m.positions.push(Vec3::new(0.0, -(hh + r), 0.0));
    let mut row_ids = Vec::new();
    // South hemisphere rings (excluding pole).
    for k in 1..=nr {
        let phi = -PI * 0.5 + (PI * 0.5) * (k as f32 / nr as f32);
        let y = -hh + r * sin(phi);
        let rr = r * cos(phi);
        row_ids.push(push_ring(&mut m, y, rr, ns));
    }
    // North hemisphere rings (excluding pole).
    for k in 0..nr {
        let phi = (PI * 0.5) * (k as f32 / nr as f32);
        let y = hh + r * sin(phi);
        let rr = r * cos(phi);
        row_ids.push(push_ring(&mut m, y, rr, ns));
    }
    let top_pole = m.positions.len() as u32;
    m.positions.push(Vec3::new(0.0, hh + r, 0.0));
    connect_pole_bottom(&mut m, bot_pole, row_ids[0], ns);
    for w in row_ids.windows(2) {
        connect_rings(&mut m, w[0], w[1], ns);
    }
    connect_pole_top(&mut m, *row_ids.last().unwrap(), top_pole, ns);
    finalize(m, None, 1.0)
}

/// Closed cylinder centered at origin along Y.
pub fn cylinder(radius: f32, height: f32, segs: usize) -> ShapeMesh {
    let r = radius.abs().max(1e-4);
    let hh = height.abs().max(1e-4) * 0.5;
    let ns = segs.clamp(3, 128);
    let mut m = ShapeMesh::new();
    let bot_c = 0u32;
    m.positions.push(Vec3::new(0.0, -hh, 0.0));
    let bot_r = push_ring(&mut m, -hh, r, ns);
    let top_r = push_ring(&mut m, hh, r, ns);
    let top_c = m.positions.len() as u32;
    m.positions.push(Vec3::new(0.0, hh, 0.0));
    connect_pole_bottom(&mut m, bot_c, bot_r, ns);
    connect_rings(&mut m, bot_r, top_r, ns);
    connect_pole_top(&mut m, top_r, top_c, ns);
    finalize(m, Some(0.9), 1.0)
}

/// Closed cone centered at origin along Y (base at `-height/2`, apex at `+height/2`).
pub fn cone(radius: f32, height: f32, segs: usize) -> ShapeMesh {
    let r = radius.abs().max(1e-4);
    let hh = height.abs().max(1e-4) * 0.5;
    let ns = segs.clamp(3, 128);
    let mut m = ShapeMesh::new();
    let bot_c = 0u32;
    m.positions.push(Vec3::new(0.0, -hh, 0.0));
    let bot_r = push_ring(&mut m, -hh, r, ns);
    let apex = m.positions.len() as u32;
    m.positions.push(Vec3::new(0.0, hh, 0.0));
    connect_pole_bottom(&mut m, bot_c, bot_r, ns);
    connect_pole_top(&mut m, bot_r, apex, ns);
    finalize(m, Some(0.9), 1.0)
}

/// Closed torus in the XZ plane (Euler characteristic 0).
pub fn torus(major_r: f32, minor_r: f32, major_segs: usize, minor_segs: usize) -> ShapeMesh {
    let mr = major_r.abs().max(1e-3);
    let tr = minor_r.abs().max(1e-4).min(mr * 0.99);
    let maj = major_segs.clamp(6, 128);
    let min = minor_segs.clamp(4, 64);
    let mut m = ShapeMesh::new();
    for i in 0..maj {
        let u = TAU * i as f32 / maj as f32;
        let (cu, su) = (cos(u), sin(u));
        for j in 0..min {
            let v = TAU * j as f32 / min as f32;
            let (cv, sv) = (cos(v), sin(v));
            let rad = mr + tr * cv;
            m.positions.push(Vec3::new(rad * cu, tr * sv, rad * su));
        }
    }
    for i in 0..maj {
        let ni = (i + 1) % maj;
        for j in 0..min {
            let nj = (j + 1) % min;
            let a = (i * min + j) as u32;
            let b = (ni * min + j) as u32;
            let c = (ni * min + nj) as u32;
            let d = (i * min + nj) as u32;
            // Winding chosen for outward normals: u goes +X->+Z (clockwise from +Y).
            push_quad(&mut m, a, d, c, b);
        }
    }
    finalize(m, None, 1.0)
}

/// Sweeps a circular cross-section along `spline` using twist-free parallel-transport frames.
pub fn tube_along_spline(
    spline: &Spline,
    radius: f32,
    radial_segs: usize,
    length_segs: usize,
    capped: bool,
) -> ShapeMesh {
    let r = radius.abs().max(1e-4);
    let rs = radial_segs.clamp(3, 64);
    let profile: Vec<Vec2> = (0..rs)
        .map(|i| {
            let a = TAU * i as f32 / rs as f32;
            Vec2::new(cos(a) * r, sin(a) * r)
        })
        .collect();
    sweep_profile(spline, &profile, length_segs, capped)
}

/// Sweeps a CCW 2D profile along `spline` using parallel-transport frames.
pub fn sweep_profile(spline: &Spline, profile: &[Vec2], length_segs: usize, capped: bool) -> ShapeMesh {
    if profile.len() < 3 || spline.total_length <= 1e-5 {
        return ShapeMesh::new();
    }
    let ccw: Vec<Vec2> = if polygon_area2d(profile) >= 0.0 {
        profile.to_vec()
    } else {
        profile.iter().copied().rev().collect()
    };
    let n_prof = ccw.len();
    let frames = spline.parallel_transport_frames(length_segs.max(2));
    let n_rings = frames.len();
    let mut m = ShapeMesh::new();
    for fr in &frames {
        for p in &ccw {
            m.positions.push(fr.position + fr.right * p.x + fr.up * p.y);
        }
    }
    let ring_pairs = if spline.closed { n_rings } else { n_rings - 1 };
    for r in 0..ring_pairs {
        let nr = (r + 1) % n_rings;
        for k in 0..n_prof {
            let nk = (k + 1) % n_prof;
            let a = (r * n_prof + k) as u32;
            let b = (r * n_prof + nk) as u32;
            let c = (nr * n_prof + nk) as u32;
            let d = (nr * n_prof + k) as u32;
            // `right x up = -forward` so outward winding is (a, d, c, b).
            push_quad(&mut m, a, d, c, b);
        }
    }
    if capped && !spline.closed {
        let (verts, tris) = triangulate_with_holes(&ccw, &[]);
        let _ = verts;
        // Start cap (faces -forward = right x up).
        let base_s = 0u32;
        for [a, b, c] in &tris {
            m.indices.extend_from_slice(&[base_s + *a as u32, base_s + *b as u32, base_s + *c as u32]);
        }
        // End cap (faces +forward = up x right).
        let base_e = ((n_rings - 1) * n_prof) as u32;
        for [a, b, c] in &tris {
            m.indices.extend_from_slice(&[base_e + *a as u32, base_e + *c as u32, base_e + *b as u32]);
        }
    }
    finalize(m, Some(0.9), 1.0)
}

/// Extrudes a 2D outline with zero or more holes along Z in `[-depth/2, +depth/2]`.
pub fn extrude_polygon(outer: &[Vec2], holes: &[&[Vec2]], depth: f32) -> ShapeMesh {
    if outer.len() < 3 || depth.abs() <= 1e-5 {
        return ShapeMesh::new();
    }
    let hd = depth.abs() * 0.5;
    let ccw_outer: Vec<Vec2> = if polygon_area2d(outer) >= 0.0 {
        outer.to_vec()
    } else {
        outer.iter().copied().rev().collect()
    };
    let cw_holes: Vec<Vec<Vec2>> = holes
        .iter()
        .filter(|h| h.len() >= 3)
        .map(|h| {
            if polygon_area2d(h) <= 0.0 { h.to_vec() } else { h.iter().copied().rev().collect() }
        })
        .collect();
    let hole_refs: Vec<&[Vec2]> = cw_holes.iter().map(|h| h.as_slice()).collect();
    let (verts, tris) = triangulate_with_holes(&ccw_outer, &hole_refs);
    let mut m = ShapeMesh::new();
    let front_base = 0u32;
    for &p in &verts { m.positions.push(Vec3::new(p.x, p.y, hd)); }
    let back_base = verts.len() as u32;
    for &p in &verts { m.positions.push(Vec3::new(p.x, p.y, -hd)); }
    for [a, b, c] in tris {
        m.indices.extend_from_slice(&[front_base + a as u32, front_base + b as u32, front_base + c as u32]);
        m.indices.extend_from_slice(&[back_base + a as u32, back_base + c as u32, back_base + b as u32]);
    }
    // Side walls use independent vertex pairs matched by position during welding/topology checks.
    let add_wall = |m: &mut ShapeMesh, ring: &[Vec2]| {
        let n = ring.len();
        for i in 0..n {
            let p0 = ring[i];
            let p1 = ring[(i + 1) % n];
            let base = m.positions.len() as u32;
            m.positions.push(Vec3::new(p0.x, p0.y, -hd));
            m.positions.push(Vec3::new(p1.x, p1.y, -hd));
            m.positions.push(Vec3::new(p1.x, p1.y, hd));
            m.positions.push(Vec3::new(p0.x, p0.y, hd));
            push_quad(m, base, base + 1, base + 2, base + 3);
        }
    };
    add_wall(&mut m, &ccw_outer);
    for h in &cw_holes {
        add_wall(&mut m, h);
    }
    finalize(m, Some(0.6), 1.0)
}

pub(crate) fn push_ring(m: &mut ShapeMesh, y: f32, radius: f32, segs: usize) -> u32 {
    let base = m.positions.len() as u32;
    for i in 0..segs {
        let a = TAU * i as f32 / segs as f32;
        m.positions.push(Vec3::new(radius * cos(a), y, radius * sin(a)));
    }
    base
}

pub(crate) fn connect_rings(m: &mut ShapeMesh, bot: u32, top: u32, segs: usize) {
    for i in 0..segs as u32 {
        let n = (i + 1) % segs as u32;
        push_quad(m, bot + i, top + i, top + n, bot + n);
    }
}

pub(crate) fn connect_pole_bottom(m: &mut ShapeMesh, pole: u32, ring: u32, segs: usize) {
    for i in 0..segs as u32 {
        let n = (i + 1) % segs as u32;
        m.indices.extend_from_slice(&[pole, ring + i, ring + n]);
    }
}

pub(crate) fn connect_pole_top(m: &mut ShapeMesh, ring: u32, pole: u32, segs: usize) {
    for i in 0..segs as u32 {
        let n = (i + 1) % segs as u32;
        m.indices.extend_from_slice(&[ring + i, pole, ring + n]);
    }
}
