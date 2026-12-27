//! Terrain edit operations, `earth` component conversion, save header codec, and `ground` command parser.
use crate::brush::{apply_brush, BrushKind};
use crate::heightfield::TerrainTile;
use crate::splat::{material_index, material_name, MAT_RIVER, MAT_ROAD};
use crate::spline_carve::{carve_spline, PathSpec};
use aero_math::{Vec2, Vec3};
use aero_shape::{Spline, SplineKind};
use aero_world::bytes::{put, Reader};

const MAGIC: &[u8; 4] = b"ATRN";
/// Version 3 stores no edits in the system save; edits live in `earth` entities inside the world.
pub const SAVE_VERSION: u32 = 3;
const LEGACY_VERSION: u32 = 2;

/// Built-in plant kinds accepted by `ground plant KIND X,Z RADIUS` and `earth.look`.
pub const PLANT_NAMES: [&str; 8] = [
    "pine", "oak", "birch", "bush", "stone", "boulder", "flower", "grass",
];

pub fn plant_index(name: &str) -> Option<u8> {
    let low = name.trim().to_ascii_lowercase();
    if let Ok(n) = low.parse::<u8>() {
        return (n < PLANT_NAMES.len() as u8).then_some(n);
    }
    PLANT_NAMES.iter().position(|&p| p == low).map(|i| i as u8)
}

pub fn plant_name(idx: u8) -> &'static str {
    PLANT_NAMES.get(idx as usize).copied().unwrap_or("pine")
}

/// One deterministic, replayable terrain or plant modification in world space.
#[derive(Clone, Debug, PartialEq)]
pub enum TerrainEdit {
    Raise { center: Vec2, radius: f32, amount: f32 },
    Flatten { center: Vec2, radius: f32, height: f32 },
    Smooth { center: Vec2, radius: f32 },
    Paint { center: Vec2, radius: f32, layer: u8 },
    /// Even between two places in a circle around their middle, and level before and after them: beaches and ramps.
    Slope { from: Vec3, to: Vec3, radius: f32 },
    /// Y is the height of the road there.
    Road { points: Vec<Vec3>, width: f32 },
    River { points: Vec<Vec2>, width: f32, depth: f32 },
    ClearPlants { center: Vec2, radius: f32 },
    PlantArea { center: Vec2, radius: f32, kind: u8 },
}

impl TerrainEdit {
    /// False for edits that only add or remove plants, so height squares and physics stay untouched.
    pub fn affects_heights(&self) -> bool {
        !matches!(self, Self::ClearPlants { .. } | Self::PlantArea { .. })
    }
}

/// Applies `edit` directly onto `tile` (returns true if tile heights or paint overlapped and changed).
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
        TerrainEdit::Slope { from, to, radius } => {
            let middle = (*from + *to) * 0.5;
            let center = Vec2::new(middle.x, middle.z);
            if !circle_hits_tile(center, *radius, o, span) { return false; }
            apply_brush(tile, center, *radius, 1.0, BrushKind::Slope(*from, *to));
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
        TerrainEdit::ClearPlants { .. } | TerrainEdit::PlantArea { .. } => false,
    }
}

