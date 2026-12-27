//! `build`: whole houses, walls, fences and bridges in one line, out of pieces that stand on each other and break.
use crate::Result;
use aero_math::{cos, sin, tan, Vec3, PI};

const USAGE: &str = "write: build house NAME at X,Z size=8,6 floors=2 of=brick roof=gable turn=90, or: build wall NAME from X,Z to X,Z high=3 doors=1 windows=2, or fence or bridge from .. to ..";
/// Of one wall, from the floor to the next. All doors and windows end at the same height, so that one course lies on all of them.
const HEAD: f32 = 2.1;
const SILL: f32 = 0.9;
/// The floor that lies on the ground.
const BOARDS: f32 = 0.03;
const STOREY: f32 = 2.7;
const SLAB: f32 = 0.2;

struct Stuff { look: &'static str, kind: &'static str, thick: f32, density: u32, piece: f32 }

fn stuff(name: &str) -> Result<Stuff> {
    let (look, kind, thick, density, piece) = match name {
        "brick" | "bricks" => ("brick", "brick", 0.3, 1800, 0.4),
        "stone" => ("cobblestone", "stone", 0.4, 2300, 0.5),
        "concrete" => ("concrete", "stone", 0.25, 2300, 0.5),
        "plaster" => ("plaster", "stone", 0.3, 1600, 0.35),
        "wood" | "planks" => ("planks", "wood", 0.16, 600, 0.5),
        _ => return Err(format!("of={name} isn't there: brick, stone, concrete, plaster or wood")),
    };
    Ok(Stuff { look, kind, thick, density, piece })
}

/// Where a thing is built: everything else is measured from there.
struct Site<'a> { name: &'a str, at: Vec3, turn: f32, has_leaves: bool, out: Vec<Vec<String>> }

