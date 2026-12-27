//! Deterministic parallel material map, normal, crevice AO, mip-chain, and BC7/BC5 generator.
use crate::dsl::{parse_recipe, Recipe};
use crate::mat::{default_normal_scale, MatKind, MaterialParams};
use crate::noise::{clamp01, SrgbLut};
use crate::{PaintError, Result};
use aero_codec::{
    encode_bc5, encode_bc7, generate_mip_chain, generate_normal_and_orm_mips, pack_orm, MipKind,
    RgbaImage,
};
use aero_jobs::Pool;

/// Seamless PBR maps for one material at resolution `size x size`.
#[derive(Clone, Debug)]
pub struct MaterialMaps {
    pub size: u32,
    pub base_color: RgbaImage, // sRGB RGBA8 (alpha = 255, or less where a net has its holes)
    pub normal: RgbaImage,     // Linear tangent-space XYZ RGBA8
    pub roughness: Vec<u8>,    // Linear R8
    pub metalness: Vec<u8>,    // Linear R8
    pub height: Vec<u8>,       // Linear R8
    pub occlusion: Vec<u8>,    // Linear R8
    pub emissive: Vec<u8>,     // Linear R8 (e.g. lava magma cracks)
    pub orm: RgbaImage,        // Packed AO (R), Roughness (G), Metalness (B)
}

/// Complete mip chains for GPU upload.
#[derive(Clone, Debug)]
pub struct MipMaps {
    pub base_color: Vec<RgbaImage>,
    pub normal: Vec<RgbaImage>,
    pub orm: Vec<RgbaImage>,
}

/// BC7/BC5 block-compressed mip chains ready for streaming or `.aero` asset packs.
#[derive(Clone, Debug)]
pub struct PackedMaps {
    pub size: u32,
    pub base_color_bc7: Vec<Vec<u8>>,
    pub normal_bc5: Vec<Vec<u8>>,
    pub orm_bc7: Vec<Vec<u8>>,
}

/// Generate a material by recipe text (e.g. `"oak planks=6 wear=0.4 | wet 0.3"`).
pub fn paint(recipe: &str, size: u32, pool: &Pool) -> Result<MaterialMaps> {
    let ast = parse_recipe(recipe)?;
    let strength = match &ast {
        Recipe::Base { params, .. } => params.normal_strength,
        _ => 1.0,
    };
    let n_scale = default_normal_scale(ast.primary_kind()) * strength;
    eval_recipe(&ast, size, n_scale, pool)
}

/// Generate a built-in material directly by `MatKind` and seed.
pub fn paint_named(kind: MatKind, size: u32, seed: u32, pool: &Pool) -> Result<MaterialMaps> {
    let ast = Recipe::Base { kind, params: MaterialParams { seed, ..Default::default() } };
    eval_recipe(&ast, size, default_normal_scale(kind), pool)
}

/// Generate material maps plus full sRGB, normal, and Toksvig-filtered ORM mip chains.
pub fn paint_with_mips(recipe: &str, size: u32, pool: &Pool) -> Result<(MaterialMaps, MipMaps)> {
    let maps = paint(recipe, size, pool)?;
    let base_color = generate_mip_chain(&maps.base_color, MipKind::ColorSrgb);
    let (normal, orm) = generate_normal_and_orm_mips(&maps.normal, &maps.orm);
    Ok((maps, MipMaps { base_color, normal, orm }))
}

/// Compress a `MaterialMaps` mip chain into BC7 (albedo + ORM) and BC5 (normal XY).
pub fn pack_bc(mips: &MipMaps, pool: &Pool) -> Result<PackedMaps> {
    let size = mips.base_color.first().map(|m| m.width).unwrap_or(0);
    let mut base_color_bc7 = Vec::with_capacity(mips.base_color.len());
    for lvl in &mips.base_color {
        base_color_bc7.push(
            encode_bc7(lvl, pool).map_err(|e| PaintError::new(format!("BC7 albedo failed: {e}"), ""))?,
        );
    }
    let mut orm_bc7 = Vec::with_capacity(mips.orm.len());
    for lvl in &mips.orm {
        orm_bc7.push(
            encode_bc7(lvl, pool).map_err(|e| PaintError::new(format!("BC7 ORM failed: {e}"), ""))?,
        );
    }
    let mut normal_bc5 = Vec::with_capacity(mips.normal.len());
    for lvl in &mips.normal {
        let mut rg = Vec::with_capacity((lvl.width * lvl.height * 2) as usize);
        for px in lvl.pixels.chunks_exact(4) {
            rg.push(px[0]);
            rg.push(px[1]);
        }
        normal_bc5.push(
            encode_bc5(lvl.width, lvl.height, &rg, pool)
                .map_err(|e| PaintError::new(format!("BC5 normal failed: {e}"), ""))?,
        );
    }
    Ok(PackedMaps { size, base_color_bc7, normal_bc5, orm_bc7 })
}

