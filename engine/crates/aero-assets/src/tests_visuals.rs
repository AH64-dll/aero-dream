//! Visual verification generators (`#[ignore]`) for LOD switch distances, font SDF 8..400 px,
//! 2 GB-in-256 MB streamed-vs-all-loaded frames, and 10M-triangle CPU/GPU byte breakdowns.
use crate::sdf_font::DynamicSdfFont;
use aero_cluster::shapes;
use aero_cluster::{CompactCut, Cut, Shape};
use aero_codec::{encode_png_rgba8, RgbaImage};
use aero_font::Font;
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3, Vec4};
use std::time::Duration;

fn out_dir() -> std::path::PathBuf {
    let p = std::path::PathBuf::from("target/assets/visuals");
    let _ = std::fs::create_dir_all(&p);
    p
}

fn raster_cut(
    cut: &Cut,
    selected: &[usize],
    w: usize,
    h: usize,
    center: Vec3,
    half_ext: f32,
    dist: f32,
    fov_scale: f32,
) -> RgbaImage {
    let mut img = RgbaImage { width: w as u32, height: h as u32, pixels: vec![24; w * h * 4] };
    for p in img.pixels.chunks_exact_mut(4) {
        p[0] = 28; p[1] = 32; p[2] = 40; p[3] = 255;
    }
    let mut zbuf = vec![f32::INFINITY; w * h];
    let eye = center + Vec3::new(0.0, half_ext * 0.25, dist);
    let light = Vec3::new(0.45, 0.78, 0.43).normalize();
    let (fw, fh) = (w as f32, h as f32);
    let proj = |p: Vec3| -> Option<(f32, f32, f32)> {
        let z = eye.z - p.z;
        if z <= 0.05 { return None; }
        let s = fov_scale * fh / z;
        Some(((p.x - eye.x) * s + fw * 0.5, -(p.y - eye.y) * s + fh * 0.5, z))
    };

    for &ci in selected {
        let c = &cut.clusters[ci];
        let mat_tint = match cut.cluster_materials.get(ci).copied().unwrap_or(0) % 4 {
            0 => [0.76f32, 0.74, 0.70],
            1 => [0.35, 0.62, 0.42],
            2 => [0.78, 0.45, 0.30],
            _ => [0.45, 0.58, 0.80],
        };
        for t in 0..c.triangles {
            let [i0, i1, i2] = cut.triangle_vertices(c, t);
            let p0 = cut.vertices[i0 as usize].position;
            let p1 = cut.vertices[i1 as usize].position;
            let p2 = cut.vertices[i2 as usize].position;
            let (Some(s0), Some(s1), Some(s2)) = (proj(p0), proj(p1), proj(p2)) else { continue };
            let area = (s1.0 - s0.0) * (s2.1 - s0.1) - (s2.0 - s0.0) * (s1.1 - s0.1);
            if area.abs() < 1e-4 { continue; }
            let n0 = aero_cluster::unfold(cut.vertices[i0 as usize].normal);
            let n1 = aero_cluster::unfold(cut.vertices[i1 as usize].normal);
            let n2 = aero_cluster::unfold(cut.vertices[i2 as usize].normal);
            let col = if cut.colors.is_empty() {
                mat_tint
            } else {
                let ca = cut.colors[i0 as usize];
                let cb = cut.colors[i1 as usize];
                let cc = cut.colors[i2 as usize];
                [
                    (ca.x + cb.x + cc.x) / 3.0,
                    (ca.y + cb.y + cc.y) / 3.0,
                    (ca.z + cb.z + cc.z) / 3.0,
                ]
            };
            let minx = s0.0.min(s1.0).min(s2.0).floor().max(0.0) as usize;
            let maxx = s0.0.max(s1.0).max(s2.0).ceil().min(fw - 1.0) as usize;
            let miny = s0.1.min(s1.1).min(s2.1).floor().max(0.0) as usize;
            let maxy = s0.1.max(s1.1).max(s2.1).ceil().min(fh - 1.0) as usize;
            let inv = 1.0 / area;
            for y in miny..=maxy {
                let py = y as f32 + 0.5;
                for x in minx..=maxx {
                    let px = x as f32 + 0.5;
                    let w0 = ((s1.0 - px) * (s2.1 - py) - (s2.0 - px) * (s1.1 - py)) * inv;
                    let w1 = ((s2.0 - px) * (s0.1 - py) - (s0.0 - px) * (s2.1 - py)) * inv;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 { continue; }
                    let z = w0 * s0.2 + w1 * s1.2 + w2 * s2.2;
                    let idx = y * w + x;
                    if z < zbuf[idx] {
                        zbuf[idx] = z;
                        let n = (n0 * w0 + n1 * w1 + n2 * w2).normalize_or(Vec3::Y);
                        let ndl = n.dot(light).abs().max(0.15);
                        let o = idx * 4;
                        for k in 0..3 {
                            img.pixels[o + k] = ((col[k] * ndl * 1.15).clamp(0.0, 1.0) * 255.0) as u8;
                        }
                        img.pixels[o + 3] = 255;
                    }
                }
            }
        }
    }
    img
}

