//! Persistent terrain edit log, binary save/load codec, and live-link `ground` command parser.
use crate::brush::{apply_brush, BrushKind};
use crate::heightfield::TerrainTile;
use crate::splat::{material_index, MAT_RIVER, MAT_ROAD};
use crate::spline_carve::{carve_spline, PathSpec};
use aero_math::{Vec2, Vec3};
use aero_shape::{Spline, SplineKind};
use aero_world::bytes::{put, Reader};

const MAGIC: &[u8; 4] = b"ATRN";
const VERSION: u32 = 2;

/// One deterministic, undoable, replayable terrain modification in world space.
#[derive(Clone, Debug, PartialEq)]
pub enum TerrainEdit {
    Raise { center: Vec2, radius: f32, amount: f32 },
    Flatten { center: Vec2, radius: f32, height: f32 },
    Smooth { center: Vec2, radius: f32 },
    Paint { center: Vec2, radius: f32, layer: u8 },
    /// Y is the height of the road there.
    Road { points: Vec<Vec3>, width: f32 },
    River { points: Vec<Vec2>, width: f32, depth: f32 },
}

/// Applies `edit` directly onto `tile` (returns true if tile bounds overlapped).
pub fn apply_edit_to_tile(tile: &mut TerrainTile, edit: &TerrainEdit) -> bool {
    let o = tile.world_origin();
    let span = tile.tile_span();
    match edit {
        TerrainEdit::Raise { center, radius, amount } => {
            if !circle_hits_tile(*center, *radius, o, span) { return false; }
            apply_brush(tile, *center, *radius, 1.0, BrushKind::Raise(*amount));
            true
        }
        TerrainEdit::Flatten { center, radius, height } => {
            if !circle_hits_tile(*center, *radius, o, span) { return false; }
            apply_brush(tile, *center, *radius, 1.0, BrushKind::Flatten(*height));
            true
        }
        TerrainEdit::Smooth { center, radius } => {
            if !circle_hits_tile(*center, *radius, o, span) { return false; }
            apply_brush(tile, *center, *radius, 1.0, BrushKind::Smooth);
            true
        }
        TerrainEdit::Paint { center, radius, layer } => {
            if !circle_hits_tile(*center, *radius, o, span) { return false; }
            apply_brush(tile, *center, *radius, 1.0, BrushKind::Paint(*layer));
            true
        }
        TerrainEdit::Road { points, width } => {
            if points.len() < 2 { return false; }
            let sp = Spline::new(SplineKind::CatmullRom, points.clone(), false, 12);
            carve_spline(tile, &sp, &PathSpec {
                width: width.max(0.5), bank_width: 2.0, depth: 0.0,
                paint_layer: MAT_ROAD, is_river: false,
            });
            true
        }
        TerrainEdit::River { points, width, depth } => {
            if points.len() < 2 { return false; }
            let pts3: Vec<Vec3> = points.iter().map(|p| Vec3::new(p.x, 0.0, p.y)).collect();
            let sp = Spline::new(SplineKind::CatmullRom, pts3, false, 12);
            carve_spline(tile, &sp, &PathSpec {
                width: width.max(0.5), bank_width: 3.0, depth: depth.max(0.2),
                paint_layer: MAT_RIVER, is_river: true,
            });
            true
        }
    }
}

/// The least and the greatest X and Z that it changes.
pub fn bounds(edit: &TerrainEdit) -> (Vec2, Vec2) {
    let along = |points: &mut dyn Iterator<Item = Vec2>, width: f32| {
        // Curves go a little beyond their points.
        let (least, most) = points.fold((Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)), |(a, b), p| (a.min(p), b.max(p)));
        let more = Vec2::splat(width * 0.5 + 4.0) + (most - least) * 0.25;
        (least - more, most + more)
    };
    match edit {
        TerrainEdit::Raise { center, radius, .. } | TerrainEdit::Flatten { center, radius, .. }
        | TerrainEdit::Smooth { center, radius } | TerrainEdit::Paint { center, radius, .. } => (*center - Vec2::splat(*radius), *center + Vec2::splat(*radius)),
        TerrainEdit::Road { points, width } => along(&mut points.iter().map(|p| Vec2::new(p.x, p.z)), *width),
        TerrainEdit::River { points, width, .. } => along(&mut points.iter().copied(), *width),
    }
}

/// A road that was only told where to go gets the heights of the ground there.
pub fn with_heights(mut edit: TerrainEdit, mut height: impl FnMut(Vec2) -> f32) -> TerrainEdit {
    if let TerrainEdit::Road { points, .. } = &mut edit {
        points.iter_mut().for_each(|p| p.y = height(Vec2::new(p.x, p.z)));
    }
    edit
}

