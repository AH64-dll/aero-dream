//! Connects simulated cloth, ropes, cables, chains, and soft bodies to the renderer,
//! and provides one-line game commands (`flag`, `curtain`, `cape`, `sail`, `net`,
//! `tablecloth`, `banner`, `bridge`, `lamp`, `crane`, `grapple`, `chain`, `tear`, `soft`).
use crate::Result;
use aero_game::Said;
use aero_math::{Quat, Vec2, Vec3, PI};
use aero_mech::{Mechanics, SoftKind};
use aero_render::{Library, SoftBodyIn, SoftClothIn, SoftMat, SoftRopeIn};
use aero_script::{row_of, rows};
use aero_world::{Entity, Value, World};

/// One-line help entries registered by `Physics::commands()`.
pub(crate) const COMMANDS: &[(&str, &str)] = &[
    ("flag", "flag [NAME] [X,Y,Z] [W] [H] [COLOR] — pole and waving flag (uses sky.wind)"),
    ("curtain", "curtain [NAME] [X,Y,Z] [W] [H] [COLOR] — hanging curtain pushed aside by walkers"),
    ("cape", "cape [NAME] PERSON [COLOR] — cape pinned to a person's shoulders"),
    ("sail", "sail [NAME] [X,Y,Z] [W] [H] — mast and billowed linen sail catching wind"),
    ("net", "net [NAME] [X,Y,Z] [W] [D] — 4-post corner-pinned net that catches falling balls"),
    ("tablecloth", "tablecloth [NAME] [X,Y,Z] [W] [D] — table with draped linen cloth"),
    ("banner", "banner [NAME] [X,Y,Z] [W] [H] [COLOR] — tearable hanging banner (tear/burn)"),
    ("bridge", "bridge [NAME] [X1,Y1,Z1] [X2,Y2,Z2] [W] — walkable rope bridge with planks"),
    ("lamp", "lamp [NAME] [X,Y,Z] [LEN] — ceiling anchor with swinging lit lantern"),
    ("crane", "crane [NAME] [X,Y,Z] [H] [ARM] [LOAD_KG] — tower crane with swinging cable load"),
    ("grapple", "grapple [NAME] FROM TO — taut grappling rope and hook between two points"),
    ("chain", "chain [NAME] [X,Y,Z] [LEN] [BALL_KG] — swinging iron chain with wrecking ball"),
    ("tear", "tear NAME [X,Y,Z|burn] [RADIUS] — cuts a cloth/rope or burns a banner"),
    ("soft", "soft cushion|jelly|tyre|balloon [NAME] [X,Y,Z] [SIZE] — deformable soft body"),
];

/// Queued multi-entity prop blueprint spawned cleanly into `World` on the next `Physics::step`.
#[derive(Clone, Debug)]
pub(crate) enum PendingProp {
    Flag { name: String, at: Vec3, w: f32, h: f32, color: Vec3 },
    Curtain { name: String, at: Vec3, w: f32, h: f32, color: Vec3 },
    Cape { name: String, person: String, color: Vec3 },
    Sail { name: String, at: Vec3, w: f32, h: f32 },
    Net { name: String, at: Vec3, w: f32, d: f32 },
    Tablecloth { name: String, at: Vec3, w: f32, d: f32 },
    Banner { name: String, at: Vec3, w: f32, h: f32, color: Vec3 },
    Bridge { name: String, a: Vec3, b: Vec3, w: f32 },
    Lamp { name: String, at: Vec3, len: f32 },
    Crane { name: String, at: Vec3, h: f32, arm: f32, load_kg: f32 },
    Grapple { name: String, a: Vec3, b: Vec3 },
    Chain { name: String, at: Vec3, len: f32, ball_kg: f32 },
    Soft { kind: SoftKind, name: String, at: Vec3, size: f32 },
    Wheels { car: Entity, shape: String },
}

/// Pushes current cloth, rope/chain/cable, and soft body simulation states to the renderer.
pub(crate) fn push(mech: &Mechanics, world: &World, library: &Library, follows: bool) {
    let cloths = mech.cloth_views();
    let ropes = mech.rope_views();
    let bodies = mech.soft_views();
    if cloths.is_empty() && ropes.is_empty() && bodies.is_empty() {
        library.soft(|p| if !p.is_empty() { p.clear(); });
        return;
    }
    library.soft(|plan| {
        plan.set_cloths(cloths.iter().map(|c| {
            let mut mat = read_material(world, c.entity, SoftMat::default());
            if c.burning && c.burn_progress > 0.05 {
                let char_k = (1.0 - c.burn_progress * 0.65).max(0.18);
                mat.color = Vec3::new(
                    mat.color.x * (char_k + 0.35 * c.burn_progress).min(1.0),
                    mat.color.y * char_k,
                    mat.color.z * char_k * 0.6,
                );
            }
            SoftClothIn {
                entity: c.entity,
                cols: c.cols,
                rows: c.rows,
                hem: c.hem,
                burning: c.burning,
                burn_progress: c.burn_progress,
                positions: c.positions,
                torn_quads: &c.torn_quads,
                mat,
            }
        }), follows);
        plan.set_ropes(ropes.iter().map(|r| {
            let def = match r.kind {
                1 => SoftMat {
                    color: Vec3::new(0.14, 0.13, 0.12),
                    roughness: 0.62,
                    metal: 0.55,
                    fuzz: 0.0,
                    waxy: 0.0,
                    ..Default::default()
                },
                2 => SoftMat {
                    color: Vec3::new(0.28, 0.30, 0.34),
                    roughness: 0.35,
                    metal: 0.85,
                    fuzz: 0.0,
                    waxy: 0.0,
                    ..Default::default()
                },
                _ => SoftMat {
                    color: Vec3::new(0.60, 0.47, 0.30),
                    roughness: 0.92,
                    metal: 0.0,
                    fuzz: 0.35,
                    waxy: 0.0,
                    ..Default::default()
                },
            };
            SoftRopeIn {
                entity: r.entity,
                kind: r.kind,
                radius: r.radius,
                twist: r.twist,
                positions: r.positions,
                torn_segs: &r.torn_segs,
                mat: read_material(world, r.entity, def),
            }
        }), follows);
        plan.set_bodies(bodies.iter().map(|b| {
            let def = match b.kind {
                SoftKind::Cushion => SoftMat {
                    color: Vec3::new(0.76, 0.32, 0.24),
                    roughness: 0.86,
                    fuzz: 0.55,
                    waxy: 0.1,
                    ..Default::default()
                },
                SoftKind::Jelly => SoftMat {
                    color: Vec3::new(0.95, 0.18, 0.36),
                    roughness: 0.08,
                    clear: 0.35,
                    coat: 0.85,
                    fuzz: 0.0,
                    waxy: 0.85,
                    ..Default::default()
                },
                SoftKind::Tyre => SoftMat {
                    color: Vec3::new(0.08, 0.08, 0.09),
                    roughness: 0.82,
                    metal: 0.0,
                    fuzz: 0.0,
                    waxy: 0.0,
                    ..Default::default()
                },
                SoftKind::Balloon => SoftMat {
                    color: Vec3::new(0.94, 0.24, 0.18),
                    roughness: 0.18,
                    coat: 0.9,
                    fuzz: 0.0,
                    waxy: 0.55,
                    ..Default::default()
                },
            };
            SoftBodyIn {
                entity: b.entity,
                kind: b.kind as u8,
                half: b.half,
                radius: b.radius,
                minor: b.minor,
                positions: b.positions,
                mat: read_material(world, b.entity, def),
            }
        }), follows);
    });
}