impl Site<'_> {
    fn put(&mut self, part: &str, at: Vec3, words: &[String]) {
        let (s, c) = (sin(self.turn * PI / 180.0), cos(self.turn * PI / 180.0));
        let p = self.at + Vec3::new(at.x * c + at.z * s, at.y, at.z * c - at.x * s);
        let mut line = vec![format!("{}-{part}", self.name), "place".into(), format!("position={:.3},{:.3},{:.3}", p.x, p.y, p.z)];
        line.extend(words.iter().cloned());
        self.out.push(line);
    }

    /// Breaks where something hits it. `tilt` goes up or down along z.
    fn block(&mut self, part: &str, at: Vec3, size: Vec3, tilt: f32, of: &Stuff) {
        let words = [
            format!("rotation={:.2},{tilt:.2}", self.turn), format!("scale={:.3},{:.3},{:.3}", size.x, size.y, size.z), "model".into(), "shape=box".into(),
            "body".into(), "kind=still".into(), format!("density={}", of.density), "breakable".into(), format!("kind={}", of.kind),
            format!("piece={}", of.piece), "strength=2".into(), "material".into(), format!("look={}", of.look),
        ];
        self.put(part, at, &words);
    }

    /// A wall along x with `holes`: middle, width, and the height at which each begins. Whatever lies on something lies on
    /// a whole course, so nothing hangs in the air.
    fn wall(&mut self, part: &str, middle: Vec3, long: f32, high: f32, thick: f32, holes: &[(f32, f32, f32)], filled: bool, of: &Stuff) {
        let head = if holes.is_empty() { 0.0 } else { HEAD.min(high - 0.3) };
        let mut number = 0;
        // The part of the wall that ends where a hole begins: there the door hangs.
        let mut posts: Vec<String> = Vec::new();
        let mut course = |site: &mut Self, from: f32, to: f32, open: &[(f32, f32, f32)]| {
            let mut left = -long * 0.5;
            let ends = open.iter().map(|h| (h.0 - h.1 * 0.5, h.0 + h.1 * 0.5)).chain([(long * 0.5, 0.0)]);
            for (end, next) in ends {
                if end - left > 0.02 && to - from > 0.02 {
                    number += 1;
                    site.block(&format!("{part}{number}"), middle + Vec3::new((left + end) * 0.5, (from + to) * 0.5, 0.0), Vec3::new(end - left, to - from, thick), 0.0, of);
                    if from <= 0.0 { posts.push(format!("{}-{part}{number}", site.name)); }
                }
                left = next;
            }
        };
        if head > 0.0 {
            let doors: Vec<_> = holes.iter().copied().filter(|h| h.2 <= 0.0).collect();
            course(self, 0.0, SILL, &doors);
            course(self, SILL, head, holes);
        }
        course(self, head, high, &[]);
        let doors = holes.iter().filter(|h| h.2 <= 0.0);
        for (i, (h, post)) in doors.zip(posts).enumerate().take(if filled && self.has_leaves { holes.len() } else { 0 }) {
            let (wide, tall) = (h.1 - 0.04, head - BOARDS - 0.03);
            let leaf = format!("{part}leaf{}", i + 1);
            let mut panels = format!("box {wide:.2} {tall:.2} 0.05");
            for (y, high) in [(-0.27, 0.34), (0.2, 0.46)] {
                for x in [-0.22, 0.22] {
                    panels += &format!(" | box {:.2} {:.2} 0.07 at {:.3} {:.3} 0", wide * 0.32, tall * high, wide * x, tall * y);
                }
            }
            self.put(&leaf, middle + Vec3::new(h.0, tall * 0.5 + BOARDS + 0.01, 0.0), &[
                format!("rotation={:.2}", self.turn), "model".into(), "shape=".to_string() + &panels, "body".into(), "shape=1".into(), format!("half={:.3},{:.3},0.025", wide * 0.5, tall * 0.5), "density=350".into(),
                "door".into(), format!("frame={post}"), format!("hinge_offset={:.3},0,0", wide * -0.5), "near=1.7".into(),
                "breakable".into(), "kind=wood".into(), "piece=0.4".into(), "strength=2".into(), "material".into(), "look=wood panel".into(),
            ]);
            for (side, z) in [("in", 0.055), ("out", -0.055)] {
                self.out.push(vec![
                    format!("{}-{leaf}-{side}", self.name), "place".into(), format!("position={:.3},-0.02,{z}", wide * 0.5 - 0.07), "scale=0.03,0.03,0.03".into(), format!("parent={}-{leaf}", self.name),
                    "model".into(), "shape=ball".into(), "material".into(), "look=brass".into(),
                ]);
            }
        }
        let pane = Stuff { look: "glass", kind: "glass", thick: 0.0, density: 2500, piece: 0.25 };
        for (i, h) in holes.iter().filter(|h| filled && h.2 > 0.0).enumerate() {
            self.block(&format!("{part}pane{}", i + 1), middle + Vec3::new(h.0, (h.2 + head) * 0.5, 0.0), Vec3::new(h.1, head - h.2, 0.03), 0.0, &pane);
        }
    }
}

/// Windows and doors side by side with even gaps, doors in the middle.
fn spread(long: f32, doors: usize, windows: usize) -> Vec<(f32, f32, f32)> {
    let all = doors + windows;
    let gap = long / all.max(1) as f32;
    (0..all).map(|i| {
        let at = (i as f32 + 0.5) * gap - long * 0.5;
        let is_door = i >= windows / 2 && i < windows / 2 + doors;
        if is_door { (at, 1.1f32.min(gap * 0.6), 0.0) } else { (at, 1.3f32.min(gap * 0.6), SILL) }
    }).collect()
}

struct Words<'a> { what: &'a str, name: &'a str, at: Option<Vec3>, from: Option<Vec3>, to: Option<Vec3>, wide: Option<f32>, set: Vec<(&'a str, &'a str)> }

fn point(word: &str) -> Result<Vec3> {
    let all: Vec<f32> = word.split(',').filter_map(|v| v.trim().parse().ok()).collect();
    match all[..] {
        [x, z] => Ok(Vec3::new(x, 0.0, z)),
        [x, y, z] => Ok(Vec3::new(x, y, z)),
        _ => Err(format!("'{word}' isn't a place: X,Z on flat ground, or X,Y,Z")),
    }
}