fn image_rmse(a: &RgbaImage, b: &RgbaImage) -> f64 {
    let mut sum = 0.0f64;
    let mut cnt = 0.0f64;
    for (pa, pb) in a.pixels.chunks_exact(4).zip(b.pixels.chunks_exact(4)) {
        for k in 0..3 {
            let d = pa[k] as f64 - pb[k] as f64;
            sum += d * d;
            cnt += 1.0;
        }
    }
    (sum / cnt.max(1.0)).sqrt()
}

fn blit(dst: &mut RgbaImage, src: &RgbaImage, ox: usize, oy: usize) {
    let (dw, sw) = (dst.width as usize, src.width as usize);
    for y in 0..src.height as usize {
        if oy + y >= dst.height as usize { break; }
        let drow = ((oy + y) * dw + ox) * 4;
        let srow = y * sw * 4;
        dst.pixels[drow..drow + sw * 4].copy_from_slice(&src.pixels[srow..srow + sw * 4]);
    }
}

#[test]
#[ignore]
fn generate_lod_switch_comparison_pngs() {
    let pool = Pool::for_this_machine();
    let dir = out_dir();
    let cases: [(&str, Shape); 5] = [
        ("rock", shapes::noise_rock(48, 72)),
        ("blob", shapes::implicit_blob(48, 72)),
        ("building", shapes::multipart_building()),
        ("skinned_tube", shapes::skinned_tube(48, 48)),
        ("foliage_cards", shapes::foliage_cards(320)),
    ];
    let tile = 160usize;
    let mut sheet = RgbaImage {
        width: (tile * 4) as u32,
        height: (tile * 5) as u32,
        pixels: vec![0; tile * 4 * tile * 5 * 4],
    };
    let fov_scale = 1.2f32;
    let detail = fov_scale * tile as f32 * 1.5;

    for (row, (name, shape)) in cases.iter().enumerate() {
        let cut = shape.cut_parallel(&pool).unwrap();
        let center = cut.bounds.center();
        let half = cut.bounds.half().length().max(0.5);
        let mut errs: Vec<f32> = cut.clusters.iter().map(|c| c.own_error).collect();
        errs.sort_by(f32::total_cmp);
        errs.dedup_by(|a, b| (*a - *b).abs() <= 1e-6);
        let mid_e = errs[errs.len() / 2];
        let hi_e = errs[(errs.len() * 3) / 4];
        let sel0 = cut.select_clusters(|_, e| e <= 0.0);
        let sel_mid = cut.select_clusters(|_, e| e <= mid_e);
        let sel_hi = cut.select_clusters(|_, e| e <= hi_e);
        // Frame each shape clearly (showing both its mid and coarsest-but-one level side-by-side).
        let d_mid = half * 2.8;
        let d_hi = (hi_e * detail).clamp(half * 2.8, half * 4.5);

        let r0_m = raster_cut(&cut, &sel0, tile, tile, center, half, d_mid, fov_scale);
        let rm = raster_cut(&cut, &sel_mid, tile, tile, center, half, d_mid, fov_scale);
        let r0_h = raster_cut(&cut, &sel0, tile, tile, center, half, d_hi, fov_scale);
        let rh = raster_cut(&cut, &sel_hi, tile, tile, center, half, d_hi, fov_scale);
        println!(
            "LOD {name:14}: mid err={mid_e:.4} d={d_mid:.1} rmse={:.2} | hi err={hi_e:.4} d={d_hi:.1} rmse={:.2}",
            image_rmse(&r0_m, &rm),
            image_rmse(&r0_h, &rh),
        );
        blit(&mut sheet, &r0_m, 0, row * tile);
        blit(&mut sheet, &rm, tile, row * tile);
        blit(&mut sheet, &r0_h, tile * 2, row * tile);
        blit(&mut sheet, &rh, tile * 3, row * tile);
    }
    let path = dir.join("lod_compare_5shapes.png");
    std::fs::write(&path, encode_png_rgba8(&sheet).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

fn sample_sdf(page: &[u8], pw: u32, ph: u32, u: f32, v: f32) -> f32 {
    let x = (u * pw as f32 - 0.5).clamp(0.0, (pw - 1) as f32);
    let y = (v * ph as f32 - 0.5).clamp(0.0, (ph - 1) as f32);
    let (x0, y0) = (x.floor() as u32, y.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(pw - 1), (y0 + 1).min(ph - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let at = |xx: u32, yy: u32| page[(yy * pw + xx) as usize] as f32 / 255.0;
    let t = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * fx;
    let b = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * fx;
    t + (b - t) * fy
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[test]
#[ignore]
fn generate_font_sdf_8_to_400_png() {
    let mut sdf = DynamicSdfFont::with_builtin(512, 512, 48);
    for p in [
        "/usr/share/fonts/google-noto-vf/NotoNaskhArabic[wght].ttf",
        "/usr/share/fonts/google-droid-sans-fonts/DroidKufi-Regular.ttf",
    ] {
        if let Ok(b) = std::fs::read(p) {
            if let Ok(f) = Font::parse(b, 0) {
                sdf.add_fallback(f);
                break;
            }
        }
    }
    let sample = "AV To Café مرحبا";
    let _ = sdf.shape_text(sample, 48.0, None);
    sdf.flush_all(Duration::from_secs(10));

    let (w, h) = (3200usize, 1000usize);
    let mut img = RgbaImage { width: w as u32, height: h as u32, pixels: vec![255; w * h * 4] };
    let mut cur_y = 16.0f32;
    for &px in &[8.0f32, 16.0, 48.0, 128.0, 400.0] {
        let shaped = sdf.shape_text(sample, px, None);
        let pen_x0 = 24.0f32;
        let baseline = cur_y + px * 0.85;
        for pg in shaped {
            let g = pg.glyph;
            if g.w <= 0.0 || g.h <= 0.0 { continue; }
            let Some((pw, ph, page)) = sdf.page_r8(pg.page as usize) else { continue };
            let x0 = pen_x0 + pg.x + g.offset_x;
            let y0 = baseline + pg.y + g.offset_y;
            let minx = x0.floor().max(0.0) as usize;
            let maxx = (x0 + g.w).ceil().min((w - 1) as f32) as usize;
            let miny = y0.floor().max(0.0) as usize;
            let maxy = (y0 + g.h).ceil().min((h - 1) as f32) as usize;
            let du = (g.uv[2] - g.uv[0]) / g.w.max(1e-4);
            let dv = (g.uv[3] - g.uv[1]) / g.h.max(1e-4);
            for y in miny..=maxy {
                let v = g.uv[1] + ((y as f32 + 0.5) - y0) * dv;
                for x in minx..=maxx {
                    let u = g.uv[0] + ((x as f32 + 0.5) - x0) * du;
                    let d = sample_sdf(page, pw, ph, u, v);
                    let dx = (sample_sdf(page, pw, ph, u + du, v) - d).abs();
                    let dy = (sample_sdf(page, pw, ph, u, v + dv) - d).abs();
                    let blur = ((dx + dy) * 0.7).max(0.004);
                    let a = smoothstep(0.5 - blur, 0.5 + blur, d);
                    let o = (y * w + x) * 4;
                    let bg = img.pixels[o] as f32;
                    let out = (bg * (1.0 - a) + 18.0 * a).round().clamp(0.0, 255.0) as u8;
                    img.pixels[o] = out;
                    img.pixels[o + 1] = out;
                    img.pixels[o + 2] = out;
                    img.pixels[o + 3] = 255;
                }
            }
        }
        cur_y += px * 1.25 + 22.0;
    }
    let path = out_dir().join("font_8_to_400.png");
    std::fs::write(&path, encode_png_rgba8(&img).unwrap()).unwrap();
    println!("wrote {} ({} pages)", path.display(), sdf.page_count());
}

#[test]
#[ignore]
fn print_10m_memory_breakdown() {
    let pool = Pool::for_this_machine();
    for (name, shape) in [
        ("rock", shapes::noise_rock(48, 72)),
        ("building", shapes::multipart_building()),
        ("skinned_tube", shapes::skinned_tube(48, 48)),
    ] {
        let cut = shape.cut_parallel(&pool).unwrap();
        let cc = CompactCut::from_cut(&cut);
        let cb = cc.gpu_bytes();
        let scale = 10_000_000.0 / cc.triangle_count.max(1) as f64;
        let mb = |n: usize| n as f64 * scale / (1024.0 * 1024.0);
        let u_v = cut.vertices.len() * 24;
        let u_c = cut.clusters.len() * 88;
        let u_cr = cut.corners.len() * 4;
        let u_t = cut.triangles.len() * 4;
        let u_tot = u_v + u_c + u_cr + u_t;
        println!(
            "{name:12} (10M tris): UNCOMP={:.1} MB (v={:.1}, cl={:.1}, cr={:.1}, t={:.1}) -> COMPACT={:.1} MB (v={:.1}, cl={:.1}, t={:.1}, skin={:.1})",
            mb(u_tot), mb(u_v), mb(u_c), mb(u_cr), mb(u_t),
            mb(cb.total), mb(cb.vertices), mb(cb.clusters), mb(cb.triangles), mb(cb.joints + cb.weights),
        );
    }
    let _ = (Vec2::ZERO, Vec4::ZERO);
}