fn read_material(world: &World, entity: Entity, fallback: SoftMat) -> SoftMat {
    let Some(m) = row_of::<aero_script::Material>(world, entity.index) else {
        return fallback;
    };
    SoftMat {
        color: m.color,
        roughness: m.roughness,
        metal: m.metal,
        clear: m.clear,
        coat: m.coat,
        fuzz: m.fuzz,
        waxy: m.waxy,
        repeat: m.repeat,
        image: world.texts.get(m.image).to_string(),
        look: world.texts.get(m.look).to_string(),
    }
}

/// Parses one of the soft-prop commands. Returns `None` if `verb` is not ours.
pub(crate) fn command(
    mech: &mut Mechanics,
    queue: &mut Vec<PendingProp>,
    world: &World,
    verb: &str,
    args: &[String],
) -> Option<Result<Said>> {
    match verb {
        "flag" => {
            let name = args.first().cloned().unwrap_or_else(|| "flag".into());
            let at = args.get(1).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::ZERO);
            let w = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2.2f32).clamp(0.4, 8.0);
            let h = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.4f32).clamp(0.3, 6.0);
            let color = args.get(4).map(|s| parse_color(s)).unwrap_or(Vec3::new(0.82, 0.12, 0.14));
            queue.push(PendingProp::Flag { name: name.clone(), at, w, h, color });
            Some(Ok(Said::Words(format!("flag '{name}' queued at {at:?}"))))
        }
        "curtain" => {
            let name = args.first().cloned().unwrap_or_else(|| "curtain".into());
            let at = args.get(1).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::ZERO);
            let w = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2.4f32).clamp(0.6, 8.0);
            let h = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2.6f32).clamp(0.8, 6.0);
            let color = args.get(4).map(|s| parse_color(s)).unwrap_or(Vec3::new(0.58, 0.11, 0.16));
            queue.push(PendingProp::Curtain { name: name.clone(), at, w, h, color });
            Some(Ok(Said::Words(format!("curtain '{name}' queued at {at:?}"))))
        }
        "cape" => {
            let name = args.first().cloned().unwrap_or_else(|| "cape".into());
            let person = args.get(1).cloned().unwrap_or_else(|| "player".into());
            let color = args.get(2).map(|s| parse_color(s)).unwrap_or(Vec3::new(0.65, 0.08, 0.10));
            queue.push(PendingProp::Cape { name: name.clone(), person: person.clone(), color });
            Some(Ok(Said::Words(format!("cape '{name}' queued for '{person}'"))))
        }
        "sail" => {
            let name = args.first().cloned().unwrap_or_else(|| "sail".into());
            let at = args.get(1).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::ZERO);
            let w = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(3.2f32).clamp(1.0, 10.0);
            let h = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(4.2f32).clamp(1.5, 12.0);
            queue.push(PendingProp::Sail { name: name.clone(), at, w, h });
            Some(Ok(Said::Words(format!("sail '{name}' queued at {at:?}"))))
        }
        "net" => {
            let name = args.first().cloned().unwrap_or_else(|| "net".into());
            let at = args.get(1).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::ZERO);
            let w = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(3.6f32).clamp(1.0, 10.0);
            let d = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3.6f32).clamp(1.0, 10.0);
            queue.push(PendingProp::Net { name: name.clone(), at, w, d });
            Some(Ok(Said::Words(format!("net '{name}' queued at {at:?}"))))
        }
        "tablecloth" => {
            let name = args.first().cloned().unwrap_or_else(|| "table".into());
            let at = args.get(1).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::ZERO);
            let w = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.8f32).clamp(0.8, 5.0);
            let d = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.2f32).clamp(0.6, 4.0);
            queue.push(PendingProp::Tablecloth { name: name.clone(), at, w, d });
            Some(Ok(Said::Words(format!("tablecloth '{name}' queued at {at:?}"))))
        }
        "banner" => {
            let name = args.first().cloned().unwrap_or_else(|| "banner".into());
            let at = args.get(1).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::ZERO);
            let w = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.2f32).clamp(0.4, 5.0);
            let h = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3.2f32).clamp(1.0, 8.0);
            let color = args.get(4).map(|s| parse_color(s)).unwrap_or(Vec3::new(0.16, 0.28, 0.62));
            queue.push(PendingProp::Banner { name: name.clone(), at, w, h, color });
            Some(Ok(Said::Words(format!("banner '{name}' queued at {at:?}"))))
        }
        "bridge" => {
            let name = args.first().cloned().unwrap_or_else(|| "bridge".into());
            let a = args.get(1).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::new(-4.0, 2.0, 0.0));
            let b = args.get(2).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::new(4.0, 2.0, 0.0));
            let w = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.6f32).clamp(0.8, 4.0);
            queue.push(PendingProp::Bridge { name: name.clone(), a, b, w });
            Some(Ok(Said::Words(format!("bridge '{name}' queued"))))
        }
        "lamp" => {
            let name = args.first().cloned().unwrap_or_else(|| "lamp".into());
            let at = args.get(1).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::new(0.0, 5.0, 0.0));
            let len = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2.2f32).clamp(0.4, 10.0);
            queue.push(PendingProp::Lamp { name: name.clone(), at, len });
            Some(Ok(Said::Words(format!("lamp '{name}' queued at {at:?}"))))
        }
        "crane" => {
            let name = args.first().cloned().unwrap_or_else(|| "crane".into());
            let at = args.get(1).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::ZERO);
            let h = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(9.0f32).clamp(4.0, 30.0);
            let arm = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(6.0f32).clamp(2.0, 20.0);
            let load_kg = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(400.0f32).clamp(10.0, 20000.0);
            queue.push(PendingProp::Crane { name: name.clone(), at, h, arm, load_kg });
            Some(Ok(Said::Words(format!("crane '{name}' queued at {at:?}"))))
        }
        "grapple" => {
            let name = args.first().cloned().unwrap_or_else(|| "grapple".into());
            let a = args.get(1).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::new(0.0, 1.4, 0.0));
            let b = args.get(2).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::new(0.0, 6.0, -5.0));
            queue.push(PendingProp::Grapple { name: name.clone(), a, b });
            Some(Ok(Said::Words(format!("grapple '{name}' queued"))))
        }
        "chain" => {
            let name = args.first().cloned().unwrap_or_else(|| "chain".into());
            let at = args.get(1).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::new(0.0, 6.5, 0.0));
            let len = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(4.5f32).clamp(0.8, 16.0);
            let ball_kg = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(800.0f32).clamp(20.0, 20000.0);
            queue.push(PendingProp::Chain { name: name.clone(), at, len, ball_kg });
            Some(Ok(Said::Words(format!("chain '{name}' queued at {at:?}"))))
        }
        "tear" => {
            let Some(name) = args.first() else {
                return Some(Err("usage: tear NAME [X,Y,Z|burn] [RADIUS]".into()));
            };
            let Some(entity) = world.lookup(name) else {
                return Some(Err(format!("no entity named '{name}'")));
            };
            if args.get(1).is_some_and(|s| s.eq_ignore_ascii_case("burn")) {
                if mech.burn_banner(entity) {
                    return Some(Ok(Said::Words(format!("burning '{name}'"))));
                }
                return Some(Err(format!("'{name}' is not a cloth entity")));
            }
            let default_at = row_of::<aero_script::Place>(world, entity.index)
                .map_or(Vec3::ZERO, |p| p.position);
            let at = args.get(1).and_then(|s| parse_vec3(s)).unwrap_or(default_at);
            let radius = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0.6f32).clamp(0.05, 5.0);
            let n = mech.tear_at(entity, at, radius);
            Some(Ok(Said::Words(format!("tore {n} links on '{name}'"))))
        }
        "soft" => {
            let kind_str = args.first().map(|s| s.as_str()).unwrap_or("cushion");
            let kind = match kind_str {
                "cushion" | "pillow" => SoftKind::Cushion,
                "jelly" | "blob" => SoftKind::Jelly,
                "tyre" | "tire" => SoftKind::Tyre,
                "balloon" => SoftKind::Balloon,
                other => return Some(Err(format!("unknown soft kind '{other}', use cushion|jelly|tyre|balloon"))),
            };
            let name = args.get(1).cloned().unwrap_or_else(|| kind_str.into());
            let at = args.get(2).and_then(|s| parse_vec3(s)).unwrap_or(Vec3::new(0.0, 2.5, 0.0));
            let size = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(0.55f32).clamp(0.15, 3.0);
            queue.push(PendingProp::Soft { kind, name: name.clone(), at, size });
            Some(Ok(Said::Words(format!("soft {kind_str} '{name}' queued at {at:?}"))))
        }
        "wheels" => {
            let Some(car) = args.first().and_then(|n| world.lookup(n)).filter(|e| row_of::<aero_script::Car>(world, e.index).is_some()) else {
                return Some(Err("usage: wheels CAR [SHAPE]. CAR is something with `car`, SHAPE has its axis along X and a radius of 0.4".into()));
            };
            let shape = if args.len() > 1 { args[1..].join(" ") } else { "ready car_wheel".into() };
            queue.push(PendingProp::Wheels { car, shape });
            Some(Ok(Said::Words(format!("{0}-wheel0.. are on '{0}'", args[0]))))
        }
        _ => None,
    }
}