/// The least and the greatest X and Z that it changes.
pub fn bounds(edit: &TerrainEdit) -> (Vec2, Vec2) {
    let along = |points: &mut dyn Iterator<Item = Vec2>, width: f32| {
        let (least, most) = points.fold(
            (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)),
            |(a, b), p| (a.min(p), b.max(p)),
        );
        let more = Vec2::splat(width * 0.5 + 4.0) + (most - least) * 0.25;
        (least - more, most + more)
    };
    match edit {
        TerrainEdit::Raise { center, radius, .. }
        | TerrainEdit::Flatten { center, radius, .. }
        | TerrainEdit::Smooth { center, radius }
        | TerrainEdit::Paint { center, radius, .. }
        | TerrainEdit::ClearPlants { center, radius }
        | TerrainEdit::PlantArea { center, radius, .. } => {
            (*center - Vec2::splat(*radius), *center + Vec2::splat(*radius))
        }
        TerrainEdit::Slope { from, to, radius } => {
            let middle = Vec2::new(from.x + to.x, from.z + to.z) * 0.5;
            (middle - Vec2::splat(*radius), middle + Vec2::splat(*radius))
        }
        TerrainEdit::Road { points, width } => {
            along(&mut points.iter().map(|p| Vec2::new(p.x, p.z)), *width)
        }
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

fn parse_point(s: &str) -> Option<Vec3> {
    let all: Vec<f32> = s.split(',').map(|n| n.parse().ok().filter(|v: &f32| v.is_finite())).collect::<Option<_>>()?;
    match all[..] {
        [x, y, z] => Some(Vec3::new(x, y, z)),
        _ => None,
    }
}

/// Parses arguments to the `ground` live-link verb.
pub fn parse_ground_command(args: &[String]) -> Result<GroundCmd, String> {
    let usage = "usage: ground raise|flatten|slope|smooth|paint|road|river|clear|plant|at ...";
    let sub = args.first().map(String::as_str).ok_or(usage)?;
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
        "slope" => {
            let (Some(from), Some(to), 4) = (args.get(1).and_then(|w| parse_point(w)), args.get(2).and_then(|w| parse_point(w)), args.len()) else {
                return Err("usage: ground slope X,Y,Z X,Y,Z RADIUS: from one height to another, and level before and after".into());
            };
            if Vec2::new(from.x - to.x, from.z - to.z).length() < 0.1 {
                return Err("ground slope needs two places apart from each other".into());
            }
            Ok(GroundCmd::Edit(TerrainEdit::Slope { from, to, radius: parse_f32(&args[3], "radius")?.clamp(0.1, 500.0) }))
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
                let points = pts.iter().map(|p| Vec3::new(p.x, 0.0, p.y)).collect();
                Ok(GroundCmd::Edit(TerrainEdit::Road { points, width }))
            } else {
                Ok(GroundCmd::Edit(TerrainEdit::River { points: pts, width, depth: 2.5 }))
            }
        }
        "clear" => {
            if args.len() < 3 { return Err("usage: ground clear X,Z RADIUS".into()); }
            Ok(GroundCmd::Edit(TerrainEdit::ClearPlants {
                center: parse_xz(&args[1])?,
                radius: parse_f32(&args[2], "radius")?.clamp(0.1, 500.0),
            }))
        }
        "plant" => {
            if args.len() < 4 { return Err("usage: ground plant KIND X,Z RADIUS".into()); }
            let kind = plant_index(&args[1]).ok_or_else(|| format!("unknown plant '{}'", args[1]))?;
            Ok(GroundCmd::Edit(TerrainEdit::PlantArea {
                center: parse_xz(&args[2])?,
                radius: parse_f32(&args[3], "radius")?.clamp(0.1, 500.0),
                kind,
            }))
        }
        "undo" => Err("use 'undo' instead: ground changes are 'earth' entities".into()),
        "at" => {
            if args.len() < 2 { return Err("usage: ground at X,Z".into()); }
            Ok(GroundCmd::At(parse_xz(&args[1])?))
        }
        other => Err(format!("unknown ground subcommand '{other}'")),
    }
}

