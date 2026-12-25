//! Benchmarks for `aero-model`: vertex cache, simplification, clustering, DAG, and ACOK cooking.
use aero_math::{cos, sin, Vec3, PI, TAU};
use aero_model::*;
use std::time::Instant;

fn sphere(stacks: usize, slices: usize) -> MeshData {
    let mut positions = vec![Vec3::new(0.0, 1.0, 0.0)];
    for i in 1..stacks {
        let phi = (i as f32 / stacks as f32) * PI;
        for j in 0..slices {
            let theta = (j as f32 / slices as f32) * TAU;
            positions.push(Vec3::new(sin(phi) * cos(theta), cos(phi), sin(phi) * sin(theta)));
        }
    }
    let bot = positions.len() as u32;
    positions.push(Vec3::new(0.0, -1.0, 0.0));
    let mut indices = Vec::new();
    for j in 0..slices {
        indices.extend_from_slice(&[0, 1 + ((j + 1) % slices) as u32, 1 + j as u32]);
    }
    for i in 0..(stacks - 2) {
        let r0 = 1 + i * slices;
        let r1 = r0 + slices;
        for j in 0..slices {
            let nj = (j + 1) % slices;
            indices.extend_from_slice(&[
                (r0 + j) as u32, (r0 + nj) as u32, (r1 + j) as u32,
                (r0 + nj) as u32, (r1 + nj) as u32, (r1 + j) as u32,
            ]);
        }
    }
    let lr = 1 + (stacks - 2) * slices;
    for j in 0..slices {
        indices.extend_from_slice(&[(lr + j) as u32, (lr + (j + 1) % slices) as u32, bot]);
    }
    let mut m = MeshData { positions, indices, ..MeshData::default() };
    compute_normals(&mut m);
    m
}

fn main() {
    let mut m = sphere(48, 64);
    let tris = m.indices.len() / 3;
    let t = Instant::now();
    optimize_vertex_cache(&mut m);
    optimize_vertex_fetch(&mut m);
    println!(
        "cache+fetch {tris} tris: {:.2} ms  ACMR={:.2}",
        t.elapsed().as_secs_f64() * 1000.0,
        compute_acmr(&m.indices, 32)
    );

    let t = Instant::now();
    let s = simplify_mesh(&m, tris / 2, None, false);
    println!(
        "simplify -> {} tris: {:.2} ms (err={:.5})",
        s.mesh.indices.len() / 3,
        t.elapsed().as_secs_f64() * 1000.0,
        s.max_error
    );

    let t = Instant::now();
    let h = build_cluster_hierarchy(&m);
    println!(
        "cluster DAG ({} levels, {} clusters): {:.2} ms",
        h.levels,
        h.clusters.len(),
        t.elapsed().as_secs_f64() * 1000.0
    );

    let t = Instant::now();
    let cooked = cook_model(&h, true);
    println!("cook_model: {:.2} ms ({} bytes)", t.elapsed().as_secs_f64() * 1000.0, cooked.len());

    let t = Instant::now();
    let view = CookedModel::load(&cooked, 64 * 1024 * 1024).unwrap();
    println!(
        "CookedModel::load: {:.2} ms ({} clusters)",
        t.elapsed().as_secs_f64() * 1000.0,
        view.cluster_count
    );
}