/// Executes queued multi-entity prop blueprints cleanly against `world` and `mech`.
pub(crate) fn flush_spawns(queue: &mut Vec<PendingProp>, world: &mut World, mech: &mut Mechanics) {
    for prop in queue.drain(..) {
        match prop {
            PendingProp::Flag { name, at, w, h, color } => {
                let pole_h = h + 3.2;
                spawn_box_or_cyl(world, &format!("{name}_pole"), "cylinder", at + Vec3::Y * (pole_h * 0.5),
                    Vec3::new(0.08, pole_h, 0.08), Vec3::new(0.45, 0.46, 0.48), 0.35, 0.9, true);
                spawn_box_or_cyl(world, &format!("{name}_finial"), "sphere", at + Vec3::Y * (pole_h + 0.07),
                    Vec3::splat(0.16), Vec3::new(0.92, 0.75, 0.25), 0.25, 0.95, false);
                let (cols, rows) = (24u32, 16u32);
                let sp = w / (cols - 1) as f32;
                let e = spawn_cloth(world, &name, at + Vec3::new(0.05, pole_h - 0.1, 0.0),
                    Quat::IDENTITY, cols, rows, sp, 0.09, 0.0, 2, Entity::NONE, 3.4);
                set_mat(world, e, color, 0.88, 0.0, 0.42, 0.55, 0.0, 0.0, "linen scale=2 seed=7");
                mech.set_cloth_style(e, 0.012);
            }
            PendingProp::Wheels { car, shape } => {
                let Some(of) = row_of::<aero_script::Car>(world, car.index).copied().filter(|_| world.is_alive(car)) else { continue };
                let name = world.name(car);
                let is_its = |e: &Entity| row_of::<aero_script::Place>(world, e.index).is_some_and(|p| p.parent == car);
                let old: Vec<Entity> = rows::<aero_script::Wheel>(world).0.iter().filter_map(|i| world.entity(*i)).filter(is_its).collect();
                for e in old {
                    let _ = world.despawn(e);
                }
                let shape = world.texts.put(&shape);
                for number in 0..match of.kind { 0 | 4 => 4, 1 => 2, _ => 0 } {
                    let e = world.spawn(Some(&format!("{name}-wheel{number}")));
                    for t in ["place", "model", "wheel"] {
                        if let Ok(t) = world.table_number(t) { let _ = world.add(e, t); }
                    }
                    let _ = world.set(e, "place", "parent", &Value::Entity(car));
                    let _ = world.set(e, "place", "scale", &Value::Vec3(Vec3::splat(of.wheel_radius / 0.4)));
                    let _ = world.set(e, "model", "shape", &Value::Text(shape));
                    let _ = world.set(e, "wheel", "number", &Value::U32(number));
                }
            }
            PendingProp::Curtain { name, at, w, h, color } => {
                spawn_box_or_cyl(world, &format!("{name}_rod"), "cylinder", at + Vec3::Y * (h + 0.08),
                    Vec3::new(0.06, w + 0.4, 0.06), Vec3::new(0.28, 0.22, 0.16), 0.35, 0.85, false);
                if let Ok(rod) = world.find(&format!("{name}_rod")) {
                    let _ = world.set(rod, "place", "rotation",
                        &Value::Quat(Quat::from_axis_angle(Vec3::Z, PI * 0.5)));
                }
                let (cols, rows) = (18u32, 18u32);
                let sp = w / (cols - 1) as f32;
                let e = spawn_cloth(world, &name, at + Vec3::new(-w * 0.5, h, 0.0),
                    Quat::IDENTITY, cols, rows, sp, 0.35, 0.0, 1, Entity::NONE, 0.18);
                set_mat(world, e, color, 0.92, 0.0, 0.85, 0.22, 0.0, 0.0, "linen scale=4 seed=13");
                mech.set_cloth_style(e, 0.016);
            }
            PendingProp::Cape { name, person, color } => {
                let target = world.lookup(&person).unwrap_or(Entity::NONE);
                let at = if !target.is_none() {
                    row_of::<aero_script::Place>(world, target.index)
                        .map_or(Vec3::new(0.0, 1.4, 0.26), |p| p.position + Vec3::new(0.0, 0.54, 0.26))
                } else {
                    Vec3::new(0.0, 1.5, 0.26)
                };
                let e = spawn_cloth(world, &name, at, Quat::IDENTITY, 9, 12, 0.10, 0.28, 0.0, 1, target, 0.22);
                set_mat(world, e, color, 0.88, 0.0, 0.78, 0.25, 0.0, 0.0, "");
                mech.set_cloth_style(e, 0.01);
            }
            PendingProp::Sail { name, at, w, h } => {
                let mast_h = h + 2.2;
                spawn_box_or_cyl(world, &format!("{name}_mast"), "cylinder", at + Vec3::Y * (mast_h * 0.5),
                    Vec3::new(0.22, mast_h, 0.22), Vec3::new(0.36, 0.24, 0.14), 0.78, 0.0, true);
                spawn_box_or_cyl(world, &format!("{name}_yard"), "cylinder", at + Vec3::Y * (mast_h - 0.5),
                    Vec3::new(0.12, w + 0.4, 0.12), Vec3::new(0.36, 0.24, 0.14), 0.78, 0.0, false);
                if let Ok(y) = world.find(&format!("{name}_yard")) {
                    let _ = world.set(y, "place", "rotation",
                        &Value::Quat(Quat::from_axis_angle(Vec3::Z, PI * 0.5)));
                }
                let (cols, rows) = (18u32, 18u32);
                let sp = w / (cols - 1) as f32;
                let e = spawn_cloth(world, &name, at + Vec3::new(-w * 0.5, mast_h - 0.55, 0.22),
                    Quat::IDENTITY, cols, rows, sp, 0.28, 0.0, 1, Entity::NONE, 1.8);
                set_mat(world, e, Vec3::new(0.92, 0.88, 0.78), 0.88, 0.0, 0.25, 0.55, 0.0, 0.0,
                    "linen scale=2 seed=5");
                mech.set_cloth_style(e, 0.016);
                mech.set_cloth_pin_mode(e, 2);
            }
            PendingProp::Net { name, at, w, d } => {
                let h = 2.2;
                for (i, (dx, dz)) in [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)].into_iter().enumerate() {
                    spawn_box_or_cyl(world, &format!("{name}_p{i}"), "cylinder",
                        at + Vec3::new(dx * w, h * 0.5, dz * d),
                        Vec3::new(0.10, h, 0.10), Vec3::new(0.32, 0.30, 0.28), 0.7, 0.2, true);
                }
                let (cols, rows) = (13u32, 13u32);
                let sp = w / (cols - 1) as f32;
                let rot = Quat::from_axis_angle(Vec3::X, -PI * 0.5);
                let e = spawn_cloth(world, &name, at + Vec3::new(-w * 0.5, h, -d * 0.5),
                    rot, cols, rows, sp, 0.12, 0.0, 0, Entity::NONE, 0.15);
                set_mat(world, e, Vec3::new(0.72, 0.66, 0.52), 0.92, 0.0, 0.3, 0.35, 0.0, 0.0, "");
                mech.set_cloth_style(e, 0.008);
                mech.set_cloth_pin_mode(e, 1);
            }
            PendingProp::Tablecloth { name, at, w, d } => {
                let h = 0.82;
                spawn_box_or_cyl(world, &name, "box", at + Vec3::Y * (h * 0.5),
                    Vec3::new(w, h, d), Vec3::new(0.42, 0.28, 0.16), 0.65, 0.0, true);
                let drop = 0.44;
                let (cols, rows) = (18u32, 14u32);
                let sp = (w + drop * 2.0) / (cols - 1) as f32;
                let rot = Quat::from_axis_angle(Vec3::X, -PI * 0.5);
                let e = spawn_cloth(world, &format!("{name}_cloth"),
                    at + Vec3::new(-(w * 0.5 + drop), h + 0.10, -((rows - 1) as f32 * sp) * 0.5),
                    rot, cols, rows, sp, 0.24, 0.0, 0, Entity::NONE, 0.03);
                set_mat(world, e, Vec3::new(0.92, 0.90, 0.85), 0.88, 0.0, 0.45, 0.30, 0.0, 0.0,
                    "linen scale=2 seed=21");
                mech.set_cloth_style(e, 0.012);
            }
            PendingProp::Banner { name, at, w, h, color } => {
                spawn_box_or_cyl(world, &format!("{name}_bar"), "cylinder", at + Vec3::Y * (h + 0.06),
                    Vec3::new(0.08, w + 0.3, 0.08), Vec3::new(0.28, 0.26, 0.22), 0.4, 0.85, false);
                if let Ok(bar) = world.find(&format!("{name}_bar")) {
                    let _ = world.set(bar, "place", "rotation",
                        &Value::Quat(Quat::from_axis_angle(Vec3::Z, PI * 0.5)));
                }
                let (cols, rows) = (10u32, 20u32);
                let sp = w / (cols - 1) as f32;
                let e = spawn_cloth(world, &name, at + Vec3::new(-w * 0.5, h, 0.0),
                    Quat::IDENTITY, cols, rows, sp, 0.30, 0.0, 1, Entity::NONE, 0.32);
                set_mat(world, e, color, 0.86, 0.0, 0.55, 0.38, 0.0, 0.0, "linen scale=3 seed=9");
                mech.set_cloth_style(e, 0.014);
            }
            PendingProp::Bridge { name, a, b, w } => {
                let d = b - a;
                let len = d.length().max(1.0);
                let dir = d / len;
                let side = dir.cross(Vec3::Y).normalize_or(Vec3::Z);
                let hw = w * 0.5;
                for (i, p) in [a - side * hw, a + side * hw, b - side * hw, b + side * hw].into_iter().enumerate() {
                    spawn_box_or_cyl(world, &format!("{name}_post{i}"), "cylinder", p + Vec3::Y * 0.5,
                        Vec3::new(0.14, 1.4, 0.14), Vec3::new(0.36, 0.24, 0.14), 0.8, 0.0, true);
                }
                let r1 = spawn_rope(world, &format!("{name}_rail_l"), a - side * hw + Vec3::Y * 1.0,
                    b - a, 12, 0.15, true, true, Entity::NONE, Entity::NONE);
                let r2 = spawn_rope(world, &format!("{name}_rail_r"), a + side * hw + Vec3::Y * 1.0,
                    b - a, 12, 0.15, true, true, Entity::NONE, Entity::NONE);
                mech.set_rope_style(r1, 0, 0.04, 10.0);
                mech.set_rope_style(r2, 0, 0.04, 10.0);
                let planks = (len / 0.55).round().max(4.0) as usize;
                let yaw = aero_math::atan2(dir.x, dir.z);
                for i in 0..planks {
                    let t = (i as f32 + 0.5) / planks as f32;
                    let sag = -0.35 * (4.0 * t * (1.0 - t));
                    let pos = a.lerp(b, t) + Vec3::Y * sag;
                    let pe = spawn_box_or_cyl(world, &format!("{name}_plank{i}"), "box", pos,
                        Vec3::new(w, 0.08, 0.44), Vec3::new(0.46, 0.31, 0.18), 0.78, 0.0, true);
                    let _ = world.set(pe, "place", "rotation",
                        &Value::Quat(Quat::from_axis_angle(Vec3::Y, yaw)));
                }
            }
            PendingProp::Lamp { name, at, len } => {
                spawn_box_or_cyl(world, &format!("{name}_hook"), "sphere", at, Vec3::splat(0.14),
                    Vec3::new(0.2, 0.2, 0.22), 0.4, 0.9, true);
                let bob = spawn_dyn_body(world, &format!("{name}_bulb"), "sphere",
                    at - Vec3::Y * len, Vec3::splat(0.32), 2, 180.0);
                set_mat(world, bob, Vec3::new(1.0, 0.86, 0.55), 0.25, 0.0, 0.0, 0.8, 0.0, 0.0, "");
                let _ = world.set(bob, "model", "glow", &Value::F32(6.0));
                if let Ok(lt) = world.table_number("light") {
                    let _ = world.add(bob, lt);
                    let _ = world.set(bob, "light", "power", &Value::F32(180.0));
                    let _ = world.set(bob, "light", "color", &Value::Vec3(Vec3::new(1.0, 0.85, 0.55)));
                    let _ = world.set(bob, "light", "reach", &Value::F32(14.0));
                }
                let r = spawn_rope(world, &name, at, Vec3::new(0.0, -len, 0.0), 8, 0.08,
                    true, true, Entity::NONE, bob);
                mech.set_rope_style(r, 2, 0.018, 0.0);
            }
            PendingProp::Crane { name, at, h, arm, load_kg } => {
                spawn_box_or_cyl(world, &format!("{name}_tower"), "box", at + Vec3::Y * (h * 0.5),
                    Vec3::new(0.7, h, 0.7), Vec3::new(0.86, 0.62, 0.12), 0.45, 0.4, true);
                let tip = at + Vec3::new(arm, h, 0.0);
                spawn_box_or_cyl(world, &format!("{name}_jib"), "box", at + Vec3::new(arm * 0.4, h, 0.0),
                    Vec3::new(arm * 1.25, 0.55, 0.55), Vec3::new(0.86, 0.62, 0.12), 0.45, 0.4, true);
                let drop_len = (h * 0.55).max(2.0);
                let load_vol = 0.8 * 0.8 * 0.8;
                let load = spawn_dyn_body(world, &format!("{name}_load"), "box",
                    tip - Vec3::Y * drop_len, Vec3::splat(0.8), 1, (load_kg / load_vol).max(10.0));
                set_mat(world, load, Vec3::new(0.62, 0.60, 0.58), 0.85, 0.0, 0.0, 0.0, 0.0, 0.0, "");
                let r = spawn_rope(world, &name, tip, Vec3::new(0.0, -drop_len, 0.0), 10, 0.12,
                    true, true, Entity::NONE, load);
                mech.set_rope_style(r, 2, 0.025, 0.0);
            }
            PendingProp::Grapple { name, a, b } => {
                spawn_box_or_cyl(world, &format!("{name}_hook"), "cone", b, Vec3::splat(0.28),
                    Vec3::new(0.25, 0.27, 0.30), 0.35, 0.9, false);
                let r = spawn_rope(world, &name, a, b - a, 12, 0.1, true, true, Entity::NONE, Entity::NONE);
                mech.set_rope_style(r, 0, 0.026, 12.0);
            }
            PendingProp::Chain { name, at, len, ball_kg } => {
                spawn_box_or_cyl(world, &format!("{name}_anchor"), "box", at + Vec3::Y * 0.25,
                    Vec3::new(0.5, 0.5, 0.5), Vec3::new(0.22, 0.23, 0.25), 0.4, 0.85, true);
                let r_ball = 0.55;
                let vol = (4.0 / 3.0) * PI * r_ball * r_ball * r_ball;
                let ball = spawn_dyn_body(world, &format!("{name}_ball"), "sphere",
                    at - Vec3::Y * len, Vec3::splat(r_ball * 2.0), 2, (ball_kg / vol).max(100.0));
                set_mat(world, ball, Vec3::new(0.14, 0.15, 0.17), 0.42, 0.92, 0.0, 0.0, 0.0, 0.0, "");
                let segs = (len / 0.32).round().clamp(6.0, 32.0) as u32;
                let r = spawn_rope(world, &name, at, Vec3::new(0.0, -len, 0.0), segs, 0.45,
                    true, true, Entity::NONE, ball);
                mech.set_rope_style(r, 1, 0.085, 0.0);
                set_mat(world, r, Vec3::new(0.14, 0.13, 0.12), 0.62, 0.55, 0.0, 0.0, 0.0, 0.0, "");
            }
            PendingProp::Soft { kind, name, at, size } => {
                let e = world.spawn(Some(&name));
                for t in ["place", "material"] {
                    if let Ok(tn) = world.table_number(t) { let _ = world.add(e, tn); }
                }
                let _ = world.set(e, "place", "position", &Value::Vec3(at));
                let (half, radius, minor, mass) = match kind {
                    SoftKind::Cushion => {
                        set_mat(world, e, Vec3::new(0.76, 0.30, 0.22), 0.88, 0.0, 0.6, 0.1, 0.0, 0.0, "linen scale=4 seed=3");
                        (Vec3::new(size, size * 0.45, size), size, 0.0, 4.0)
                    }
                    SoftKind::Jelly => {
                        set_mat(world, e, Vec3::new(0.95, 0.18, 0.34), 0.08, 0.0, 0.0, 0.88, 0.85, 0.35, "");
                        (Vec3::splat(size), size, 0.0, 6.0)
                    }
                    SoftKind::Tyre => {
                        set_mat(world, e, Vec3::new(0.08, 0.08, 0.09), 0.62, 0.0, 0.0, 0.0, 0.0, 0.0, "");
                        (Vec3::splat(size), size * 0.85, size * 0.32, 12.0)
                    }
                    SoftKind::Balloon => {
                        set_mat(world, e, Vec3::new(0.94, 0.22, 0.18), 0.16, 0.0, 0.0, 0.55, 0.9, 0.0, "");
                        (Vec3::splat(size), size, 0.0, 0.5)
                    }
                };
                mech.spawn_soft(e, kind, at, half, radius, minor, mass);
            }
        }
    }
}

