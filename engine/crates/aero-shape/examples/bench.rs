//! Benchmark for procedural primitives, Loop subdivision, and CSG booleans.
use aero_math::Vec3;
use aero_shape::{beveled_box, boolean_op, cylinder, icosphere, loop_subdivide, BoolOp};
use std::time::Instant;

fn main() {
    let t0 = Instant::now();
    let b = beveled_box(Vec3::new(1.0, 0.5, 1.5), 0.1, 4);
    println!("beveled_box(segs=4): {:.2} ms, {} tris", t0.elapsed().as_secs_f64() * 1000.0, b.tri_count());

    let t1 = Instant::now();
    let s = icosphere(1.0, 3);
    println!("icosphere(subdiv=3): {:.2} ms, {} tris", t1.elapsed().as_secs_f64() * 1000.0, s.tri_count());

    let t2 = Instant::now();
    let sub = loop_subdivide(&beveled_box(Vec3::ONE, 0.0, 0), 2);
    println!("loop_subdivide(box, 2): {:.2} ms, {} tris", t2.elapsed().as_secs_f64() * 1000.0, sub.tri_count());

    let a = beveled_box(Vec3::ONE, 0.0, 0);
    let mut c = cylinder(0.4, 3.0, 16);
    c.transform(&aero_math::Affine::at(Vec3::new(0.2, 0.0, 0.1)));
    let t3 = Instant::now();
    let diff = boolean_op(&a, &c, BoolOp::Difference);
    println!(
        "boolean box - cylinder(16): {:.2} ms, {} tris, closed={}, vol={:.4}",
        t3.elapsed().as_secs_f64() * 1000.0,
        diff.tri_count(),
        diff.is_closed_manifold(),
        diff.signed_volume()
    );

    let sa = icosphere(1.0, 4); // 5120 tris
    let mut sb = icosphere(1.0, 4); // 5120 tris
    sb.transform(&aero_math::Affine::at(Vec3::new(0.7, 0.2, 0.1)));
    for (label, op) in [
        ("union", BoolOp::Union),
        ("diff", BoolOp::Difference),
        ("inter", BoolOp::Intersection),
    ] {
        let t = Instant::now();
        let res = boolean_op(&sa, &sb, op);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        println!(
            "boolean sphere5k {label} sphere5k: {ms:.2} ms, {} tris, closed={}, vol={:.4} ({})",
            res.tri_count(),
            res.is_closed_manifold(),
            res.signed_volume(),
            res.manifold_report()
        );
    }
}
