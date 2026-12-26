//! Renders flat front & side silhouettes against anatomy guide lines and checks slice measures.
use aero_shape::people::anatomy::{anchors_for, slice_bounds, y_at, SOLE_Y};
use aero_shape::people::human::build_humanoid_bare_mesh;
use aero_shape::people::spec::{parse_body_spec, BodySpec};
use std::io::Write;

const W_PER: usize = 240;
const H_IMG: usize = 420;
const VIEW_H: f32 = 2.05; // metres tall covering -0.98 .. +1.07
const VIEW_Y0: f32 = -0.98;
const VIEW_W: f32 = 1.25; // metres wide per panel

fn draw_line_h(buf: &mut [u8], img_w: usize, x0: usize, x1: usize, y_m: f32, rgb: [u8; 3]) {
    let py = ((1.0 - (y_m - VIEW_Y0) / VIEW_H) * H_IMG as f32).round() as isize;
    if py < 0 || py >= H_IMG as isize {
        return;
    }
    let y = py as usize;
    for x in x0..x1.min(img_w) {
        let i = (y * img_w + x) * 3;
        buf[i] = rgb[0];
        buf[i + 1] = rgb[1];
        buf[i + 2] = rgb[2];
    }
}

fn fill_tri(buf: &mut [u8], img_w: usize, ox: usize, p: [[f32; 2]; 3], rgb: [u8; 3]) {
    let to_px = |u: f32, y_m: f32| -> (f32, f32) {
        (ox as f32 + (u / VIEW_W + 0.5) * W_PER as f32, (1.0 - (y_m - VIEW_Y0) / VIEW_H) * H_IMG as f32)
    };
    let a = to_px(p[0][0], p[0][1]);
    let b = to_px(p[1][0], p[1][1]);
    let c = to_px(p[2][0], p[2][1]);
    let min_x = a.0.min(b.0).min(c.0).floor().max(ox as f32) as usize;
    let max_x = a.0.max(b.0).max(c.0).ceil().min((ox + W_PER - 1) as f32) as usize;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as usize;
    let max_y = a.1.max(b.1).max(c.1).ceil().min((H_IMG - 1) as f32) as usize;
    let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    if area.abs() < 1e-4 {
        return;
    }
    let inv = 1.0 / area;
    for py in min_y..=max_y {
        let y = py as f32 + 0.5;
        for px in min_x..=max_x {
            let x = px as f32 + 0.5;
            let w0 = ((b.0 - x) * (c.1 - y) - (b.1 - y) * (c.0 - x)) * inv;
            let w1 = ((c.0 - x) * (a.1 - y) - (c.1 - y) * (a.0 - x)) * inv;
            let w2 = 1.0 - w0 - w1;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let i = (py * img_w + px) * 3;
                buf[i] = rgb[0];
                buf[i + 1] = rgb[1];
                buf[i + 2] = rgb[2];
            }
        }
    }
}

fn check(label: &str, measured: Option<(f32, f32)>, want_w: f32, want_d: f32) {
    if let Some((mw, md)) = measured {
        let dw = (mw - want_w) * 100.0;
        let dd = (md - want_d) * 100.0;
        let flag = if dw.abs() > 1.0 || dd.abs() > 1.0 { " [!]" } else { " OK " };
        println!("  {flag} {label:10} w={mw:.3} (want {want_w:.3}, {dw:+.1}cm)  d={md:.3} (want {want_d:.3}, {dd:+.1}cm)");
    } else {
        println!("  [MISSING] {label}");
    }
}