fn spawn_box_or_cyl(
    world: &mut World, name: &str, shape: &str, pos: Vec3, scale: Vec3,
    color: Vec3, rough: f32, metal: f32, solid: bool,
) -> Entity {
    let e = world.spawn(Some(name));
    for t in ["place", "model", "material"] {
        if let Ok(tn) = world.table_number(t) { let _ = world.add(e, tn); }
    }
    let _ = world.set(e, "place", "position", &Value::Vec3(pos));
    let _ = world.set(e, "place", "scale", &Value::Vec3(scale));
    let sid = world.texts.put(shape);
    let _ = world.set(e, "model", "shape", &Value::Text(sid));
    set_mat(world, e, color, rough, metal, 0.0, 0.0, 0.0, 0.0, "");
    if solid {
        if let Ok(bt) = world.table_number("body") {
            let _ = world.add(e, bt);
            let _ = world.set(e, "body", "kind", &Value::U32(0));
            let bshape = match shape { "sphere" => 2, "cylinder" => 4, _ => 1 };
            let _ = world.set(e, "body", "shape", &Value::U32(bshape));
            let _ = world.set(e, "body", "half", &Value::Vec3(scale * 0.5));
        }
    }
    e
}

fn spawn_dyn_body(
    world: &mut World, name: &str, shape: &str, pos: Vec3, scale: Vec3, bshape: u32, density: f32,
) -> Entity {
    let e = world.spawn(Some(name));
    for t in ["place", "model", "material", "body"] {
        if let Ok(tn) = world.table_number(t) { let _ = world.add(e, tn); }
    }
    let _ = world.set(e, "place", "position", &Value::Vec3(pos));
    let _ = world.set(e, "place", "scale", &Value::Vec3(scale));
    let sid = world.texts.put(shape);
    let _ = world.set(e, "model", "shape", &Value::Text(sid));
    let _ = world.set(e, "body", "kind", &Value::U32(2));
    let _ = world.set(e, "body", "shape", &Value::U32(bshape));
    let _ = world.set(e, "body", "half", &Value::Vec3(scale * 0.5));
    let _ = world.set(e, "body", "density", &Value::F32(density));
    e
}