fn read<'a>(args: &'a [String]) -> Result<Words<'a>> {
    let mut w = Words { what: args.first().ok_or(USAGE)?, name: "", at: None, from: None, to: None, wide: None, set: Vec::new() };
    let mut rest = args[1..].iter();
    while let Some(word) = rest.next() {
        let (key, value) = match word.split_once('=') {
            Some(both) => both,
            None if matches!(word.as_str(), "at" | "from" | "to") => (word.as_str(), rest.next().ok_or(USAGE)?.as_str()),
            None if w.name.is_empty() => { w.name = word; continue }
            None => return Err(format!("what is '{word}'? {USAGE}")),
        };
        match key {
            "at" | "position" | "place" => w.at = Some(point(value)?),
            "from" => w.from = Some(point(value)?),
            "to" => w.to = Some(point(value)?),
            _ => w.set.push((key, value)),
        }
    }
    if w.name.is_empty() {
        w.name = w.what;
    }
    Ok(w)
}

impl<'a> Words<'a> {
    fn take(&mut self, keys: &[&str]) -> Option<&'a str> {
        self.set.iter().position(|s| keys.contains(&s.0)).map(|i| self.set.remove(i).1)
    }
    fn number(&mut self, key: &str, usual: f32, least: f32, most: f32) -> Result<f32> {
        let also = match key { "high" => "height", "long" => "length", "thick" => "thickness", _ => key };
        let Some(word) = self.take(&[key, also]) else { return Ok(usual) };
        let n: f32 = word.parse().map_err(|_| format!("{key}={word} isn't a number"))?;
        if (least..=most).contains(&n) { Ok(n) } else { Err(format!("{key} is from {least} to {most}")) }
    }
    fn done(&self, knows: &str) -> Result<()> {
        self.set.first().map_or(Ok(()), |s| Err(format!("a {} has no '{}'. It has {knows}", self.what, s.0)))
    }
    /// The middle, how long, and the turn that brings x along the way from one end to the other: either from .. to, or
    /// at .. long=, or at .. size=3,14 as it is seen from above.
    fn way(&mut self) -> Result<(Vec3, f32, f32)> {
        if let (Some(a), Some(b)) = (self.from, self.to) {
            let d = b - a;
            let long = (d.x * d.x + d.z * d.z).sqrt();
            if long < 0.2 { return Err("both ends are in the same place".into()) }
            return Ok(((a + b) * 0.5, long, aero_math::atan2(-d.z, d.x) * 180.0 / PI));
        }
        let Some(at) = self.at else { return Err(format!("write: build {} NAME from X,Z to X,Z, or at X,Z long=8 turn=90", self.what)) };
        let turn = self.number("turn", 0.0, -360.0, 360.0)?;
        let size: Vec<f32> = self.take(&["size"]).unwrap_or("").split([',', 'x']).filter_map(|v| v.parse().ok()).collect();
        let long = self.number("long", size.iter().copied().reduce(f32::max).unwrap_or(8.0), 0.2, 2000.0)?;
        if let [x, z] = size[..] {
            self.wide = Some(x.min(z));
            return Ok((at, long, if z > x { turn + 90.0 } else { turn }));
        }
        Ok((at, long, turn))
    }
}