fn eval_recipe(recipe: &Recipe, size: u32, normal_scale: f32, pool: &Pool) -> Result<MaterialMaps> {
    if size < 4 || size > 4096 {
        return Err(PaintError::new(
            format!("size {size} out of range"),
            "choose a resolution between 4 and 4096 (e.g. 512 or 1024)",
        ));
    }
    let n = size as usize;
    let total = n * n;
    let inv_n = 1.0 / n as f32;
    let lut = SrgbLut::build();
    let has_holes = recipe.primary_kind().has_holes();

    let mut base_px = vec![0u8; total * 4];
    let mut heights = vec![0.0f32; total];
    let mut rough = vec![0u8; total];
    let mut metal = vec![0u8; total];
    let mut height_u8 = vec![0u8; total];
    let mut emit_u8 = vec![0u8; total];

    let h_ptr = SendPtr(heights.as_mut_ptr());
    let b_ptr = SendPtrU8(base_px.as_mut_ptr());
    let r_ptr = SendPtrU8(rough.as_mut_ptr());
    let m_ptr = SendPtrU8(metal.as_mut_ptr());
    let e_ptr = SendPtrU8(emit_u8.as_mut_ptr());
    let grain = (n / 16).max(4);
    pool.run(n, grain, &|rows| {
        for y in rows {
            let v = (y as f32 + 0.5) * inv_n;
            let row_off = y * n;
            for x in 0..n {
                let u = (x as f32 + 0.5) * inv_n;
                let s = recipe.eval(u, v);
                let i = row_off + x;
                unsafe {
                    *h_ptr.ptr().add(i) = s.height;
                    let bp = b_ptr.ptr().add(i * 4);
                    *bp = lut.encode(s.albedo[0]);
                    *bp.add(1) = lut.encode(s.albedo[1]);
                    *bp.add(2) = lut.encode(s.albedo[2]);
                    *bp.add(3) = if has_holes { (clamp01(s.height * 1.6) * 255.0) as u8 } else { 255 };
                    *r_ptr.ptr().add(i) = (clamp01(s.rough) * 255.0 + 0.5) as u8;
                    *m_ptr.ptr().add(i) = (clamp01(s.metal) * 255.0 + 0.5) as u8;
                    *e_ptr.ptr().add(i) = (clamp01(s.emit) * 255.0 + 0.5) as u8;
                }
            }
        }
    });
    for (dst, &hv) in height_u8.iter_mut().zip(&heights) {
        *dst = (clamp01(hv) * 255.0 + 0.5) as u8;
    }

    // Pass 2: toroidal Scharr normals + 2-radius 8-tap crevice ambient occlusion.
    let mut norm_px = vec![0u8; total * 4];
    let mut ao = vec![0u8; total];
    let n_ptr = SendPtrU8(norm_px.as_mut_ptr());
    let ao_ptr = SendPtrU8(ao.as_mut_ptr());
    let h_ref = &heights;
    let slope_k = normal_scale * (n as f32 / 512.0).max(0.25) * 0.5;
    let r1 = (n / 128).max(1) as isize;
    let r2 = (n / 32).max(2) as isize;
    pool.run(n, grain, &|rows| {
        let sample_h = |ix: isize, iy: isize| -> f32 {
            let wx = ix.rem_euclid(n as isize) as usize;
            let wy = iy.rem_euclid(n as isize) as usize;
            h_ref[wy * n + wx]
        };
        for y in rows {
            let iy = y as isize;
            let row_off = y * n;
            for x in 0..n {
                let ix = x as isize;
                // Scharr 3x3 gradient on seamless toroidal height field.
                let h00 = sample_h(ix - 1, iy - 1);
                let h10 = sample_h(ix, iy - 1);
                let h20 = sample_h(ix + 1, iy - 1);
                let h01 = sample_h(ix - 1, iy);
                let h21 = sample_h(ix + 1, iy);
                let h02 = sample_h(ix - 1, iy + 1);
                let h12 = sample_h(ix, iy + 1);
                let h22 = sample_h(ix + 1, iy + 1);
                let dx = (3.0 * (h20 + h22 - h00 - h02) + 10.0 * (h21 - h01)) * (1.0 / 16.0);
                let dy = (3.0 * (h02 + h22 - h00 - h20) + 10.0 * (h12 - h10)) * (1.0 / 16.0);
                let nx = -dx * slope_k;
                let ny = dy * slope_k; // tangent +Y up
                let nz = 1.0f32;
                let inv_l = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();

                // Fast toroidal 8-tap horizon occlusion from two radii.
                let hc = h_ref[row_off + x];
                let mut occ = 0.0f32;
                for (ox, oy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)] {
                    let d1 = (sample_h(ix + ox * r1, iy + oy * r1) - hc).max(0.0);
                    let d2 = (sample_h(ix + ox * r2, iy + oy * r2) - hc).max(0.0);
                    occ += d1 * 0.6 + d2 * 0.4;
                }
                let ao_f = (1.0 - occ * 0.48).clamp(0.18, 1.0);
                let i = row_off + x;
                unsafe {
                    let np = n_ptr.ptr().add(i * 4);
                    *np = ((nx * inv_l * 0.5 + 0.5) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                    *np.add(1) = ((ny * inv_l * 0.5 + 0.5) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                    *np.add(2) = ((nz * inv_l * 0.5 + 0.5) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                    *np.add(3) = 255;
                    *ao_ptr.ptr().add(i) = (ao_f * 255.0 + 0.5) as u8;
                }
            }
        }
    });

    let orm = pack_orm(size, size, &ao, &rough, &metal);
    Ok(MaterialMaps {
        size,
        base_color: RgbaImage { width: size, height: size, pixels: base_px },
        normal: RgbaImage { width: size, height: size, pixels: norm_px },
        roughness: rough,
        metalness: metal,
        height: height_u8,
        occlusion: ao,
        emissive: emit_u8,
        orm,
    })
}

#[derive(Clone, Copy)]
struct SendPtr(*mut f32);
unsafe impl Send for SendPtr {}
unsafe impl Sync for SendPtr {}
impl SendPtr {
    #[inline(always)]
    fn ptr(self) -> *mut f32 { self.0 }
}

#[derive(Clone, Copy)]
struct SendPtrU8(*mut u8);
unsafe impl Send for SendPtrU8 {}
unsafe impl Sync for SendPtrU8 {}
impl SendPtrU8 {
    #[inline(always)]
    fn ptr(self) -> *mut u8 { self.0 }
}