#[allow(clippy::too_many_arguments)]
fn spawn_cloth(
    world: &mut World, name: &str, pos: Vec3, rot: Quat,
    cols: u32, rows: u32, spacing: f32, node_mass: f32, tear_ratio: f32,
    pin_top: u32, pin_body: Entity, wind_drag: f32,
) -> Entity {
    let e = world.spawn(Some(name));
    for t in ["place", "cloth", "material"] {
        if let Ok(tn) = world.table_number(t) { let _ = world.add(e, tn); }
    }
    let _ = world.set(e, "place", "position", &Value::Vec3(pos));
    let _ = world.set(e, "place", "rotation", &Value::Quat(rot));
    let _ = world.set(e, "cloth", "cols", &Value::U32(cols));
    let _ = world.set(e, "cloth", "rows", &Value::U32(rows));
    let _ = world.set(e, "cloth", "spacing", &Value::F32(spacing));
    let _ = world.set(e, "cloth", "node_mass", &Value::F32(node_mass));
    let _ = world.set(e, "cloth", "tear_ratio", &Value::F32(tear_ratio));
    let _ = world.set(e, "cloth", "pin_top", &Value::U32(pin_top));
    let _ = world.set(e, "cloth", "pin_body", &Value::Entity(pin_body));
    let _ = world.set(e, "cloth", "wind_drag", &Value::F32(wind_drag));
    e
}