fn circle_hits_tile(c: Vec2, r: f32, o: Vec3, span: f32) -> bool {
    let rad = r.abs().max(0.05);
    c.x + rad >= o.x && c.x - rad <= o.x + span && c.y + rad >= o.z && c.y - rad <= o.z + span
}

/// Parsed live-link `ground` command.
#[derive(Clone, Debug, PartialEq)]
pub enum GroundCmd {
    Edit(TerrainEdit),
    Undo,
    At(Vec2),
}

fn parse_xz(s: &str) -> Result<Vec2, String> {
    let (xs, zs) = s.split_once(',').ok_or_else(|| format!("expected X,Z, got '{s}'"))?;
    let x: f32 = xs.parse().map_err(|_| format!("invalid X '{xs}'"))?;
    let z: f32 = zs.parse().map_err(|_| format!("invalid Z '{zs}'"))?;
    if !x.is_finite() || !z.is_finite() { return Err("coordinates must be finite".into()); }
    Ok(Vec2::new(x, z))
}

fn parse_f32(s: &str, label: &str) -> Result<f32, String> {
    let v: f32 = s.parse().map_err(|_| format!("invalid {label} '{s}'"))?;
    if !v.is_finite() { return Err(format!("{label} must be finite")); }
    Ok(v)
}

/// Parses arguments to the `ground` live-link verb.
pub fn parse_ground_command(args: &[String]) -> Result<GroundCmd, String> {
    let sub = args.first().map(String::as_str).ok_or("usage: ground raise|flatten|smooth|paint|road|river|undo|at ...")?;
    match sub {
        "raise" => {
            if args.len() < 4 { return Err("usage: ground raise X,Z RADIUS AMOUNT".into()); }
            Ok(GroundCmd::Edit(TerrainEdit::Raise {
                center: parse_xz(&args[1])?,
                radius: parse_f32(&args[2], "radius")?.clamp(0.1, 500.0),
                amount: parse_f32(&args[3], "amount")?.clamp(-500.0, 500.0),
            }))
        }
        "flatten" => {
            if args.len() < 4 { return Err("usage: ground flatten X,Z RADIUS HEIGHT".into()); }
            Ok(GroundCmd::Edit(TerrainEdit::Flatten {
                center: parse_xz(&args[1])?,
                radius: parse_f32(&args[2], "radius")?.clamp(0.1, 500.0),
                height: parse_f32(&args[3], "height")?.clamp(-1000.0, 2000.0),
            }))
        }
        "smooth" => {
            if args.len() < 3 { return Err("usage: ground smooth X,Z RADIUS".into()); }
            Ok(GroundCmd::Edit(TerrainEdit::Smooth {
                center: parse_xz(&args[1])?,
                radius: parse_f32(&args[2], "radius")?.clamp(0.1, 500.0),
            }))
        }
        "paint" => {
            if args.len() < 4 { return Err("usage: ground paint MATERIAL X,Z RADIUS".into()); }
            let layer = material_index(&args[1]).ok_or_else(|| format!("unknown material '{}'", args[1]))?;
            Ok(GroundCmd::Edit(TerrainEdit::Paint {
                center: parse_xz(&args[2])?,
                radius: parse_f32(&args[3], "radius")?.clamp(0.1, 500.0),
                layer,
            }))
        }
        "road" | "river" => {
            if args.len() < 3 { return Err(format!("usage: ground {sub} X1,Z1 X2,Z2 ... [WIDTH]")); }
            let mut pts = Vec::new();
            let mut width = if sub == "road" { 4.0 } else { 5.0 };
            for tok in &args[1..] {
                if tok.contains(',') {
                    pts.push(parse_xz(tok)?);
                } else {
                    width = parse_f32(tok, "width")?.clamp(0.5, 64.0);
                }
            }
            if pts.len() < 2 { return Err(format!("ground {sub} needs at least 2 X,Z points")); }
            if sub == "road" {
                Ok(GroundCmd::Edit(TerrainEdit::Road { points: pts.iter().map(|p| Vec3::new(p.x, 0.0, p.y)).collect(), width }))
            } else {
                Ok(GroundCmd::Edit(TerrainEdit::River { points: pts, width, depth: 2.5 }))
            }
        }
        "undo" => Ok(GroundCmd::Undo),
        "at" => {
            if args.len() < 2 { return Err("usage: ground at X,Z".into()); }
            Ok(GroundCmd::At(parse_xz(&args[1])?))
        }
        other => Err(format!("unknown ground subcommand '{other}'")),
    }
}

