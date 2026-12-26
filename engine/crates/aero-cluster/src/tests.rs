//! Core tests for `aero-cluster`: layout, watertightness, attributes, determinism, 5-shape & 1M benchmarks.
use crate::shapes::{foliage_cards, implicit_blob, make, multipart_building, noise_rock, skinned_tube, BUILT_IN};
use crate::types::{fold, unfold, Cluster, Cut, Shape, Vertex, MOST_TRIANGLES, MOST_VERTICES};
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3, Vec4};
use std::mem::{offset_of, size_of};
use std::time::Instant;

#[test]
fn shader_struct_layouts_match_frame_glsl() {
    assert_eq!(size_of::<Vertex>(), 24);
    assert_eq!(offset_of!(Vertex, position), 0);
    assert_eq!(offset_of!(Vertex, normal), 12);
    assert_eq!(offset_of!(Vertex, uv), 16);

    assert_eq!(size_of::<Cluster>(), 88);
    assert_eq!(offset_of!(Cluster, sphere), 0);
    assert_eq!(offset_of!(Cluster, cone), 16);
    assert_eq!(offset_of!(Cluster, first_vertex), 32);
    assert_eq!(offset_of!(Cluster, first_triangle), 36);
    assert_eq!(offset_of!(Cluster, vertices), 40);
    assert_eq!(offset_of!(Cluster, triangles), 44);
    assert_eq!(offset_of!(Cluster, own), 48);
    assert_eq!(offset_of!(Cluster, above), 64);
    assert_eq!(offset_of!(Cluster, own_error), 80);
    assert_eq!(offset_of!(Cluster, above_error), 84);

    for n in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z, Vec3::new(0.3, -0.7, 0.6).normalize()] {
        let rt = unfold(fold(n));
        assert!(rt.dot(n) > 0.9999, "{n:?} -> {rt:?}");
    }
}

#[test]
fn cuts_keep_every_triangle() {
    for name in BUILT_IN {
        let shape = make(name).unwrap();
        let cut = shape.cut().unwrap();
        let mut all: Vec<[u32; 3]> = Vec::new();
        for c in &cut.clusters {
            if all.len() == shape.triangles.len() {
                break;
            }
            assert!(c.vertices as usize <= MOST_VERTICES && c.triangles as usize <= MOST_TRIANGLES && c.vertices >= 3);
            for t in 0..c.triangles {
                let three = cut.triangle_vertices(c, t);
                for v in three {
                    let p = cut.vertices[v as usize].position;
                    assert!(p.distance(c.sphere.xyz()) <= c.sphere.w + 1e-4, "{name}");
                }
                all.push(three);
            }
        }
        let mut wanted = shape.triangles.clone();
        wanted.sort_unstable();
        all.sort_unstable();
        assert_eq!(all, wanted, "{name}");
    }
}

#[test]
fn levels_have_no_holes_at_any_threshold() {
    for name in ["sphere", "capsule", "cylinder", "cone"] {
        let shape = make(name).unwrap();
        let cut = shape.cut().unwrap();
        let mut counts = Vec::new();
        let mut volumes = Vec::new();
        for step in 0..40 {
            let eye = Vec3::new(0.3, 0.2, 1.0) * (0.3 * 1.25f32.powi(step));
            let is_fine = |s: Vec4, error: f32| error * 300.0 <= (s.xyz().distance(eye) - s.w).max(0.05);
            assert!(cut.is_watertight_at(is_fine), "{name} has a hole at eye step {step}");
            let mut count = 0usize;
            let mut volume = 0.0f32;
            for ci in cut.select_clusters(is_fine) {
                let c = &cut.clusters[ci];
                for t in 0..c.triangles {
                    let p = cut.triangle_vertices(c, t).map(|v| cut.vertices[v as usize].position);
                    volume += p[0].dot(p[1].cross(p[2])) / 6.0;
                    count += 1;
                }
            }
            counts.push(count);
            volumes.push(volume);
        }
        assert!(counts[39] * 4 <= counts[0], "{name}: {counts:?}");
        assert!((volumes[39] / volumes[0] - 1.0).abs() < 0.20, "{name}: {volumes:?}");

        // Also test uniform global error thresholds across all recorded errors.
        for thresh in [0.0f32, 1e-4, 1e-3, 5e-3, 0.01, 0.05, 0.1, 1.0] {
            let fine = |_s: Vec4, err: f32| err <= thresh;
            assert!(cut.is_watertight_at(fine), "{name} hole at threshold {thresh}");
        }
    }
}

