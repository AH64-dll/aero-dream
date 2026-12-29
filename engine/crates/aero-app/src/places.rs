//! Finds what stands wrong: things that float, that have sunk in, and that are inside of others. It looks at what is
//! seen, so nothing needs a body for that. What moves by itself isn't asked, since it finds its own place.
use crate::explain::number;
use aero_codec::JsonValue as Json;
use aero_math::{Affine, Vec3};
use aero_render::{Library, Shape};
use aero_script::{row_of, rows, Body, Model, Mover, Place, Walker};
use aero_world::{Entity, World};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Finds the ground below a place, or nothing where there is none.
pub type Land<'a> = &'a dyn Fn(f32, f32) -> Option<f32>;

/// More things than that take longer than anybody waits, and so do finer ones.
const MOST: usize = 4096;
const MOST_TRIANGLES: usize = 400_000;
/// Things that cover more square metres and have nothing below are ground themselves.
const GROUND: f32 = 30.0;

struct Known {
    shape: Shape,
    least: Vec3,
    most: Vec3,
}

struct Thing {
    entity: Entity,
    known: Rc<Known>,
    at: Affine,
    /// Its box in the world.
    least: Vec3,
    most: Vec3,
    is_asked: bool,
}

/// Where a ray meets the triangles of a thing. `far` counts in lengths of `way`.
fn hits(thing: &Thing, from: Vec3, way: Vec3, mut each: impl FnMut(f32)) {
    // Its triangles stay where they are, and the ray moves into their space.
    let start = thing.at.inverse_point(from);
    let way = thing.at.inverse_point(from + way) - start;
    let p = &thing.known.shape.positions;
    for [a, b, c] in &thing.known.shape.triangles {
        let a = p[*a as usize];
        let (u, v) = (p[*b as usize] - a, p[*c as usize] - a);
        let n = way.cross(v);
        let size = u.dot(n);
        if size.abs() < 1e-12 {
            continue;
        }
        let off = start - a;
        let s = off.dot(n) / size;
        if !(0.0..=1.0).contains(&s) {
            continue;
        }
        let m = off.cross(u);
        let t = way.dot(m) / size;
        if t < 0.0 || s + t > 1.0 {
            continue;
        }
        let far = v.dot(m) / size;
        if far >= 0.0 {
            each(far);
        }
    }
}

impl Thing {
    fn meets(&self, least: Vec3, most: Vec3) -> bool {
        self.least.x <= most.x && self.most.x >= least.x && self.least.y <= most.y && self.most.y >= least.y && self.least.z <= most.z && self.most.z >= least.z
    }

    /// If a place is inside of it: a way out goes through its skin an odd number of times.
    fn holds(&self, at: Vec3) -> bool {
        if !self.meets(at, at) {
            return false;
        }
        // Slightly askew, so that it doesn't run along edges. Two ways have to agree, since some models have holes.
        [Vec3::new(0.0131, 1.0, 0.0217), Vec3::new(1.0, 0.0173, -0.0119)].iter().all(|way| {
            let mut count = 0;
            hits(self, at, *way, |_| count += 1);
            count % 2 == 1
        })
    }

    /// The places at its foot that are furthest out to each side, and its middle one.
    fn feet(&self) -> Vec<Vec3> {
        let near = self.least.y + ((self.most.y - self.least.y) * 0.03).max(0.02);
        let low: Vec<Vec3> = self.known.shape.positions.iter().map(|p| self.at.point(*p)).filter(|p| p.y <= near).collect();
        let mut out: Vec<Vec3> = Vec::new();
        let mut add = |p: Option<&Vec3>| {
            if let Some(p) = p.filter(|p| out.iter().all(|o| o.distance(**p) > 0.01)) {
                out.push(*p);
            }
        };
        const WAYS: [(f32, f32); 8] = [(1.0, 0.1), (0.7, 0.72), (-0.1, 1.0), (-0.72, 0.7), (-1.0, -0.1), (-0.7, -0.72), (0.1, -1.0), (0.72, -0.7)];
        for (x, z) in WAYS {
            add(low.iter().max_by(|a, b| (a.x * x + a.z * z).total_cmp(&(b.x * x + b.z * z))));
        }
        let middle = low.iter().fold(Vec3::ZERO, |sum, p| sum + *p) * (1.0 / low.len().max(1) as f32);
        add(low.iter().min_by(|a, b| a.distance(middle).total_cmp(&b.distance(middle))));
        out
    }
}

fn vector(v: Vec3) -> Json {
    Json::Array(vec![number(v.x), number(v.y), number(v.z)])
}

