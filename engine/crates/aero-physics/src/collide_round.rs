//! Spheres and capsules against triangles, exactly: a line with a radius has a closest point that can be worked out, so
//! nothing has to be searched for. Walkers ask this many times in every tick.
use crate::collide::{closest_points_segments, ContactPoint, Manifold};
use crate::collide_extra::closest_point_triangle;
use aero_math::{Quat, Vec3};

pub(crate) struct Triangle {
    pub corners: [Vec3; 3],
    pub normal: Vec3,
}

/// Where a line and a triangle are closest: a point on each, or how deep the line's lower end is if it goes through.
enum Near {
    Apart(Vec3, Vec3, f32),
    Through(Vec3, f32),
}

fn near(p: Vec3, q: Vec3, tri: &Triangle) -> Near {
    let [a, b, c] = tri.corners;
    let (high_p, high_q) = (tri.normal.dot(p - a), tri.normal.dot(q - a));
    if high_p * high_q < 0.0 {
        let at = p + (q - p) * (high_p / (high_p - high_q));
        if (closest_point_triangle(at, a, b, c) - at).length_squared() < 1e-9 {
            let (low, high) = if high_p < high_q { (p, high_p) } else { (q, high_q) };
            return Near::Through(low, -high);
        }
    }
    let (mut best, mut far) = ((p, a), f32::MAX);
    let mut look = |on_line: Vec3, on_triangle: Vec3| {
        let d = (on_line - on_triangle).length_squared();
        if d < far {
            (best, far) = ((on_line, on_triangle), d);
        }
    };
    look(p, closest_point_triangle(p, a, b, c));
    if p != q {
        look(q, closest_point_triangle(q, a, b, c));
        for (from, to) in [(a, b), (b, c), (c, a)] {
            let (x, y) = closest_points_segments(p, q, from, to);
            look(x, y);
        }
    }
    Near::Apart(best.0, best.1, far.sqrt())
}

/// The line from `p` to `q` with a radius. Its normal points to the triangle.
pub(crate) fn round_triangle(p: Vec3, q: Vec3, radius: f32, tri: &Triangle, spec: f32, id: u32) -> Option<Manifold> {
    let mut m = Manifold::empty();
    let id = id.wrapping_mul(4) | 0x4000_0000;
    match near(p, q, tri) {
        Near::Through(low, deep) => {
            m.normal = -tri.normal;
            m.push(ContactPoint { point_a: low - tri.normal * radius, point_b: low + tri.normal * deep, separation: -deep - radius, id });
        }
        Near::Apart(on_line, on_triangle, far) => {
            if far > radius + spec {
                return None;
            }
            m.normal = if far > 1e-6 { (on_triangle - on_line) / far } else { -tri.normal };
            m.push(ContactPoint { point_a: on_line + m.normal * radius, point_b: on_triangle, separation: far - radius, id });
            // One that lies rests on both ends.
            for (i, end) in [p, q].into_iter().enumerate() {
                let to = closest_point_triangle(end, tri.corners[0], tri.corners[1], tri.corners[2]) - end;
                let far = to.length();
                if (end - on_line).length_squared() > radius * radius * 0.01 && far < radius + spec && to.dot(m.normal) > far * 0.995 {
                    m.push(ContactPoint { point_a: end + m.normal * radius, point_b: end + to, separation: far - radius, id: id | (i as u32 + 1) });
                }
            }
        }
    }
    Some(m)
}

/// How much of `way` it can go, from 0 to `most`, before it meets the triangle; where, and the direction away from it.
pub(crate) fn round_cast(p: Vec3, q: Vec3, radius: f32, way: Vec3, tri: &Triangle, most: f32) -> Option<(f32, Vec3, Vec3)> {
    let mut t = 0.0;
    for _ in 0..24 {
        let on = way * t;
        let (at, away, gap) = match near(p + on, q + on, tri) {
            Near::Through(low, deep) => (low + tri.normal * deep, tri.normal, -deep - radius),
            Near::Apart(on_line, on_triangle, far) => (on_triangle, if far > 1e-6 { (on_line - on_triangle) / far } else { tri.normal }, far - radius),
        };
        // What moves away from a flat thing never meets it.
        let speed = -way.dot(away);
        if speed <= 1e-9 {
            return None;
        }
        if gap < 1e-4 {
            return Some((t, at, away));
        }
        t += gap / speed;
        if t > most {
            return None;
        }
    }
    None
}

