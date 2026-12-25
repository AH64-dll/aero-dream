use crate::*;
use aero_jobs::Pool;

#[test]
fn all_42_materials_valid_pbr_and_seamless() {
    assert_eq!(MAT_NAMES.len(), 42);
    assert_eq!(MatKind::ALL.len(), 42);
    let pool = Pool::new(4);
    for &kind in &MatKind::ALL {
        let name = kind.canonical_name();
        assert_eq!(MatKind::from_name(name), Some(kind), "roundtrip {name}");
        let maps = paint_named(kind, 64, 1, &pool).expect("generate material");
        let n = 64usize;
        assert_eq!(maps.base_color.pixels.len(), n * n * 4);
        assert_eq!(maps.normal.pixels.len(), n * n * 4);
        assert_eq!(maps.roughness.len(), n * n);
        assert_eq!(maps.metalness.len(), n * n);
        assert_eq!(maps.height.len(), n * n);
        assert_eq!(maps.occlusion.len(), n * n);
        assert_eq!(maps.orm.pixels.len(), n * n * 4);

        // Normals point outward (tangent Z > 128).
        let avg_nz: f32 = maps.normal.pixels.iter().skip(2).step_by(4).map(|&b| b as f32).sum::<f32>() / (n * n) as f32;
        assert!(avg_nz > 165.0, "{name}: avg normal Z too low ({avg_nz})");

        // Metalness sanity check.
        let avg_metal: f32 = maps.metalness.iter().map(|&b| b as f32 / 255.0).sum::<f32>() / (n * n) as f32;
        match kind {
            MatKind::BrushedSteel | MatKind::Copper | MatKind::Gold | MatKind::SheetMetal => {
                assert!(avg_metal > 0.75, "{name}: expected metallic, got {avg_metal}");
            }
            MatKind::Oak | MatKind::Marble | MatKind::ClayBrick | MatKind::Snow | MatKind::Linen | MatKind::Rubber => {
                assert!(avg_metal < 0.05, "{name}: expected dielectric, got {avg_metal}");
            }
            _ => {}
        }

        // Physical albedo sanity (no clipped pure-white snow/wall except specular metals).
        let avg_lum: f32 = maps
            .base_color
            .pixels
            .chunks_exact(4)
            .map(|p| (p[0] as f32 * 0.2126 + p[1] as f32 * 0.7152 + p[2] as f32 * 0.0722) / 255.0)
            .sum::<f32>()
            / (n * n) as f32;
        assert!(avg_lum > 0.05 && avg_lum < 0.96, "{name}: suspicious avg sRGB lum {avg_lum}");

        // Seamless edge continuity: wrap difference must not exceed interior gradient spikes.
        let h_diff = |a: usize, b: usize| (maps.height[a] as i32 - maps.height[b] as i32).abs();
        let wrap_x: f32 = (0..n).map(|y| h_diff(y * n, y * n + n - 1) as f32).sum::<f32>() / n as f32;
        let max_row_x = (0..n - 1)
            .map(|x| (0..n).map(|y| h_diff(y * n + x, y * n + x + 1) as f32).sum::<f32>() / n as f32)
            .fold(0.0f32, f32::max);
        assert!(wrap_x <= max_row_x * 1.15 + 4.0, "{name}: X seam wrap={wrap_x:.1} max_inner={max_row_x:.1}");
        let wrap_y: f32 = (0..n).map(|x| h_diff(x, (n - 1) * n + x) as f32).sum::<f32>() / n as f32;
        let max_row_y = (0..n - 1)
            .map(|y| (0..n).map(|x| h_diff(y * n + x, (y + 1) * n + x) as f32).sum::<f32>() / n as f32)
            .fold(0.0f32, f32::max);
        assert!(wrap_y <= max_row_y * 1.15 + 4.0, "{name}: Y seam wrap={wrap_y:.1} max_inner={max_row_y:.1}");
    }
}

#[test]
fn deterministic_across_thread_counts() {
    let recipe = "mix (oak planks=6 wear=0.35) (moss) by height | wet 0.3 | dirt 0.15";
    let m1 = paint(recipe, 128, &Pool::new(1)).unwrap();
    let m4 = paint(recipe, 128, &Pool::new(4)).unwrap();
    let m8 = paint(recipe, 128, &Pool::new(8)).unwrap();
    assert_eq!(m1.base_color.pixels, m4.base_color.pixels);
    assert_eq!(m1.base_color.pixels, m8.base_color.pixels);
    assert_eq!(m1.normal.pixels, m8.normal.pixels);
    assert_eq!(m1.orm.pixels, m8.orm.pixels);
    assert_eq!(m1.height, m8.height);
}

#[test]
fn dsl_recipes_errors_and_never_panics() {
    let good = [
        "oak planks=6 wear=0.4 | wet 0.3",
        "mix brick moss by height",
        "mix (clay brick rows=8 cols=4) (moss) by noise scale=3 | wet 0.25",
        "mix stone snow by up | tint #d0dce8",
        "brushed steel | rust 0.3 | wear 0.2",
        "rusty iron | tile 2",
        "mix copper gold by 0.5",
        "painted metal chips=0.6",
        "sheet metal rows=3 cols=3 rivets=1",
    ];
    let pool = Pool::new(2);
    for r in good {
        let m = paint(r, 32, &pool).unwrap_or_else(|e| panic!("recipe failed: {r}: {e}"));
        assert_eq!(m.size, 32);
    }

    let bad = ["", "   ", "unknown_mat", "oak | ", "oak | badmod 0.5", "mix brick", "mix brick moss by (", "oak planks=abc", "oak tint=zzz"];
    for b in bad {
        let err = parse_recipe(b).expect_err(&format!("expected error for '{b}'"));
        assert!(!err.message.is_empty() && !err.hint.is_empty());
    }

    // Hostile fuzz input never panics.
    let mut state = 0x1234_5678_9abc_def0u64;
    let alphabet = b"oakbrickmix()|=0123456789.,# \t\n\x00xyz";
    for _ in 0..2000 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let len = (state >> 48) as usize % 64;
        let mut s = String::with_capacity(len);
        for _ in 0..len {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            s.push(alphabet[(state >> 32) as usize % alphabet.len()] as char);
        }
        let _ = parse_recipe(&s);
    }
}

#[test]
fn normals_match_height_slope_and_bc_packing_works() {
    let pool = Pool::new(4);
    let (maps, mips) = paint_with_mips("clay brick rows=8 cols=4", 64, &pool).unwrap();
    // Horizontal brick edge: verify tangent normal points against height increase.
    let mut aligned = 0i32;
    let mut checked = 0i32;
    let n = 64usize;
    for y in 1..n - 1 {
        for x in 1..n - 1 {
            let dh = maps.height[y * n + x + 1] as i32 - maps.height[y * n + x - 1] as i32;
            if dh.abs() > 25 {
                let nx = maps.normal.pixels[(y * n + x) * 4] as i32 - 128;
                if (dh > 0 && nx < 0) || (dh < 0 && nx > 0) {
                    aligned += 1;
                }
                checked += 1;
            }
        }
    }
    assert!(checked > 20 && aligned * 10 >= checked * 9, "normal/height alignment {aligned}/{checked}");
    assert_eq!(mips.base_color.len(), 7);
    let packed = pack_bc(&mips, &pool).unwrap();
    assert_eq!(packed.base_color_bc7.len(), 7);
    assert_eq!(packed.normal_bc5.len(), 7);
    assert_eq!(packed.orm_bc7.len(), 7);
    assert_eq!(packed.base_color_bc7[0].len(), (64 / 4) * (64 / 4) * 16);
}
