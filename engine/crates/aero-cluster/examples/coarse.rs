//! How well shapes become coarser: `coarse FILE..`, each with the numbers of vertices and triangles (u32), positions,
//! normals and uvs (f32) and corners (u32). For some sizes on the screen, how many triangles are left and how far
//! the picture is from the finest one.
use aero_cluster::{Cut, Shape};
use aero_math::{Vec2, Vec3};
use std::time::Instant;

fn read(path: &str) -> Shape {
    let bytes = std::fs::read(path).expect("a file");
    let word = |i: usize| [bytes[i * 4], bytes[i * 4 + 1], bytes[i * 4 + 2], bytes[i * 4 + 3]];
    let (n, t) = (u32::from_le_bytes(word(0)) as usize, u32::from_le_bytes(word(1)) as usize);
    let float = |i: usize| f32::from_le_bytes(word(2 + i));
    let vec3 = |i: usize| Vec3::new(float(i), float(i + 1), float(i + 2));
    let corner = |i: usize| u32::from_le_bytes(word(2 + n * 8 + i));
    Shape::new(
        (0..n).map(|i| vec3(i * 3)).collect(),
        (0..n).map(|i| vec3(n * 3 + i * 3)).collect(),
        (0..n).map(|i| Vec2::new(float(n * 6 + i * 2), float(n * 6 + i * 2 + 1))).collect(),
        (0..t).map(|i| [corner(i * 3), corner(i * 3 + 1), corner(i * 3 + 2)]).collect(),
    )
}

/// Farthest and mean distance from some points of the finest shape to the chosen triangles.
fn away(shape: &Shape, cut: &Cut, chosen: &[usize]) -> (f32, f32) {
    let v = |i: u32| cut.vertices[i as usize].position;
    let tris: Vec<[Vec3; 3]> = chosen.iter().flat_map(|c| { let c = cut.clusters[*c]; (0..c.triangles).map(move |t| (c, t)) }).map(|(c, t)| cut.triangle_vertices(&c, t).map(v)).collect();
    let step = (shape.positions.len() / 400).max(1);
    let far = shape.positions.iter().step_by(step).map(|p| tris.iter().map(|t| near(*p, *t)).fold(f32::MAX, f32::min));
    let all: Vec<f32> = far.collect();
    (all.iter().copied().fold(0.0, f32::max), all.iter().sum::<f32>() / all.len() as f32)
}

fn near(p: Vec3, [a, b, c]: [Vec3; 3]) -> f32 {
    let n = (b - a).cross(c - a).normalize_or(Vec3::Y);
    let inside = [(a, b), (b, c), (c, a)].iter().all(|(u, v)| (*v - *u).cross(p - *u).dot(n) >= 0.0);
    if inside {
        return (p - a).dot(n).abs();
    }
    let line = |u: Vec3, v: Vec3| {
        let t = ((p - u).dot(v - u) / (v - u).length_squared().max(1e-20)).clamp(0.0, 1.0);
        (u + (v - u) * t).distance(p)
    };
    line(a, b).min(line(b, c)).min(line(c, a))
}

fn main() {
    let pool = aero_jobs::Pool::new(8);
    for path in std::env::args().skip(1) {
        let shape = read(&path);
        let start = Instant::now();
        let cut = shape.cut_parallel(&pool).expect("clusters");
        let size = cut.bounds.half().max_element() * 2.0;
        let finest = cut.clusters.iter().filter(|c| c.own_error == 0.0).count();
        println!("{}: {} triangles, {} clusters ({finest} finest), {} levels, {} ms", path.rsplit('/').next().unwrap(), shape.triangles.len(), cut.clusters.len(), cut.levels, start.elapsed().as_millis());
        for pixels in [1000.0, 300.0, 100.0, 40.0, 15.0f32] {
            let most = size / pixels;
            let chosen = cut.select_clusters(|_, error| error * 1.5 <= most);
            let count: u32 = chosen.iter().map(|c| cut.clusters[*c].triangles).sum();
            let (far, mean) = away(&shape, &cut, &chosen);
            println!("  {pixels:>5} pixels: {count:>6} triangles in {:>5}, {:.2} pixels away, {:.2} in the middle", chosen.len(), far / most, mean / most);
        }
    }
}