#[allow(clippy::too_many_arguments)]
fn spawn_rope(
    world: &mut World, name: &str, pos: Vec3, end_offset: Vec3,
    segments: u32, node_mass: f32, pin_start: bool, pin_end: bool,
    start_body: Entity, end_body: Entity,
) -> Entity {
    let e = world.spawn(Some(name));
    for t in ["place", "rope", "material"] {
        if let Ok(tn) = world.table_number(t) { let _ = world.add(e, tn); }
    }
    let _ = world.set(e, "place", "position", &Value::Vec3(pos));
    let _ = world.set(e, "rope", "end_offset", &Value::Vec3(end_offset));
    let _ = world.set(e, "rope", "segments", &Value::U32(segments));
    let _ = world.set(e, "rope", "node_mass", &Value::F32(node_mass));
    let _ = world.set(e, "rope", "pin_start", &Value::U32(pin_start as u32));
    let _ = world.set(e, "rope", "pin_end", &Value::U32(pin_end as u32));
    let _ = world.set(e, "rope", "start_body", &Value::Entity(start_body));
    let _ = world.set(e, "rope", "end_body", &Value::Entity(end_body));
    e
}

#[allow(clippy::too_many_arguments)]
fn set_mat(
    world: &mut World, e: Entity, color: Vec3, rough: f32, metal: f32,
    fuzz: f32, waxy: f32, coat: f32, clear: f32, look: &str,
) {
    let _ = world.set(e, "material", "color", &Value::Vec3(color));
    let _ = world.set(e, "material", "roughness", &Value::F32(rough));
    let _ = world.set(e, "material", "metal", &Value::F32(metal));
    let _ = world.set(e, "material", "fuzz", &Value::F32(fuzz));
    let _ = world.set(e, "material", "waxy", &Value::F32(waxy));
    let _ = world.set(e, "material", "coat", &Value::F32(coat));
    let _ = world.set(e, "material", "clear", &Value::F32(clear));
    let _ = world.set(e, "material", "repeat", &Value::Vec2(Vec2::ONE));
    if !look.is_empty() {
        let lid = world.texts.put(look);
        let _ = world.set(e, "material", "look", &Value::Text(lid));
    }
}