#[test]
fn multi_material_colors_skin_and_morphs() {
    let mut bld = multipart_building();
    let pool = Pool::new(4);
    let cut = bld.cut_parallel(&pool).unwrap();
    assert_eq!(cut.cluster_materials.len(), cut.clusters.len());
    assert_eq!(cut.colors.len(), cut.vertices.len());
    for (ci, c) in cut.clusters.iter().enumerate() {
        let m = cut.cluster_materials[ci];
        assert!(m <= 2, "unexpected material {m}");
        assert!(c.triangles > 0);
    }

    let tube = skinned_tube(24, 24);
    let scut = tube.cut_parallel(&pool).unwrap();
    assert!(scut.levels > 1);
    assert_eq!(scut.joints.len(), scut.vertices.len());
    assert_eq!(scut.weights.len(), scut.vertices.len());
    for w in &scut.weights {
        let sum = w.x + w.y + w.z + w.w;
        assert!((sum - 1.0).abs() < 1e-4, "skin weights not normalized: {w:?}");
    }

    bld.has_morphs = true;
    let mcut = bld.cut_parallel(&pool).unwrap();
    assert!(mcut.morph_level0_only);
    assert_eq!(mcut.levels, 1);
    assert!(mcut.clusters.iter().all(|c| c.above_error == f32::MAX));
}

#[test]
fn parallel_is_deterministic_bit_for_bit() {
    let rock = noise_rock(40, 64);
    let c1 = rock.cut_parallel(&Pool::new(1)).unwrap();
    let c8 = rock.cut_parallel(&Pool::new(8)).unwrap();
    assert_eq!(c1.vertices.len(), c8.vertices.len());
    assert_eq!(c1.clusters.len(), c8.clusters.len());
    assert_eq!(c1.corners, c8.corners);
    assert_eq!(c1.triangles, c8.triangles);
    assert_eq!(c1.cluster_materials, c8.cluster_materials);
    for (a, b) in c1.vertices.iter().zip(&c8.vertices) {
        assert_eq!(a.position.x.to_bits(), b.position.x.to_bits());
        assert_eq!(a.position.y.to_bits(), b.position.y.to_bits());
        assert_eq!(a.position.z.to_bits(), b.position.z.to_bits());
        assert_eq!(a.normal, b.normal);
    }
    for (a, b) in c1.clusters.iter().zip(&c8.clusters) {
        assert_eq!(a.own_error.to_bits(), b.own_error.to_bits());
        assert_eq!(a.above_error.to_bits(), b.above_error.to_bits());
    }
}

fn max_dist_to_source(src: &Shape, cut: &Cut, selected: &[usize]) -> f32 {
    let src_pts = &src.positions;
    let mut worst = 0.0f32;
    for &ci in selected {
        let c = &cut.clusters[ci];
        for t in 0..c.triangles {
            let tri = cut.triangle_vertices(c, t);
            for v in tri {
                let p = cut.vertices[v as usize].position;
                let mut best2 = f32::MAX;
                for &sp in src_pts {
                    best2 = best2.min((p - sp).length_squared());
                }
                worst = worst.max(best2.sqrt());
            }
        }
    }
    worst
}

fn total_area(cut: &Cut, selected: &[usize]) -> f32 {
    let mut area = 0.0f32;
    for &ci in selected {
        let c = &cut.clusters[ci];
        for t in 0..c.triangles {
            let [a, b, d] = cut.triangle_vertices(c, t).map(|v| cut.vertices[v as usize].position);
            area += (b - a).cross(d - a).length() * 0.5;
        }
    }
    area
}

#[test]
fn measure_five_shapes() {
    let pool = Pool::for_this_machine();
    let cases: [(&str, Shape, bool); 5] = [
        ("rock", noise_rock(48, 72), true),
        ("blob", implicit_blob(48, 72), true),
        ("building", multipart_building(), false),
        ("skinned_tube", skinned_tube(48, 48), true),
        ("foliage_cards", foliage_cards(320), false),
    ];
    for (name, shape, check_watertight) in cases {
        let t0 = Instant::now();
        let cut = shape.cut_parallel(&pool).unwrap();
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let mut errs: Vec<f32> = cut.clusters.iter().map(|c| c.own_error).collect();
        errs.sort_by(|a, b| a.total_cmp(b));
        errs.dedup_by(|a, b| (*a - *b).abs() <= 1e-6);
        let mut summary = Vec::new();
        let mut area0 = 0.0f32;
        let sample_errs: Vec<f32> = if errs.len() <= 5 {
            errs
        } else {
            let step = errs.len() - 1;
            vec![errs[0], errs[step / 4], errs[step / 2], errs[(step * 3) / 4], errs[step]]
        };
        for (idx, thr) in sample_errs.into_iter().enumerate() {
            let sel = cut.select_clusters(|_, e| e <= thr);
            let tris: u32 = sel.iter().map(|&ci| cut.clusters[ci].triangles).sum();
            let dist = max_dist_to_source(&shape, &cut, &sel);
            let a = total_area(&cut, &sel);
            if idx == 0 {
                area0 = a;
            }
            if check_watertight {
                assert!(cut.is_watertight_at(|_, e| e <= thr), "{name} leaked at err {thr}");
            }
            summary.push(format!("(t={tris}, d={dist:.4}, a={:.2})", a / area0.max(1e-6)));
        }
        println!("{name}: {:.2} ms, levels={}, {}", ms, cut.levels, summary.join(" "));
        if name == "foliage_cards" {
            let max_err = errs_last(&cut);
            let last_sel = cut.select_clusters(|_, e| e <= max_err);
            let last_area = total_area(&cut, &last_sel);
            assert!(last_area >= area0 * 0.65, "foliage vanished: {last_area} vs {area0}");
            let last_tris: u32 = last_sel.iter().map(|&ci| cut.clusters[ci].triangles).sum();
            assert!(last_tris < shape.triangles.len() as u32, "foliage did not simplify");
        }
    }
}