fn main() {
    let cases = [
        ("male", "humanoid male"),
        ("male_strong", "humanoid male strong"),
        ("male_heavy", "humanoid male heavy"),
        ("female", "humanoid female"),
        ("female_slim", "humanoid female slim"),
        ("child", "humanoid child"),
    ];
    let img_w = W_PER * cases.len() * 2;
    let mut buf = vec![242u8; img_w * H_IMG * 3];

    for (ci, (tag, words)) in cases.iter().enumerate() {
        let BodySpec::Human(spec) = parse_body_spec(words).unwrap() else { unreachable!() };
        let (mesh, m, a) = build_humanoid_bare_mesh(&spec, 0);
        println!("=== {tag} (H={:.2}m, {:.1} heads, head={:.3}m, neck={:.3}m) ===", m.height, m.heads_tall, m.head_h, m.neck_h);
        let hx = m.hip_joint_x;
        check("neck", slice_bounds(&mesh.positions, y_at(m.h_neck_base + m.neck_h * 0.65), 0.012, -0.15, 0.15), m.neck_w, m.neck_d);
        check("chest", slice_bounds(&mesh.positions, y_at(m.h_chest), 0.018, -m.chest_w * 0.56, m.chest_w * 0.56), m.chest_w, m.chest_d + m.bust_proj);
        check("waist", slice_bounds(&mesh.positions, y_at(m.h_waist), 0.018, -m.waist_w * 0.56, m.waist_w * 0.56), m.waist_w, m.waist_d);
        check("hip", slice_bounds(&mesh.positions, y_at(m.h_hip), 0.018, -m.hip_w * 0.58, m.hip_w * 0.58), m.hip_w, m.hip_d);
        check("thigh_l", slice_bounds(&mesh.positions, y_at(m.h_crotch - m.head_h * 0.30), 0.016, -hx - 0.12, -0.002), m.thigh_w, m.thigh_d);
        check("knee_l", slice_bounds(&mesh.positions, y_at(m.h_knee), 0.016, -hx - 0.10, -0.002), m.knee_w, m.knee_d);
        check("calf_l", slice_bounds(&mesh.positions, y_at(m.h_calf), 0.016, -hx - 0.10, -0.002), m.calf_w, m.calf_d);
        check("ankle_l", slice_bounds(&mesh.positions, y_at(m.h_ankle + 0.018), 0.010, -hx - 0.08, -0.002), m.ankle_w, m.ankle_d);
        let _ = a;
        let _ = anchors_for(&m);

        let ox_front = ci * W_PER * 2;
        let ox_side = ox_front + W_PER;
        // Draw anatomy plate lines: blue = head grid, red = crotch/waist/chin, grey = ground.
        for hi in 0..=8 {
            let yh = SOLE_Y + m.head_h * hi as f32;
            draw_line_h(&mut buf, img_w, ox_front, ox_side + W_PER, yh, [205, 218, 232]);
        }
        draw_line_h(&mut buf, img_w, ox_front, ox_side + W_PER, SOLE_Y, [60, 60, 60]);
        draw_line_h(&mut buf, img_w, ox_front, ox_side + W_PER, y_at(m.h_crotch), [220, 90, 90]);
        draw_line_h(&mut buf, img_w, ox_front, ox_side + W_PER, y_at(m.h_waist), [80, 170, 80]);
        draw_line_h(&mut buf, img_w, ox_front, ox_side + W_PER, y_at(m.h_chin), [180, 120, 50]);
        draw_line_h(&mut buf, img_w, ox_front, ox_side + W_PER, y_at(m.h_crown), [180, 120, 50]);

        for tri in mesh.indices.chunks_exact(3) {
            let p0 = mesh.positions[tri[0] as usize];
            let p1 = mesh.positions[tri[1] as usize];
            let p2 = mesh.positions[tri[2] as usize];
            fill_tri(&mut buf, img_w, ox_front, [[p0.x, p0.y], [p1.x, p1.y], [p2.x, p2.y]], [42, 48, 56]);
            fill_tri(&mut buf, img_w, ox_side, [[p0.z, p0.y], [p1.z, p1.y], [p2.z, p2.y]], [64, 52, 48]);
        }
        // Subtle panel divider.
        for py in 0..H_IMG {
            let i = (py * img_w + ox_front) * 3;
            buf[i] = 160; buf[i + 1] = 160; buf[i + 2] = 160;
        }
    }

    let out_path = "/home/amrhares/engine-work/now-agents/engine/.aero/people-shots/silhouettes.ppm";
    std::fs::create_dir_all("/home/amrhares/engine-work/now-agents/engine/.aero/people-shots").ok();
    let mut f = std::fs::File::create(out_path).unwrap();
    write!(f, "P6\n{} {}\n255\n", img_w, H_IMG).unwrap();
    f.write_all(&buf).unwrap();
    println!("Wrote {out_path}");
}
