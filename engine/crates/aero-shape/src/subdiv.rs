//! Loop subdivision surface refinement on welded triangle meshes.
use crate::mesh::ShapeMesh;
use aero_math::{cos, Vec3, TAU};
use std::collections::BTreeMap;

/// Applies `iterations` passes of Loop subdivision, preserving closed manifoldness and Euler number.
pub fn loop_subdivide(mesh: &ShapeMesh, iterations: usize) -> ShapeMesh {
    let mut cur = mesh.weld(1e-4);
    for _ in 0..iterations.min(4) {
        if cur.indices.is_empty() {
            break;
        }
        cur = subdiv_once(&cur);
    }
    cur.recompute_normals();
    cur.apply_box_uvs(1.0);
    cur.recompute_tangents();
    cur
}

fn subdiv_once(mesh: &ShapeMesh) -> ShapeMesh {
    let v_count = mesh.positions.len();
    let tris = mesh.indices.len() / 3;
    // Map undirected edge (min, max) -> list of opposite vertices (1 = boundary, 2 = interior).
    let mut edges: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
    let mut neighbors: Vec<Vec<u32>> = vec![Vec::new(); v_count];
    for t in 0..tris {
        let tri = [mesh.indices[t * 3], mesh.indices[t * 3 + 1], mesh.indices[t * 3 + 2]];
        for k in 0..3 {
            let (a, b, opp) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
            let key = if a < b { (a, b) } else { (b, a) };
            edges.entry(key).or_default().push(opp);
            if !neighbors[a as usize].contains(&b) { neighbors[a as usize].push(b); }
            if !neighbors[b as usize].contains(&a) { neighbors[b as usize].push(a); }
        }
    }
    let mut boundary = vec![false; v_count];
    let mut b_nbrs: Vec<Vec<u32>> = vec![Vec::new(); v_count];
    for (&(a, b), opps) in &edges {
        if opps.len() == 1 {
            boundary[a as usize] = true;
            boundary[b as usize] = true;
            b_nbrs[a as usize].push(b);
            b_nbrs[b as usize].push(a);
        }
    }
    // Updated even (original) vertices.
    let mut new_pos = Vec::with_capacity(v_count + edges.len());
    for i in 0..v_count {
        let p = mesh.positions[i];
        if boundary[i] && b_nbrs[i].len() == 2 {
            let a = mesh.positions[b_nbrs[i][0] as usize];
            let b = mesh.positions[b_nbrs[i][1] as usize];
            new_pos.push(p * 0.75 + (a + b) * 0.125);
        } else {
            let n = neighbors[i].len();
            if n == 0 {
                new_pos.push(p);
                continue;
            }
            let nf = n as f32;
            let c = 0.375 + 0.25 * cos(TAU / nf);
            let beta = (0.625 - c * c) / nf;
            let mut sum = Vec3::ZERO;
            for &nb in &neighbors[i] {
                sum += mesh.positions[nb as usize];
            }
            new_pos.push(p * (1.0 - nf * beta) + sum * beta);
        }
    }
    // Odd (edge midpoint) vertices.
    let mut edge_vert: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for (&(a, b), opps) in &edges {
        let pa = mesh.positions[a as usize];
        let pb = mesh.positions[b as usize];
        let p = if opps.len() == 2 {
            let o0 = mesh.positions[opps[0] as usize];
            let o1 = mesh.positions[opps[1] as usize];
            (pa + pb) * 0.375 + (o0 + o1) * 0.125
        } else {
            (pa + pb) * 0.5
        };
        let id = new_pos.len() as u32;
        new_pos.push(p);
        edge_vert.insert((a, b), id);
    }
    let get_ev = |a: u32, b: u32| -> u32 {
        let key = if a < b { (a, b) } else { (b, a) };
        edge_vert[&key]
    };
    let mut new_idx = Vec::with_capacity(tris * 12);
    for t in 0..tris {
        let (a, b, c) = (mesh.indices[t * 3], mesh.indices[t * 3 + 1], mesh.indices[t * 3 + 2]);
        let (ab, bc, ca) = (get_ev(a, b), get_ev(b, c), get_ev(c, a));
        new_idx.extend_from_slice(&[a, ab, ca, b, bc, ab, c, ca, bc, ab, bc, ca]);
    }
    ShapeMesh {
        positions: new_pos, normals: Vec::new(), tangents: Vec::new(), uvs: Vec::new(), indices: new_idx, shades: Vec::new(),
    }
}
