//! Puts pictures on shapes, in metres: each piece gets them the way it lies, so that boards run along beams, however
//! those are turned, and bricks stay level on every wall.
use aero_math::{Vec2, Vec3};
use aero_paint::Lies;
use aero_shape::ShapeMesh;
use std::collections::BTreeMap;

/// Which piece each vertex belongs to. What touches is one piece, also where an edge has two vertices.
fn pieces(mesh: &ShapeMesh) -> Vec<u32> {
    fn root(of: &mut [u32], mut i: u32) -> u32 {
        while of[i as usize] != i {
            of[i as usize] = of[of[i as usize] as usize];
            i = of[i as usize];
        }
        i
    }
    let mut of: Vec<u32> = (0..mesh.positions.len() as u32).collect();
    let mut at = BTreeMap::new();
    for (i, p) in mesh.positions.iter().enumerate() {
        let key = [p.x, p.y, p.z].map(|v| (v * 2048.0).round() as i32);
        let first = *at.entry(key).or_insert(i as u32);
        let (a, b) = (root(&mut of, first), root(&mut of, i as u32));
        of[a.max(b) as usize] = a.min(b);
    }
    for t in mesh.indices.chunks_exact(3) {
        for other in &t[1..] {
            let (a, b) = (root(&mut of, t[0]), root(&mut of, *other));
            of[a.max(b) as usize] = a.min(b);
        }
    }
    (0..of.len() as u32).map(|i| root(&mut of, i)).collect()
}

/// How a piece lies: its own three directions, the longest first, and its middle.
struct Frame {
    axes: [Vec3; 3],
    middle: Vec3,
}

/// The directions of its largest faces.
fn frame(mesh: &ShapeMesh, triangles: &[usize]) -> Frame {
    // Each with the direction of its largest triangle: those of rounded edges are a little off.
    let mut faces: Vec<(Vec3, f32)> = Vec::new();
    let mut largest_of: Vec<f32> = Vec::new();
    let corners = |t: usize| [0, 1, 2].map(|i| mesh.positions[mesh.indices[t * 3 + i] as usize]);
    for &t in triangles {
        let [a, b, c] = corners(t);
        let cross = (b - a).cross(c - a);
        let area = cross.length();
        if area < 1e-9 {
            continue;
        }
        let normal = cross * (1.0 / area);
        match faces.iter().position(|(n, _)| n.dot(normal).abs() > 0.99) {
            Some(known) => {
                faces[known].1 += area;
                if area > largest_of[known] {
                    (faces[known].0, largest_of[known]) = (normal, area);
                }
            }
            None if faces.len() < 64 => {
                faces.push((normal, area));
                largest_of.push(area);
            }
            None => {}
        }
    }
    let largest = |list: &[(Vec3, f32)]| list.iter().fold((Vec3::Y, -1.0f32), |best, f| if f.1 > best.1 { *f } else { best }).0;
    let first = largest(&faces);
    let beside: Vec<(Vec3, f32)> = faces.iter().filter(|f| f.0.dot(first).abs() < 0.05).copied().collect();
    let hint = if beside.is_empty() { if first.y.abs() < 0.9 { Vec3::Y } else { Vec3::X } } else { largest(&beside) };
    let second = (hint - first * first.dot(hint)).normalize_or(Vec3::X);
    let axes = [first, second, first.cross(second)];
    let mut ends = [(f32::MAX, f32::MIN); 3];
    for p in triangles.iter().flat_map(|t| corners(*t)) {
        for (end, axis) in ends.iter_mut().zip(axes) {
            let v = p.dot(axis);
            *end = (end.0.min(v), end.1.max(v));
        }
    }
    let mut order = [0, 1, 2];
    order.sort_by(|a, b| (ends[*b].1 - ends[*b].0).total_cmp(&(ends[*a].1 - ends[*a].0)));
    let middle = (0..3).fold(Vec3::ZERO, |sum, i| sum + axes[i] * ((ends[i].0 + ends[i].1) * 0.5));
    Frame { axes: order.map(|i| axes[i]), middle }
}

/// Gives every corner its place on a picture that covers `size` metres.
pub(crate) fn lay(mesh: &ShapeMesh, size: [f32; 2], lies: Lies, turn: bool) -> ShapeMesh {
    let of = pieces(mesh);
    let mut lists: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for t in 0..mesh.indices.len() / 3 {
        lists.entry(of[mesh.indices[t * 3] as usize]).or_default().push(t);
    }
    let mut out = ShapeMesh::new();
    for (number, triangles) in lists.values().enumerate() {
        let frame = frame(mesh, triangles);
        // No two boards look the same.
        let shift = Vec2::new((number as f32 * 0.618_034).fract(), (number as f32 * 0.381_966 * 0.5).fract());
        let mut made: BTreeMap<(u32, u8), u32> = BTreeMap::new();
        for &t in triangles {
            let ids = [0, 1, 2].map(|i| mesh.indices[t * 3 + i]);
            let [a, b, c] = ids.map(|i| mesh.positions[i as usize]);
            let normal = (b - a).cross(c - a).normalize_or(Vec3::Y);
            let facing = |axis: Vec3| axis.dot(normal).abs();
            let side = (0..3u8).fold(0, |best, i| if facing(frame.axes[i as usize]) > facing(frame.axes[best as usize]) + 1e-4 { i } else { best });
            let face = frame.axes[side as usize];
            let face = if face.dot(normal) < 0.0 { -face } else { face };
            let is_level = lies == Lies::Level && face.y.abs() < 0.7;
            let (u, from) = if is_level {
                (Vec3::Y.cross(face).normalize_or(Vec3::X), Vec3::ZERO)
            } else {
                (frame.axes[usize::from(side == 0)], if lies == Lies::Level { Vec3::ZERO } else { frame.middle })
            };
            let down = u.cross(face);
            let (u, down) = if turn != (lies == Lies::Across) { (down, u) } else { (u, down) };
            for i in ids {
                let code = side * 2 + u8::from(frame.axes[side as usize].dot(normal) < 0.0);
                let new = *made.entry((i, code)).or_insert_with(|| {
                    let i = i as usize;
                    let at = mesh.positions[i] - from;
                    out.positions.push(mesh.positions[i]);
                    out.normals.push(mesh.normals[i]);
                    let uv = Vec2::new(at.dot(u) / size[0], at.dot(down) / size[1]);
                    out.uvs.push(if lies == Lies::Level { uv } else { uv + shift });
                    out.positions.len() as u32 - 1
                });
                out.indices.push(new);
            }
        }
    }
    out.recompute_tangents();
    out
}