fn parse_vec3(s: &str) -> Option<Vec3> {
    let mut it = s.split(',').map(|p| p.trim().parse::<f32>().ok());
    let (x, y, z) = (it.next()??, it.next()??, it.next()??);
    (x.is_finite() && y.is_finite() && z.is_finite()).then_some(Vec3::new(x, y, z))
}

fn parse_color(s: &str) -> Vec3 {
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(200) as f32 / 255.0;
            let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(200) as f32 / 255.0;
            let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(200) as f32 / 255.0;
            return Vec3::new(r, g, b);
        }
    }
    match s.to_ascii_lowercase().as_str() {
        "red" => Vec3::new(0.82, 0.12, 0.14),
        "blue" => Vec3::new(0.14, 0.28, 0.72),
        "gold" | "yellow" => Vec3::new(0.92, 0.74, 0.16),
        "green" => Vec3::new(0.16, 0.56, 0.22),
        "white" => Vec3::new(0.92, 0.90, 0.86),
        "black" => Vec3::new(0.08, 0.08, 0.10),
        "purple" | "velvet" => Vec3::new(0.42, 0.10, 0.48),
        "leather" | "brown" => Vec3::new(0.38, 0.22, 0.12),
        "linen" | "cream" => Vec3::new(0.88, 0.84, 0.74),
        _ => Vec3::new(0.82, 0.14, 0.16),
    }
}

const PROP_MARK: &[u8; 8] = b"PROP0001";

fn put_str(to: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    to.extend_from_slice(&(b.len() as u32).to_le_bytes());
    to.extend_from_slice(b);
}
fn put_v3(to: &mut Vec<u8>, v: Vec3) {
    for x in [v.x, v.y, v.z] { to.extend_from_slice(&x.to_le_bytes()); }
}
fn put_f(to: &mut Vec<u8>, x: f32) { to.extend_from_slice(&x.to_le_bytes()); }

fn take_u32(data: &[u8], pos: &mut usize) -> Option<u32> {
    let end = pos.checked_add(4)?;
    let s = data.get(*pos..end)?;
    *pos = end;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn take_f(data: &[u8], pos: &mut usize) -> Option<f32> {
    let v = f32::from_bits(take_u32(data, pos)?);
    v.is_finite().then_some(v)
}
fn take_v3(data: &[u8], pos: &mut usize) -> Option<Vec3> {
    Some(Vec3::new(take_f(data, pos)?, take_f(data, pos)?, take_f(data, pos)?))
}
fn take_str(data: &[u8], pos: &mut usize) -> Option<String> {
    let len = take_u32(data, pos)? as usize;
    if len > 4096 { return None; }
    let end = pos.checked_add(len)?;
    let s = data.get(*pos..end)?;
    *pos = end;
    std::str::from_utf8(s).ok().map(|t| t.to_string())
}

/// Appends queued `pending_props` behind a length + `PROP0001` trailer (zero bytes if empty).
pub(crate) fn save_pending(queue: &[PendingProp], to: &mut Vec<u8>) {
    if queue.is_empty() { return; }
    let from = to.len();
    to.extend_from_slice(&(queue.len() as u32).to_le_bytes());
    for p in queue {
        match p {
            PendingProp::Flag { name, at, w, h, color } => {
                to.push(0); put_str(to, name); put_v3(to, *at); put_f(to, *w); put_f(to, *h); put_v3(to, *color);
            }
            PendingProp::Curtain { name, at, w, h, color } => {
                to.push(1); put_str(to, name); put_v3(to, *at); put_f(to, *w); put_f(to, *h); put_v3(to, *color);
            }
            PendingProp::Cape { name, person, color } => {
                to.push(2); put_str(to, name); put_str(to, person); put_v3(to, *color);
            }
            PendingProp::Sail { name, at, w, h } => {
                to.push(3); put_str(to, name); put_v3(to, *at); put_f(to, *w); put_f(to, *h);
            }
            PendingProp::Net { name, at, w, d } => {
                to.push(4); put_str(to, name); put_v3(to, *at); put_f(to, *w); put_f(to, *d);
            }
            PendingProp::Tablecloth { name, at, w, d } => {
                to.push(5); put_str(to, name); put_v3(to, *at); put_f(to, *w); put_f(to, *d);
            }
            PendingProp::Banner { name, at, w, h, color } => {
                to.push(6); put_str(to, name); put_v3(to, *at); put_f(to, *w); put_f(to, *h); put_v3(to, *color);
            }
            PendingProp::Bridge { name, a, b, w } => {
                to.push(7); put_str(to, name); put_v3(to, *a); put_v3(to, *b); put_f(to, *w);
            }
            PendingProp::Lamp { name, at, len } => {
                to.push(8); put_str(to, name); put_v3(to, *at); put_f(to, *len);
            }
            PendingProp::Crane { name, at, h, arm, load_kg } => {
                to.push(9); put_str(to, name); put_v3(to, *at); put_f(to, *h); put_f(to, *arm); put_f(to, *load_kg);
            }
            PendingProp::Grapple { name, a, b } => {
                to.push(10); put_str(to, name); put_v3(to, *a); put_v3(to, *b);
            }
            PendingProp::Chain { name, at, len, ball_kg } => {
                to.push(11); put_str(to, name); put_v3(to, *at); put_f(to, *len); put_f(to, *ball_kg);
            }
            PendingProp::Wheels { car, shape } => {
                to.push(13); to.extend_from_slice(&car.index.to_le_bytes()); to.extend_from_slice(&car.generation.to_le_bytes()); put_str(to, shape);
            }
            PendingProp::Soft { kind, name, at, size } => {
                to.push(12); to.push(*kind as u8); put_str(to, name); put_v3(to, *at); put_f(to, *size);
            }
        }
    }
    let len = (to.len() - from) as u32;
    to.extend_from_slice(&len.to_le_bytes());
    to.extend_from_slice(PROP_MARK);
}

/// Strips and restores `pending_props` if a `PROP0001` trailer is present.
pub(crate) fn load_pending<'a>(queue: &mut Vec<PendingProp>, bytes: &'a [u8]) -> &'a [u8] {
    queue.clear();
    let Some(rest) = bytes.strip_suffix(PROP_MARK) else { return bytes };
    let Some((rest, len_b)) = rest.split_last_chunk::<4>() else { return bytes };
    let Some(at) = rest.len().checked_sub(u32::from_le_bytes(*len_b) as usize) else { return bytes };
    let (rest, own) = rest.split_at(at);
    if let Some(parsed) = parse_pending(own) {
        *queue = parsed;
    }
    rest
}