/// Formats `edit` into an `add earth-1+ place ... earth ...` world command for `Said::Edit`.
pub fn edit_to_command(edit: &TerrainEdit, order: u32, mut ground_y: impl FnMut(Vec2) -> f32) -> String {
    let pos = |p: Vec3| format!("{:.2},{:.2},{:.2}", p.x, p.y, p.z);
    match edit {
        TerrainEdit::Raise { center, radius, amount } => {
            let y = ground_y(*center);
            format!(
                "add earth-1+ place position={} earth how=raise radius={radius:.2} amount={amount:.2} order={order}",
                pos(Vec3::new(center.x, y, center.y))
            )
        }
        TerrainEdit::Flatten { center, radius, height } => format!(
            "add earth-1+ place position={} earth how=flatten radius={radius:.2} amount={height:.2} order={order}",
            pos(Vec3::new(center.x, *height, center.y))
        ),
        TerrainEdit::Slope { from, to, radius } => {
            let mid = (*from + *to) * 0.5;
            format!(
                "add earth-1+ place position={} earth how=slope radius={radius:.2} points={}|{} order={order}",
                pos(mid), pos(*from - mid), pos(*to - mid)
            )
        }
        TerrainEdit::Smooth { center, radius } => {
            let y = ground_y(*center);
            format!(
                "add earth-1+ place position={} earth how=smooth radius={radius:.2} order={order}",
                pos(Vec3::new(center.x, y, center.y))
            )
        }
        TerrainEdit::Paint { center, radius, layer } => {
            let y = ground_y(*center);
            let look = material_name(*layer as usize);
            format!(
                "add earth-1+ place position={} earth how=paint look={look} radius={radius:.2} order={order}",
                pos(Vec3::new(center.x, y, center.y))
            )
        }
        TerrainEdit::Road { points, width } => {
            let n = points.len().max(1) as f32;
            let mid = points.iter().copied().fold(Vec3::ZERO, |a, b| a + b) * (1.0 / n);
            let rel: Vec<String> = points.iter().map(|p| pos(*p - mid)).collect();
            format!(
                "add earth-1+ place position={} earth how=road width={width:.2} points={} order={order}",
                pos(mid), rel.join("|")
            )
        }
        TerrainEdit::River { points, width, depth } => {
            let n = points.len().max(1) as f32;
            let avg = points.iter().copied().fold(Vec2::ZERO, |a, b| a + b) * (1.0 / n);
            let mid = Vec3::new(avg.x, ground_y(avg), avg.y);
            let rel: Vec<String> = points
                .iter()
                .map(|p| format!("{:.2},0.00,{:.2}", p.x - mid.x, p.y - mid.z))
                .collect();
            format!(
                "add earth-1+ place position={} earth how=river width={width:.2} amount={depth:.2} points={} order={order}",
                pos(mid), rel.join("|")
            )
        }
        TerrainEdit::ClearPlants { center, radius } => {
            let y = ground_y(*center);
            format!(
                "add earth-1+ place position={} earth how=clear radius={radius:.2} order={order}",
                pos(Vec3::new(center.x, y, center.y))
            )
        }
        TerrainEdit::PlantArea { center, radius, kind } => {
            let y = ground_y(*center);
            let name = plant_name(*kind);
            format!(
                "add earth-1+ place position={} earth how=plant look={name} radius={radius:.2} order={order}",
                pos(Vec3::new(center.x, y, center.y))
            )
        }
    }
}

/// Decodes an `earth` entity row plus its `place.position` into a world-space [`TerrainEdit`].
pub fn edit_from_earth(
    origin: Vec3, how: &str, radius: f32, amount: f32, look: &str, width: f32, points: &str,
) -> Option<TerrainEdit> {
    if !origin.is_finite() {
        return None;
    }
    let center = Vec2::new(origin.x, origin.z);
    let r = if radius.is_finite() { radius.clamp(0.1, 500.0) } else { 10.0 };
    let amt = if amount.is_finite() { amount.clamp(-1000.0, 2000.0) } else { 0.0 };
    let w = if width.is_finite() { width.clamp(0.5, 64.0) } else { 4.0 };
    match how.trim().to_ascii_lowercase().as_str() {
        "raise" => Some(TerrainEdit::Raise { center, radius: r, amount: amt }),
        "flatten" => Some(TerrainEdit::Flatten { center, radius: r, height: amt }),
        "slope" => {
            let pts = parse_points(points, origin);
            (pts.len() == 2).then(|| TerrainEdit::Slope { from: pts[0], to: pts[1], radius: r })
        }
        "smooth" => Some(TerrainEdit::Smooth { center, radius: r }),
        "paint" => Some(TerrainEdit::Paint { center, radius: r, layer: material_index(look)? }),
        "road" => {
            let pts = parse_points(points, origin);
            (pts.len() >= 2).then_some(TerrainEdit::Road { points: pts, width: w })
        }
        "river" => {
            let pts: Vec<Vec2> = parse_points(points, origin).into_iter().map(|p| Vec2::new(p.x, p.z)).collect();
            (pts.len() >= 2).then_some(TerrainEdit::River {
                points: pts, width: w, depth: amt.abs().clamp(0.2, 100.0),
            })
        }
        "clear" => Some(TerrainEdit::ClearPlants { center, radius: r }),
        "plant" => Some(TerrainEdit::PlantArea { center, radius: r, kind: plant_index(look)? }),
        _ => None,
    }
}