/// Analytical cylinder-vs-triangle contact without EPA: tests face normal, axis, edge crosses,
/// and projects cap rim points or side line contacts onto the triangle plane.
#[allow(clippy::too_many_arguments)]
pub(crate) fn cylinder_triangle(
    pa: Vec3, ra: Quat, half_height: f32, radius: f32,
    tri: &Triangle, spec: f32, id: u32,
) -> Option<Manifold> {
    let [a, b, c] = tri.corners;
    let tn = tri.normal;
    let axis = ra * Vec3::Y;
    let tri_center = (a + b + c) * (1.0 / 3.0);
    // Support radius of cylinder along unit direction `dir`.
    let cyl_reach = |dir: Vec3| -> f32 {
        let da = axis.dot(dir).abs();
        let perp = (1.0 - da * da).max(0.0).sqrt();
        half_height * da + radius * perp
    };
    let d_tri = tn.dot(pa - a);
    let r_tri = cyl_reach(tn);
    if d_tri > r_tri + spec || d_tri < -r_tri - 0.5 {
        return None;
    }
    let tri_proj = |dir: Vec3| -> (f32, f32) {
        let d0 = dir.dot(a);
        let d1 = dir.dot(b);
        let d2 = dir.dot(c);
        (d0.min(d1).min(d2), d0.max(d1).max(d2))
    };
    // Exact SAT against cylinder axis and edge-cross axes.
    let mut best_sep = d_tri - r_tri;
    let mut best_n = tn;
    let test_axis = |cand: Vec3, best_sep: &mut f32, best_n: &mut Vec3| -> bool {
        let len2 = cand.length_squared();
        if len2 < 1e-8 {
            return true;
        }
        let mut n = cand * (1.0 / len2.sqrt());
        if n.dot(pa - tri_center) < 0.0 {
            n = -n;
        }
        let (tmin, tmax) = tri_proj(n);
        let pc = n.dot(pa);
        let rc = cyl_reach(n);
        let sep = (pc - rc - tmax).max(tmin - (pc + rc));
        if sep > spec {
            return false;
        }
        // Only override face normal when strictly more separating and upward-facing.
        if sep > *best_sep + 0.002 && n.dot(tn) > 0.1 {
            *best_sep = sep;
            *best_n = n;
        }
        true
    };
    if !test_axis(axis, &mut best_sep, &mut best_n) {
        return None;
    }
    for (p0, p1) in [(a, b), (b, c), (c, a)] {
        let e = p1 - p0;
        if !test_axis(axis.cross(e), &mut best_sep, &mut best_n) {
            return None;
        }
        let edge_n = tn.cross(e);
        if !test_axis(edge_n, &mut best_sep, &mut best_n) {
            return None;
        }
    }
    let abs_a = axis.dot(tn).abs();
    let code = id.wrapping_mul(16) | 0x5000_0000;
    let mut m = Manifold::empty();
    m.normal = -best_n;
    let push_if = |cands: &mut [ContactPoint; 12], cnt: &mut usize, wp: Vec3, cid: u32| {
        let dist = tn.dot(wp - a);
        if dist <= spec && dist >= -0.5 {
            let on = wp - tn * dist;
            if (closest_point_triangle(on, a, b, c) - on).length_squared() < 1e-4 && *cnt < 12 {
                cands[*cnt] = ContactPoint { point_a: wp, point_b: on, separation: dist, id: code | cid };
                *cnt += 1;
            }
        }
    };
    let blank = ContactPoint { point_a: Vec3::ZERO, point_b: Vec3::ZERO, separation: 0.0, id: 0 };
    let mut cands = [blank; 12];
    let mut cnt = 0usize;
    let (u, v) = axis.basis();
    let down_sign = if axis.dot(tn) >= 0.0 { -1.0 } else { 1.0 };
    let cap_c = pa + axis * (half_height * down_sign);
    if abs_a > 0.92 {
        // Upright cap: sample 4 rim points around the base + triangle corners inside disk.
        let mut ang_u = u;
        let mut ang_v = v;
        if ang_u.length_squared() < 1e-6 {
            ang_u = Vec3::X;
            ang_v = Vec3::Z;
        }
        for k in 0..4 {
            let (s, cs) = match k { 0 => (0.0, 1.0), 1 => (1.0, 0.0), 2 => (0.0, -1.0), _ => (-1.0, 0.0) };
            push_if(&mut cands, &mut cnt, cap_c + (ang_u * cs + ang_v * s) * radius, k);
        }
        for (k, corner) in [a, b, c].into_iter().enumerate() {
            let rel = corner - cap_c;
            let flat = rel - axis * rel.dot(axis);
            if flat.length_squared() <= radius * radius + 1e-4 {
                let d_plane = rel.dot(axis * down_sign);
                if d_plane <= half_height * 2.0 + spec {
                    let on_cyl = cap_c + flat;
                    let sep = tn.dot(on_cyl - corner);
                    if sep <= spec && sep >= -0.5 && cnt < 12 {
                        cands[cnt] = ContactPoint { point_a: on_cyl, point_b: corner, separation: sep, id: code | (8 + k as u32) };
                        cnt += 1;
                    }
                }
            }
        }
    } else if abs_a < 0.25 {
        // Lying on its side: contact along the lowest generator line from end to end.
        let rad_dir = (axis.cross(tn).cross(axis)).normalize_or(-tn);
        let rad_dir = if rad_dir.dot(tn) > 0.0 { -rad_dir } else { rad_dir };
        let p0 = pa - axis * half_height + rad_dir * radius;
        let p1 = pa + axis * half_height + rad_dir * radius;
        push_if(&mut cands, &mut cnt, p0, 0);
        push_if(&mut cands, &mut cnt, p1, 1);
        if cnt < 2 {
            let (on_l, on_t) = match near(pa - axis * half_height, pa + axis * half_height, tri) {
                Near::Through(low, deep) => (low + tn * (-radius), low + tn * deep),
                Near::Apart(ol, ot, _) => (ol + (ot - ol).normalize_or(-tn) * radius, ot),
            };
            let sep = (on_t - on_l).dot(-best_n);
            if sep <= spec && sep >= -0.5 && cnt < 12 {
                cands[cnt] = ContactPoint { point_a: on_l, point_b: on_t, separation: sep, id: code | 2 };
                cnt += 1;
            }
        }
    } else {
        // Tilted: deepest point on lower cap rim toward triangle.
        let perp = (axis.cross(tn).cross(axis)).normalize_or(u);
        let rim = cap_c + if perp.dot(tn) > 0.0 { -perp * radius } else { perp * radius };
        push_if(&mut cands, &mut cnt, rim, 0);
    }
    if cnt == 0 {
        let p0 = pa - axis * half_height;
        let p1 = pa + axis * half_height;
        let (on_l, on_t, far) = match near(p0, p1, tri) {
            Near::Through(low, deep) => (low, low + tn * deep, -deep),
            Near::Apart(ol, ot, f) => (ol, ot, f),
        };
        let radial_axis = (on_t - on_l).normalize_or(-tn);
        let support_r = {
            let da = axis.dot(radial_axis).abs();
            let perp = (1.0 - da * da).max(0.0).sqrt();
            radius * perp
        };
        let sep = far - support_r;
        if sep > spec {
            return None;
        }
        let mut normal = if far > 1e-6 { (on_t - on_l) / far } else { -tn };
        // Prefer the triangle face normal whenever the cylinder is above the triangle plane
        // so sliding across internal heightfield diagonals never generates sideways ghost bumps.
        if (-normal).dot(tn) > 0.6 || (d_tri >= -0.05 && abs_a > 0.5) {
            normal = -tn;
        }
        m.normal = normal;
        m.push(ContactPoint { point_a: on_l + normal * support_r, point_b: on_t, separation: sep, id: code | 15 });
        return Some(m);
    }
    crate::collide_mesh::reduce_to_four(&mut cands[..cnt], m.normal, &mut m);
    if m.count == 0 { None } else { Some(m) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;
    use aero_math::Quat;

    fn hills(cols: usize) -> HeightField {
        let heights = (0..cols * cols).map(|i| aero_math::sin((i % cols) as f32 * 0.7) * 1.5 + aero_math::cos((i / cols) as f32 * 0.5) * 2.0).collect();
        HeightField::new(cols, cols, 1.0, 1.0, heights).unwrap()
    }

    #[test]
    fn a_cast_stops_where_it_touches() {
        let field = hills(17);
        let shape = Shape::Capsule { half_height: 0.5, radius: 0.3 };
        let (mut world, turn) = (World::new(WorldSettings::default()), Quat::from_axis_angle(Vec3::Z, 0.4));
        let ground = world.add_shape(Shape::HeightField(field));
        world.add_body(BodyDesc::static_body(ground, Vec3::ZERO)).unwrap();
        for i in 0..100 {
            let from = Vec3::new((i % 10) as f32 - 4.6, 9.0, (i / 10) as f32 - 4.3);
            let way = Vec3::new((i % 7) as f32 - 3.0, -14.0, (i % 5) as f32 - 2.0);
            let hit = world.shape_cast(&shape, from, turn, way, &QueryFilter::default()).expect("nothing below");
            let mut found = Vec::new();
            world.overlap_shape(&shape, from + way * (hit.t - 0.001), turn, &QueryFilter::default(), &mut found);
            assert!(found.is_empty(), "{i}: it is inside before it stops");
            world.overlap_shape(&shape, from + way * (hit.t + 0.002), turn, &QueryFilter::default(), &mut found);
            assert!(!found.is_empty(), "{i}: it stops too early");
        }
    }

    #[test]
    fn what_is_under_the_ground_comes_up() {
        let pool = aero_jobs::Pool::new(2);
        for shape in [Shape::Sphere { radius: 0.3 }, Shape::Box { half: Vec3::splat(0.3) }, Shape::Capsule { half_height: 0.4, radius: 0.2 }] {
            let mut world = World::new(WorldSettings::default());
            let field = hills(17);
            let ground = world.add_shape(Shape::HeightField(field.clone()));
            world.add_body(BodyDesc::static_body(ground, Vec3::ZERO)).unwrap();
            let thing = world.add_shape(shape);
            let id = world.add_body(BodyDesc::dynamic(thing, Vec3::new(1.3, -5.0, 0.4))).unwrap();
            let mut fastest = 0.0f32;
            for _ in 0..240 {
                world.step(&pool, 1.0 / 60.0);
                fastest = fastest.max(world.linear_velocity(id).unwrap().length());
            }
            let at = world.position(id).unwrap();
            let (y, _) = field.sample(at.x, at.z).expect("it left the ground");
            assert!(at.y > y, "{:?} still {} under the ground", world.shape(thing), y - at.y);
            assert!(fastest < 20.0, "shot out at {fastest} m/s");
        }
    }

    #[test]
    fn five_hundred_crates_slide_down_hill_without_bumps_or_fallthrough() {
        let cols = 65usize;
        let cell = 1.5f32;
        let heights: Vec<f32> = (0..cols * cols).map(|i| {
            let x = (i % cols) as f32 * cell;
            let z = (i / cols) as f32 * cell;
            20.0 - x * 0.22 + aero_math::sin(z * 0.15) * 0.8
        }).collect();
        let field = HeightField::new(cols, cols, cell, cell, heights).unwrap();
        let mut world = World::new(WorldSettings::default());
        let g = world.add_shape(Shape::HeightField(field.clone()));
        let half = (cols - 1) as f32 * cell * 0.5;
        world.add_body(BodyDesc::static_body(g, Vec3::new(half, 0.0, half))).unwrap();
        let bx = world.add_shape(Shape::Box { half: Vec3::splat(0.4) });
        let mut descs = Vec::with_capacity(500);
        for i in 0..500 {
            let x = 8.0 + (i % 20) as f32 * 1.4;
            let z = 12.0 + (i / 20) as f32 * 2.5;
            let (hy, _) = field.sample(x - half, z - half).unwrap();
            let mut d = BodyDesc::dynamic(bx, Vec3::new(x, hy + 0.5, z));
            d.material.friction = 0.08;
            descs.push(d);
        }
        let ids = world.add_bodies(&descs).unwrap();
        let pool = aero_jobs::Pool::new(4);
        let t0 = std::time::Instant::now();
        for _ in 0..120 {
            world.step(&pool, 1.0 / 60.0);
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / 120.0;
        let mut fell = 0usize;
        let mut moved = 0usize;
        for &id in &ids {
            let p = world.position(id).unwrap();
            let (hy, _) = field.sample(p.x - half, p.z - half).unwrap_or((-999.0, Vec3::Y));
            if p.y < hy - 0.5 { fell += 1; }
            if p.x > 10.0 { moved += 1; }
        }
        eprintln!("500 crates on hill: {ms:.2} ms/tick | fell={fell} moved={moved}/500");
        assert_eq!(fell, 0, "{fell} crates fell through hill");
        assert!(moved > 400, "crates got stuck on inner edges: moved={moved}/500");
    }

    #[test]
    fn cylinder_and_hull_on_heightfield_merge_into_one_manifold() {
        let cols = 17usize;
        let heights = vec![0.0f32; cols * cols];
        let hf = Shape::HeightField(HeightField::new(cols, cols, 1.0, 1.0, heights).unwrap());
        let hull = ConvexHull::from_points(&[
            Vec3::new(-0.5, -0.5, -0.5), Vec3::new(0.5, -0.5, -0.5),
            Vec3::new(0.5, -0.5, 0.5), Vec3::new(-0.5, -0.5, 0.5),
            Vec3::new(-0.4, 0.5, -0.4), Vec3::new(0.4, 0.5, -0.4),
            Vec3::new(0.4, 0.5, 0.4), Vec3::new(-0.4, 0.5, 0.4),
        ]).unwrap();
        let shapes = [
            Shape::Box { half: Vec3::splat(0.6) },
            Shape::Cylinder { half_height: 0.5, radius: 0.6 },
            Shape::ConvexHull(hull.into()),
        ];
        for s in &shapes {
            let mut out = Vec::new();
            crate::collide::collide_shapes(s, Vec3::new(0.1, 0.45, 0.1), Quat::IDENTITY, &hf, Vec3::ZERO, Quat::IDENTITY, 0.02, &mut out);
            assert_eq!(out.len(), 1, "{s:?}: expected 1 merged manifold per ground square, got {}: normals={:?}", out.len(), out.iter().map(|m| m.normal).collect::<Vec<_>>());
            assert!(out[0].count >= 1);
        }
    }
}