fn errs_last(cut: &Cut) -> f32 {
    cut.clusters.iter().map(|c| c.own_error).fold(0.0f32, f32::max)
}

#[test]
#[ignore]
fn bench_one_million_triangles() {
    // 1000 x 500 grid = 1,000,000 triangles.
    let (nx, nz) = (1001u32, 501u32);
    let mut pos = Vec::with_capacity((nx * nz) as usize);
    let mut nrm = Vec::with_capacity((nx * nz) as usize);
    let mut uvs = Vec::with_capacity((nx * nz) as usize);
    for z in 0..nz {
        for x in 0..nx {
            let fx = x as f32 * 0.01;
            let fz = z as f32 * 0.01;
            pos.push(Vec3::new(fx, aero_math::sin(fx * 2.0) * aero_math::cos(fz * 2.0) * 0.2, fz));
            nrm.push(Vec3::Y);
            uvs.push(Vec2::new(x as f32 / (nx - 1) as f32, z as f32 / (nz - 1) as f32));
        }
    }
    let mut tris = Vec::with_capacity(((nx - 1) * (nz - 1) * 2) as usize);
    for z in 0..nz - 1 {
        for x in 0..nx - 1 {
            let a = z * nx + x;
            tris.push([a, a + nx, a + 1]);
            tris.push([a + 1, a + nx, a + nx + 1]);
        }
    }
    assert_eq!(tris.len(), 1_000_000);
    let shape = Shape::new(pos, nrm, uvs, tris);
    let pool = Pool::for_this_machine();
    let t0 = Instant::now();
    let cut = shape.cut_parallel(&pool).unwrap();
    let secs = t0.elapsed().as_secs_f64();
    println!("1M tris ({} threads): {:.3} s, {} clusters, {} levels", pool.threads(), secs, cut.clusters.len(), cut.levels);
    assert!(secs < 1.5, "1M tris took {secs:.3}s > 1.5s budget");
}

/// Boxes with hard edges, three vertices for each triangle, that only touch or don't: like chairs, crates and fences.
#[test]
fn hard_edges_get_coarser_too() {
    let (mut positions, mut normals, mut triangles) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..60 {
        let at = Vec3::new((i % 10) as f32, (i / 10) as f32, 0.0) * 0.5;
        for side in 0..6 {
            let (axis, sign) = (side / 2, if side % 2 == 0 { 1.0 } else { -1.0 });
            let turned = |a: f32, b: f32, c: f32| match axis { 0 => Vec3::new(a, b, c), 1 => Vec3::new(c, a, b), _ => Vec3::new(b, c, a) };
            let quad = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(b, c): (f32, f32)| at + turned(sign, b * sign, c) * 0.2);
            for three in [[0, 1, 2], [0, 2, 3]] {
                let first = positions.len() as u32;
                positions.extend(three.map(|k: usize| quad[k]));
                normals.extend([turned(sign, 0.0, 0.0); 3]);
                triangles.push([first, first + 1, first + 2]);
            }
        }
    }
    let uvs = vec![Vec2::ZERO; positions.len()];
    let cut = Shape::new(positions, normals, uvs, triangles).cut().unwrap();
    let tops: Vec<&Cluster> = cut.clusters.iter().filter(|c| c.above_error == f32::MAX).collect();
    assert_eq!(tops.len(), 1, "one cluster stands for all when it is far");
    assert!(tops[0].triangles > 0);
    for threshold in [0.0f32, 0.01, 0.1, 0.3, 1.0] {
        assert!(cut.is_watertight_at(|_, error| error <= threshold), "a hole at {threshold}");
    }
}