/// The command `places [NAME|PREFIX* ...] [all] [near=METRES]`.
pub fn places(world: &World, library: &Library, land: Land, args: &[String]) -> crate::Result<String> {
    let (mut wants_all, mut near, mut names) = (false, 0.02, Vec::new());
    for arg in args {
        if arg == "all" {
            wants_all = true;
        } else if let Some(n) = arg.strip_prefix("near=") {
            near = n.parse::<f32>().ok().filter(|n| (0.0..=10.0).contains(n)).ok_or("near is how many metres don't count, from 0 to 10")?;
        } else {
            if !arg.ends_with('*') {
                world.find(arg)?;
            }
            names.push(arg.to_lowercase());
        }
    }
    let is_named = |name: &str| {
        let name = name.to_lowercase();
        names.is_empty() || names.iter().any(|n| n.strip_suffix('*').map_or(name == *n, |start| name.starts_with(start)))
    };
    let mut known: BTreeMap<&str, Option<Rc<Known>>> = BTreeMap::new();
    let (mut things, mut unknown) = (Vec::new(), Vec::new());
    let (owners, models) = rows::<Model>(world);
    for (index, model) in owners.iter().zip(models) {
        let (Some(entity), Some(place)) = (world.entity(*index), row_of::<Place>(world, *index)) else { continue };
        let shape = world.texts.get(model.shape);
        if model.visible == 0 || shape.is_empty() {
            continue;
        }
        let known = known.entry(shape).or_insert_with(|| {
            let shape = library.shape(shape).ok().filter(|s| !s.triangles.is_empty() && s.triangles.len() <= MOST_TRIANGLES)?;
            let least = shape.positions.iter().fold(Vec3::splat(f32::MAX), |m, p| m.min(*p));
            let most = shape.positions.iter().fold(Vec3::splat(f32::MIN), |m, p| m.max(*p));
            Some(Rc::new(Known { shape, least, most }))
        });
        let name = world.name(entity).to_string();
        let Some(known) = known.clone() else {
            unknown.push(Json::String(name));
            continue;
        };
        let Some(at) = aero_render::whereabouts(world, entity) else { continue };
        // Whoever carries it, moves it or lets it fall knows better where it belongs.
        let moves = row_of::<Walker>(world, *index).is_some() || row_of::<Mover>(world, *index).is_some() || row_of::<Body>(world, *index).is_some_and(|b| b.kind != 0);
        let (mut least, mut most) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for i in 0..8 {
            let pick = |bit: usize, a: f32, b: f32| if i >> bit & 1 == 0 { a } else { b };
            let (a, b) = (known.least, known.most);
            let corner = at.point(Vec3::new(pick(0, a.x, b.x), pick(1, a.y, b.y), pick(2, a.z, b.z)));
            (least, most) = (least.min(corner), most.max(corner));
        }
        // The corners of a turned box stick out further than the thing.
        if at.rotation != aero_math::Quat::IDENTITY && known.shape.positions.len() < 100_000 {
            (least, most) = known.shape.positions.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(l, m), p| {
                let p = at.point(*p);
                (l.min(p), m.max(p))
            });
        }
        let is_asked = !moves && place.parent.is_none() && is_named(&name);
        things.push(Thing { entity, known, at, least, most, is_asked });
    }
    if things.len() > MOST {
        return Err(format!("{} things are too many to look at. Name some: places NAME, or places hou*", things.len()));
    }
    let name = |t: &Thing| Json::String(world.name(t.entity).to_string());
    let (mut rows, mut checked, mut fine) = (Vec::new(), 0, 0);
    for (i, thing) in things.iter().enumerate().filter(|t| t.1.is_asked) {
        checked += 1;
        let mut row = vec![("name".to_string(), name(thing)), ("min_m".into(), vector(thing.least)), ("max_m".into(), vector(thing.most))];
        let mut wrong = Vec::new();
        let high = thing.most.y - thing.least.y;
        // How far up it looks for what it has sunk into. Whatever is above its top isn't meant, nor are branches over a roof.
        let lift = high.min(2.0);
        let (mut gaps, mut on, mut nothing) = (Vec::new(), None, 0);
        let feet = thing.feet();
        for foot in &feet {
            let from = *foot + Vec3::Y * lift;
            let mut best: Option<(f32, Option<usize>)> = land(foot.x, foot.z).map(|h| (h, None));
            for (j, other) in things.iter().enumerate() {
                if j == i || foot.x < other.least.x || foot.x > other.most.x || foot.z < other.least.z || foot.z > other.most.z || other.least.y > from.y {
                    continue;
                }
                hits(other, from, -Vec3::Y, |far| {
                    if best.is_none_or(|b| from.y - far > b.0) {
                        best = Some((from.y - far, Some(j)));
                    }
                });
            }
            match best {
                Some((height, whose)) => {
                    let gap = foot.y - height;
                    if gaps.iter().all(|g| gap < *g) {
                        on = Some(whose);
                    }
                    gaps.push(gap);
                }
                None => nothing += 1,
            }
        }
        if let Some(on) = on {
            row.push(("on".into(), on.map_or(Json::String("the ground".into()), |j| name(&things[j]))));
        }
        let gap = gaps.iter().copied().fold(f32::MAX, f32::min);
        let place = row_of::<Place>(world, thing.entity.index).map_or(Vec3::ZERO, |p| p.position);
        let moved = |by: f32| {
            let p = place + Vec3::Y * by;
            Json::String(format!("set {}.place.position={},{},{}", world.name(thing.entity), p.x, p.y, p.z))
        };
        if gaps.is_empty() || gap > near {
            // Pictures hang on walls and lamps on ceilings.
            let around = Vec3::splat(near.max(0.02));
            let (least, most) = (thing.least - around, thing.most + around);
            let holder = things.iter().enumerate().find(|(j, o)| *j != i && o.meets(least, most) && touches(o, least, most));
            if let Some((_, holder)) = holder {
                row.push(("held_by".into(), name(holder)));
            } else if gaps.is_empty() {
                if (thing.most.x - thing.least.x) * (thing.most.z - thing.least.z) <= GROUND {
                    wrong.push("nothing_below");
                }
            } else {
                wrong.push("floating");
                row.push(("gap_m".into(), number(gap)));
                row.push(("fix".into(), moved(-gap)));
            }
        } else {
            let in_air = nothing + gaps.iter().filter(|g| **g > near.max(high * 0.05).max(0.05)).count();
            if in_air > 1 && in_air * 2 >= feet.len() {
                wrong.push("partly_in_the_air");
                row.push(("feet_in_the_air".into(), Json::String(format!("{in_air} of {}", feet.len()))));
            }
            if -gap > near.max(0.05) {
                // Posts and trees are meant to be in the ground, so that is only said and not called wrong until it is much.
                row.push(("sunk_m".into(), number(-gap)));
                if -gap > high * 0.45 {
                    wrong.push("sunk");
                    row.push(("fix".into(), moved(-gap)));
                }
            }
        }
        let mut inside = Vec::new();
        for (_, other) in things.iter().enumerate().filter(|(j, o)| *j != i && o.meets(thing.least + Vec3::splat(0.01), thing.most - Vec3::splat(0.01))) {
            let all = &thing.known.shape.positions;
            let step = (all.len() / 40).max(1);
            let (mut count, mut seen) = (0, 0);
            for p in all.iter().step_by(step) {
                seen += 1;
                count += other.holds(thing.at.point(*p)) as u32;
            }
            let share = count as f32 / seen.max(1) as f32;
            if share > 0.08 {
                inside.push(Json::Object(vec![("with".into(), name(other)), ("share".into(), number(share))]));
            }
        }
        if !inside.is_empty() {
            wrong.push("inside_another");
            row.push(("inside".into(), Json::Array(inside)));
        }
        let is_fine = wrong.is_empty();
        fine += is_fine as usize;
        row.insert(1, ("problems".into(), Json::Array(wrong.into_iter().map(|w| Json::String(w.into())).collect())));
        if wants_all || !is_fine {
            rows.push(Json::Object(row));
        }
    }
    // The first ones are enough to begin with, and a long answer costs whoever reads it.
    const ROWS: usize = 100;
    let left = rows.len().saturating_sub(ROWS);
    rows.truncate(ROWS);
    Ok(aero_codec::write_json(&Json::Object(vec![
        ("tick".into(), Json::Number(world.tick as f64)),
        ("checked".into(), Json::Number(checked as f64)),
        ("fine".into(), Json::Number(fine as f64)),
        ("not_listed".into(), Json::Number(left as f64)),
        ("without_a_shape".into(), Json::Array(unknown)),
        ("things".into(), Json::Array(rows)),
    ]), false))
}

/// If some triangle of it comes into a box: its own box does, and its plane isn't wholly to one side.
fn touches(thing: &Thing, least: Vec3, most: Vec3) -> bool {
    let p = &thing.known.shape.positions;
    let (middle, half) = ((least + most) * 0.5, (most - least) * 0.5);
    thing.known.shape.triangles.iter().any(|t| {
        let [a, b, c] = t.map(|i| thing.at.point(p[i as usize]));
        let (low, high) = (a.min(b).min(c), a.max(b).max(c));
        if low.x > most.x || low.y > most.y || low.z > most.z || high.x < least.x || high.y < least.y || high.z < least.z {
            return false;
        }
        let n = (b - a).cross(c - a);
        (middle - a).dot(n).abs() <= half.x * n.x.abs() + half.y * n.y.abs() + half.z * n.z.abs()
    })
}