/// What to `add`, in the order of standing on each other. Each line without the verb, its name first.
pub(crate) fn plan(args: &[String]) -> Result<Vec<Vec<String>>> {
    let mut w = read(args)?;
    let mut site = Site { name: w.name, at: Vec3::ZERO, turn: 0.0, has_leaves: true, out: Vec::new() };
    match w.what {
        "house" | "tower" => house(&mut w, &mut site)?,
        "wall" => {
            let of = stuff(w.take(&["of", "material", "look"]).unwrap_or("brick"))?;
            let (high, thick) = (w.number("high", STOREY, 0.2, 60.0)?, w.number("thick", of.thick, 0.05, 5.0)?);
            let (doors, windows) = (w.number("doors", 0.0, 0.0, 40.0)? as usize, w.number("windows", 0.0, 0.0, 200.0)? as usize);
            let long;
            (site.at, long, site.turn) = w.way()?;
            w.done("from .. to .., or at .. long turn, and of high thick doors windows")?;
            site.at.y = w.from.map_or(site.at.y, |p| p.y);
            if doors + windows > 0 && high < HEAD + 0.3 { return Err("a wall with doors or windows is at least 2.4 high".into()) }
            site.wall("part", Vec3::ZERO, long, high, thick, &spread(long, doors, windows), true, &of);
        }
        "fence" => {
            let of = Stuff { piece: 0.6, ..stuff("wood")? };
            let high = w.number("high", 1.1, 0.3, 5.0)?;
            let (at, long, turn) = w.way()?;
            w.done("from .. to .., or at .. long turn, and high")?;
            (site.at, site.turn) = (at, turn);
            let slope = w.to.unwrap_or(at).y - w.from.unwrap_or(at).y;
            let posts = (long / 2.0).ceil().max(1.0) as i32;
            for i in 0..=posts {
                let x = long * (i as f32 / posts as f32 - 0.5);
                site.block(&format!("post{i}"), Vec3::new(x, slope * x / long + high * 0.5, 0.0), Vec3::new(0.12, high, 0.12), 0.0, &of);
            }
            for i in 0..posts {
                let x = long * ((i as f32 + 0.5) / posts as f32 - 0.5);
                for (k, part) in [0.45, 0.88].iter().enumerate() {
                    site.block(&format!("rail{i}-{k}"), Vec3::new(x, slope * x / long + high * part, 0.08), Vec3::new(long / posts as f32, 0.14, 0.05), 0.0, &of);
                }
            }
        }
        "bridge" => {
            let of = stuff(w.take(&["of", "material", "look"]).unwrap_or("wood"))?;
            let (at, long, turn) = w.way()?;
            let (wide, deep) = (w.number("wide", w.wide.unwrap_or(3.0), 0.5, 40.0)?, w.number("deep", 3.0, 0.0, 200.0)?);
            w.done("from .. to .., or at .. long turn, and of wide deep, which is how far down its posts go")?;
            (site.at, site.turn) = (at, turn);
            let (parts, slab) = ((long / 4.0).ceil().max(1.0) as i32, 0.25);
            let one = long / parts as f32;
            for i in 0..=parts {
                let x = (long * (i as f32 / parts as f32 - 0.5)).clamp(0.15 - long * 0.5, long * 0.5 - 0.15);
                for side in [-1.0, 1.0] {
                    if deep > 0.0 {
                        site.block(&format!("post{i}{}", if side < 0.0 { "a" } else { "b" }), Vec3::new(x, -slab - deep * 0.5, side * (wide * 0.5 - 0.2)), Vec3::new(0.3, deep, 0.3), 0.0, &of);
                    }
                }
            }
            for i in 0..parts {
                let x = long * ((i as f32 + 0.5) / parts as f32 - 0.5);
                site.block(&format!("deck{i}"), Vec3::new(x, -slab * 0.5, 0.0), Vec3::new(one, slab, wide), 0.0, &of);
            }
            let rail = Stuff { piece: 0.6, ..stuff("wood")? };
            for i in 0..=parts {
                let x = (long - 0.2) * (i as f32 / parts as f32 - 0.5);
                for (side, name) in [(-1.0, "a"), (1.0, "b")] {
                    let z = side * (wide * 0.5 - 0.08);
                    site.block(&format!("stake{i}{name}"), Vec3::new(x, 0.5, z), Vec3::new(0.12, 1.0, 0.12), 0.0, &rail);
                    if i < parts {
                        site.block(&format!("rail{i}{name}"), Vec3::new(x + (long - 0.2) / parts as f32 * 0.5, 1.06, z), Vec3::new((long - 0.2) / parts as f32, 0.12, 0.12), 0.0, &rail);
                    }
                }
            }
        }
        other => return Err(format!("nobody knows how to build a '{other}'. {USAGE}")),
    }
    Ok(site.out)
}