fn parse_pending(own: &[u8]) -> Option<Vec<PendingProp>> {
    let mut pos = 0usize;
    let count = take_u32(own, &mut pos)?;
    if count > 4096 { return None; }
    let mut parsed = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let &tag = own.get(pos)?;
        pos += 1;
        let item = match tag {
            0 => PendingProp::Flag {
                name: take_str(own, &mut pos)?, at: take_v3(own, &mut pos)?,
                w: take_f(own, &mut pos)?, h: take_f(own, &mut pos)?, color: take_v3(own, &mut pos)?,
            },
            1 => PendingProp::Curtain {
                name: take_str(own, &mut pos)?, at: take_v3(own, &mut pos)?,
                w: take_f(own, &mut pos)?, h: take_f(own, &mut pos)?, color: take_v3(own, &mut pos)?,
            },
            2 => PendingProp::Cape {
                name: take_str(own, &mut pos)?, person: take_str(own, &mut pos)?, color: take_v3(own, &mut pos)?,
            },
            3 => PendingProp::Sail {
                name: take_str(own, &mut pos)?, at: take_v3(own, &mut pos)?,
                w: take_f(own, &mut pos)?, h: take_f(own, &mut pos)?,
            },
            4 => PendingProp::Net {
                name: take_str(own, &mut pos)?, at: take_v3(own, &mut pos)?,
                w: take_f(own, &mut pos)?, d: take_f(own, &mut pos)?,
            },
            5 => PendingProp::Tablecloth {
                name: take_str(own, &mut pos)?, at: take_v3(own, &mut pos)?,
                w: take_f(own, &mut pos)?, d: take_f(own, &mut pos)?,
            },
            6 => PendingProp::Banner {
                name: take_str(own, &mut pos)?, at: take_v3(own, &mut pos)?,
                w: take_f(own, &mut pos)?, h: take_f(own, &mut pos)?, color: take_v3(own, &mut pos)?,
            },
            7 => PendingProp::Bridge {
                name: take_str(own, &mut pos)?, a: take_v3(own, &mut pos)?,
                b: take_v3(own, &mut pos)?, w: take_f(own, &mut pos)?,
            },
            8 => PendingProp::Lamp {
                name: take_str(own, &mut pos)?, at: take_v3(own, &mut pos)?, len: take_f(own, &mut pos)?,
            },
            9 => PendingProp::Crane {
                name: take_str(own, &mut pos)?, at: take_v3(own, &mut pos)?,
                h: take_f(own, &mut pos)?, arm: take_f(own, &mut pos)?, load_kg: take_f(own, &mut pos)?,
            },
            10 => PendingProp::Grapple {
                name: take_str(own, &mut pos)?, a: take_v3(own, &mut pos)?, b: take_v3(own, &mut pos)?,
            },
            11 => PendingProp::Chain {
                name: take_str(own, &mut pos)?, at: take_v3(own, &mut pos)?,
                len: take_f(own, &mut pos)?, ball_kg: take_f(own, &mut pos)?,
            },
            12 => {
                let &kb = own.get(pos)?;
                pos += 1;
                PendingProp::Soft {
                    kind: SoftKind::from_u8(kb), name: take_str(own, &mut pos)?,
                    at: take_v3(own, &mut pos)?, size: take_f(own, &mut pos)?,
                }
            }
            13 => PendingProp::Wheels {
                car: Entity { index: take_u32(own, &mut pos)?, generation: take_u32(own, &mut pos)? }, shape: take_str(own, &mut pos)?,
            },
            _ => return None,
        };
        parsed.push(item);
    }
    Some(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_props_roundtrip_and_compat() {
        let mut q = vec![
            PendingProp::Flag { name: "f".into(), at: Vec3::new(1.0, 2.0, 3.0), w: 2.0, h: 1.2, color: Vec3::X },
            PendingProp::Cape { name: "c".into(), person: "hero".into(), color: Vec3::Y },
            PendingProp::Bridge { name: "b".into(), a: Vec3::ZERO, b: Vec3::new(5.0, 0.0, 0.0), w: 1.6 },
            PendingProp::Soft { kind: SoftKind::Tyre, name: "t".into(), at: Vec3::new(0.0, 1.0, 0.0), size: 0.7 },
        ];
        let mut buf = b"PAYLOAD".to_vec();
        save_pending(&q, &mut buf);
        q.clear();
        let rest = load_pending(&mut q, &buf);
        assert_eq!(rest, b"PAYLOAD");
        assert_eq!(q.len(), 4);
        assert!(matches!(&q[0], PendingProp::Flag { name, .. } if name == "f"));
        assert!(matches!(&q[1], PendingProp::Cape { person, .. } if person == "hero"));
        assert!(matches!(&q[3], PendingProp::Soft { kind: SoftKind::Tyre, name, .. } if name == "t"));

        // Empty queue adds no trailer and clears old entries on load.
        let mut empty = b"OLD".to_vec();
        save_pending(&[], &mut empty);
        assert_eq!(empty, b"OLD");
        let rest2 = load_pending(&mut q, &empty);
        assert_eq!(rest2, b"OLD");
        assert!(q.is_empty());
    }
}