fn parse_points(text: &str, origin: Vec3) -> Vec<Vec3> {
    let mut out = Vec::new();
    for tok in text.split('|').take(1024) {
        let tok = tok.trim();
        if tok.is_empty() {
            continue;
        }
        let mut it = tok.split(',');
        let Some(a) = it.next().and_then(|s| s.trim().parse::<f32>().ok()) else { continue };
        let Some(b) = it.next().and_then(|s| s.trim().parse::<f32>().ok()) else { continue };
        let (dx, dy, dz) = match it.next().and_then(|s| s.trim().parse::<f32>().ok()) {
            Some(c) => (a, b, c),
            None => (a, 0.0, b),
        };
        if dx.is_finite() && dy.is_finite() && dz.is_finite() {
            out.push(origin + Vec3::new(dx, dy, dz));
        }
    }
    out
}

/// Writes the version-3 header holding zero edits (edits live in the world's `earth` entities).
pub fn encode_empty_header() -> Vec<u8> {
    let mut out = Vec::with_capacity(12);
    out.extend_from_slice(MAGIC);
    put(&mut out, SAVE_VERSION);
    put(&mut out, 0);
    out
}

/// Validates a version-3 system save header (empty bytes are accepted as a fresh start).
pub fn decode_header(bytes: &[u8]) -> Result<(), String> {
    if bytes.is_empty() { return Ok(()); }
    let mut r = Reader::new(bytes);
    if r.take(4)? != MAGIC { return Err("invalid aero-terrain save magic".into()); }
    let ver = r.u32()?;
    if ver != SAVE_VERSION {
        return Err(format!("unsupported aero-terrain save version {ver} (expected {SAVE_VERSION})"));
    }
    let count = r.u32()?;
    if count != 0 {
        return Err(format!("unexpected edits ({count}) inside aero-terrain v{SAVE_VERSION} save"));
    }
    Ok(())
}

fn put_f32(out: &mut Vec<u8>, v: f32) { put(out, v.to_bits()); }

fn read_f32(r: &mut Reader<'_>) -> Result<f32, String> {
    let v = f32::from_bits(r.u32()?);
    Ok(if v.is_finite() { v } else { 0.0 })
}

pub fn encode_edits(edits: &[TerrainEdit]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + edits.len() * 24);
    out.extend_from_slice(MAGIC);
    put(&mut out, LEGACY_VERSION);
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
            TerrainEdit::Slope { from, to, radius } => {
                put(&mut out, 9); put_f32(&mut out, *radius);
                for p in [from, to] { [p.x, p.y, p.z].into_iter().for_each(|v| put_f32(&mut out, v)); }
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
            TerrainEdit::ClearPlants { center, radius } => {
                put(&mut out, 7); put_f32(&mut out, center.x); put_f32(&mut out, center.y);
                put_f32(&mut out, *radius);
            }
            TerrainEdit::PlantArea { center, radius, kind } => {
                put(&mut out, 8); put_f32(&mut out, center.x); put_f32(&mut out, center.y);
                put_f32(&mut out, *radius); put(&mut out, *kind as u32);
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
    if ver != LEGACY_VERSION { return Err(format!("unsupported aero-terrain save version {ver}")); }
    let count = r.count(12)?.min(16_384);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        match r.u32()? {
            1 => out.push(TerrainEdit::Raise {
                center: Vec2::new(read_f32(&mut r)?, read_f32(&mut r)?),
                radius: read_f32(&mut r)?.clamp(0.1, 500.0),
                amount: read_f32(&mut r)?.clamp(-500.0, 500.0),
            }),
            9 => out.push(TerrainEdit::Slope {
                radius: read_f32(&mut r)?.clamp(0.1, 500.0),
                from: Vec3::new(read_f32(&mut r)?, read_f32(&mut r)?, read_f32(&mut r)?),
                to: Vec3::new(read_f32(&mut r)?, read_f32(&mut r)?, read_f32(&mut r)?),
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
            7 => out.push(TerrainEdit::ClearPlants {
                center: Vec2::new(read_f32(&mut r)?, read_f32(&mut r)?),
                radius: read_f32(&mut r)?.clamp(0.1, 500.0),
            }),
            8 => out.push(TerrainEdit::PlantArea {
                center: Vec2::new(read_f32(&mut r)?, read_f32(&mut r)?),
                radius: read_f32(&mut r)?.clamp(0.1, 500.0),
                kind: (r.u32()? as u8).min(PLANT_NAMES.len() as u8 - 1),
            }),
            other => return Err(format!("unknown terrain edit tag {other}")),
        }
    }
    Ok(out)
}