fn house(w: &mut Words, site: &mut Site) -> Result<()> {
    let is_tower = w.what == "tower";
    let size = w.take(&["size"]).unwrap_or(if is_tower { "5,5" } else { "8,6" });
    let size: Vec<f32> = size.split([',', 'x']).filter_map(|v| v.parse().ok()).collect();
    let (wide, deep) = match size[..] {
        [a] => (a, a),
        [a, b] => (a, b),
        _ => return Err("size is how wide and how deep: size=8,6. `floors` say how high".into()),
    };
    if !(3.0..=60.0).contains(&wide) || !(3.0..=60.0).contains(&deep) {
        return Err("a house is from 3 to 60 metres wide and deep".into());
    }
    let of = stuff(w.take(&["of", "material", "look", "walls"]).unwrap_or(if is_tower { "stone" } else { "brick" }))?;
    let floors = w.number("floors", if is_tower { 4.0 } else { 1.0 }, 1.0, 30.0)? as i32;
    let roof = w.take(&["roof"]).unwrap_or(if is_tower || floors > 3 { "flat" } else { "gable" });
    let has_windows = w.number("windows", 1.0, 0.0, 1.0)? > 0.0;
    site.turn = w.number("turn", 0.0, -360.0, 360.0)?;
    site.has_leaves = w.number("doors", 1.0, 0.0, 1.0)? > 0.0;
    w.done("size floors of roof windows doors turn")?;
    site.at = w.at.ok_or("where? Write: at X,Z, or X,Y,Z where the ground isn't flat")?;
    let boards = Stuff { look: "planks", kind: "wood", thick: 0.0, density: 600, piece: 0.6 };
    let (t, inner) = (of.thick, deep - of.thick * 2.0);
    let each = |long: f32| if has_windows { (long / 2.8).floor().max(1.0) as usize } else { 0 };
    let has_stairs = floors > 1 && inner >= 4.2 && wide >= 4.0;
    // The stairs go up along the right wall towards the front, and the hole above them leaves room for a head.
    let (run, steps_wide) = ((inner - 1.7).min(3.2), 1.0f32);
    let foot = inner * 0.5 - 0.9;
    let (hole_from, hole_to) = (foot - run, foot);
    site.block("ground-floor", Vec3::new(0.0, BOARDS * 0.5, 0.0), Vec3::new(wide - t * 2.0, BOARDS, inner), 0.0, &boards);
    for floor in 0..floors {
        let y = floor as f32 * (STOREY + SLAB);
        let one = |part: &str| if floors > 1 { format!("{part}{}", floor + 1) } else { part.to_string() };
        let tag = |part: &str| one(part) + "-";
        let front = if floor == 0 { spread(wide, 1, if has_windows { ((wide / 3.2) as usize / 2) * 2 } else { 0 }) } else { spread(wide, 0, each(wide)) };
        site.wall(&tag("front"), Vec3::new(0.0, y, (t - deep) * 0.5), wide, STOREY, t, &front, true, &of);
        site.wall(&tag("back"), Vec3::new(0.0, y, (deep - t) * 0.5), wide, STOREY, t, &spread(wide, 0, each(wide)), true, &of);
        // The side walls stand between the others. They are built along x as well, and turned.
        let (at, turn) = (site.at, site.turn);
        let (s, c) = (sin(turn * PI / 180.0), cos(turn * PI / 180.0));
        for (part, x) in [("left", (t - wide) * 0.5), ("right", (wide - t) * 0.5)] {
            (site.at, site.turn) = (at + Vec3::new(x * c, 0.0, -x * s), turn + 90.0);
            let holes = if part == "right" && has_stairs && floor + 1 < floors { Vec::new() } else { spread(inner, 0, each(inner)) };
            site.wall(&tag(part), Vec3::new(0.0, y, 0.0), inner, STOREY, t, &holes, true, &of);
        }
        (site.at, site.turn) = (at, turn);
        if floor + 1 == floors {
            break;
        }
        let top = y + STOREY + SLAB * 0.5;
        if !has_stairs {
            site.block(&one("floor"), Vec3::new(0.0, top, 0.0), Vec3::new(wide, SLAB, deep), 0.0, &boards);
            continue;
        }
        let edge = wide * 0.5 - t - steps_wide - 0.05;
        site.block(&one("floor"), Vec3::new((edge - wide * 0.5) * 0.5, top, 0.0), Vec3::new(edge + wide * 0.5, SLAB, deep), 0.0, &boards);
        for (part, from, to, x0) in [("landing", -deep * 0.5, hole_from, edge), ("beam", hole_from, hole_to, wide * 0.5 - t), ("rest", hole_to, deep * 0.5, edge)] {
            site.block(&one(part), Vec3::new((x0 + wide * 0.5) * 0.5, top, (from + to) * 0.5), Vec3::new(wide * 0.5 - x0, SLAB, to - from), 0.0, &boards);
        }
        let high = STOREY + SLAB;
        let words = [format!("rotation={:.2}", site.turn), "model".into(), format!("shape=stairs {steps_wide} {high} {run} 14"), "body".into(), "kind=still".into(), "density=600".into(), "breakable".into(), "kind=wood".into(), "piece=0.5".into(), "strength=2".into(), "material".into(), "look=oak".into()];
        site.put(&one("stairs"), Vec3::new(wide * 0.5 - t - steps_wide * 0.5, y + high * 0.5, foot - run * 0.5), &words);
    }
    let top = floors as f32 * (STOREY + SLAB) - SLAB;
    let over = 0.4;
    match roof {
        "none" => {}
        "flat" => {
            let slab = Stuff { look: "concrete", kind: "stone", thick: 0.0, density: 2300, piece: 0.7 };
            site.block("roof", Vec3::new(0.0, top + SLAB * 0.5, 0.0), Vec3::new(wide + 0.3, SLAB, deep + 0.3), 0.0, &slab);
            if is_tower {
                let count = (wide / 1.0) as i32;
                for i in 0..count {
                    let x = (i as f32 + 0.5) * wide / count as f32 - wide * 0.5;
                    for (z, part) in [((t - deep) * 0.5, "front-top"), ((deep - t) * 0.5, "back-top")] {
                        site.block(&format!("{part}{i}"), Vec3::new(x, top + SLAB + 0.35, z), Vec3::new(wide / count as f32 * 0.55, 0.7, t), 0.0, &of);
                    }
                }
            }
        }
        "gable" => {
            let tiles = Stuff { look: "roof tiles", kind: "wood", thick: 0.14, density: 700, piece: 0.5 };
            let steep = 36.0f32;
            let (rise, along) = (tan(steep * PI / 180.0), cos(steep * PI / 180.0));
            let half = deep * 0.5;
            for (part, x) in [("left-gable", (t - wide) * 0.5), ("right-gable", (wide - t) * 0.5)] {
                for (k, side) in [(1, -1.0f32), (2, 1.0)] {
                    // A wedge is high at its -x, which has to be the middle of the house.
                    let words = [
                        format!("rotation={:.2}", site.turn - 90.0 * side), "model".into(), format!("shape=wedge {half:.3} {:.3} {t}", half * rise), "body".into(), "kind=still".into(),
                        format!("density={}", of.density), "breakable".into(), format!("kind={}", of.kind), format!("piece={}", of.piece), "strength=2".into(), "material".into(), format!("look={}", of.look),
                    ];
                    site.put(&format!("{part}{k}"), Vec3::new(x, top + half * rise * 0.5, side * half * 0.5), &words);
                }
            }
            let long = (half + over) / along;
            for (part, side) in [("roof-front", -1.0f32), ("roof-back", 1.0)] {
                let z = side * (half + over) * 0.5;
                let y = top + half * rise - (half + over) * 0.5 * rise + tiles.thick * 0.5 / along;
                site.block(part, Vec3::new(0.0, y, z), Vec3::new(wide + 0.5, tiles.thick, long), side * steep, &tiles);
            }
            site.block("ridge", Vec3::new(0.0, top + half * rise + tiles.thick / along, 0.0), Vec3::new(wide + 0.5, 0.08, 0.34), 0.0, &tiles);
        }
        other => return Err(format!("roof={other} isn't there: gable, flat or none")),
    }
    Ok(())
}