fn put_f32(out: &mut Vec<u8>, v: f32) { put(out, v.to_bits()); }

fn read_f32(r: &mut Reader<'_>) -> Result<f32, String> {
    let v = f32::from_bits(r.u32()?);
    Ok(if v.is_finite() { v } else { 0.0 })
}

pub fn encode_edits(edits: &[TerrainEdit]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + edits.len() * 24);
    out.extend_from_slice(MAGIC);
    put(&mut out, VERSION);
    put(&mut out, edits.len() as u32);
    for e in edits {
        match e {
            TerrainEdit::Raise { center, radius, amount } => {
                put(&mut out, 1); put_f32(&mut out, center.x); put_f32(&mut out, center.y);
                put_f32(&mut out, *radius); put_f32(&mut out, *amount);
            }
            TerrainEdit::Flatten { center, radius, height } => {
                put(&mut out, 2); put_f32(&mut out, center.x); put_f32(&mut out, center.y);
                put_f32(&mut out, *radius); put_f32(&mut out, *height);
            }
            TerrainEdit::Smooth { center, radius } => {
                put(&mut out, 3); put_f32(&mut out, center.x); put_f32(&mut out, center.y);
                put_f32(&mut out, *radius);
            }
            TerrainEdit::Paint { center, radius, layer } => {
                put(&mut out, 4); put_f32(&mut out, center.x); put_f32(&mut out, center.y);
                put_f32(&mut out, *radius); put(&mut out, *layer as u32);
            }
            TerrainEdit::Road { points, width } => {
                put(&mut out, 5); put_f32(&mut out, *width); put(&mut out, points.len() as u32);
                for p in points { [p.x, p.y, p.z].into_iter().for_each(|v| put_f32(&mut out, v)); }
            }
            TerrainEdit::River { points, width, depth } => {
                put(&mut out, 6); put_f32(&mut out, *width); put_f32(&mut out, *depth);
                put(&mut out, points.len() as u32);
                for p in points { put_f32(&mut out, p.x); put_f32(&mut out, p.y); }
            }
        }
    }
    out
}

pub fn decode_edits(bytes: &[u8]) -> Result<Vec<TerrainEdit>, String> {
    if bytes.is_empty() { return Ok(Vec::new()); }
    let mut r = Reader::new(bytes);
    if r.take(4)? != MAGIC { return Err("invalid aero-terrain save magic".into()); }
    let ver = r.u32()?;
    if ver != VERSION { return Err(format!("unsupported aero-terrain save version {ver}")); }
    let count = r.count(12)?.min(16_384);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        match r.u32()? {
            1 => out.push(TerrainEdit::Raise {
                center: Vec2::new(read_f32(&mut r)?, read_f32(&mut r)?),
                radius: read_f32(&mut r)?.clamp(0.1, 500.0),
                amount: read_f32(&mut r)?.clamp(-500.0, 500.0),
            }),
            2 => out.push(TerrainEdit::Flatten {
                center: Vec2::new(read_f32(&mut r)?, read_f32(&mut r)?),
                radius: read_f32(&mut r)?.clamp(0.1, 500.0),
                height: read_f32(&mut r)?.clamp(-1000.0, 2000.0),
            }),
            3 => out.push(TerrainEdit::Smooth {
                center: Vec2::new(read_f32(&mut r)?, read_f32(&mut r)?),
                radius: read_f32(&mut r)?.clamp(0.1, 500.0),
            }),
            4 => out.push(TerrainEdit::Paint {
                center: Vec2::new(read_f32(&mut r)?, read_f32(&mut r)?),
                radius: read_f32(&mut r)?.clamp(0.1, 500.0),
                layer: (r.u32()? as u8).min(7),
            }),
            5 => {
                let width = read_f32(&mut r)?.clamp(0.5, 64.0);
                let n = r.count(12)?.min(1024);
                let mut points = Vec::with_capacity(n);
                for _ in 0..n { points.push(Vec3::new(read_f32(&mut r)?, read_f32(&mut r)?, read_f32(&mut r)?)); }
                out.push(TerrainEdit::Road { points, width });
            }
            6 => {
                let width = read_f32(&mut r)?.clamp(0.5, 64.0);
                let depth = read_f32(&mut r)?.clamp(0.2, 100.0);
                let n = r.count(8)?.min(1024);
                let mut points = Vec::with_capacity(n);
                for _ in 0..n { points.push(Vec2::new(read_f32(&mut r)?, read_f32(&mut r)?)); }
                out.push(TerrainEdit::River { points, width, depth });
            }
            other => return Err(format!("unknown terrain edit tag {other}")),
        }
    }
    Ok(out)
}
