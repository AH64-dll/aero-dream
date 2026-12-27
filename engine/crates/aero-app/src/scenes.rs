//! Told scenes: plays hot-reloaded `NAME.scene` text files with keyframes, easing, cameras, sounds, captions,
//! script calls, control locking, live `scene` commands, and 60 fps frame export requests.
#[path = "scenes_parse.rs"]
mod parse;
pub use parse::{parse_scene, ParsedScene, SceneBeat, SceneEase, SceneValue, SCENE_HELP};
use parse::{eval_track, parse_vec3};

use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_math::{Quat, Vec3};
use aero_script::{rows, Controls, Timeline};
use aero_world::{Entity, Event, Value, World};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

/// Request queued by `scene film NAME FILE`, consumed by the app loop to write 60 fps PNG frames.
#[derive(Clone, Debug)]
pub struct FilmJob {
    pub scene: String,
    pub prefix: String,
    pub frames: u32,
}

pub type FilmQueue = Rc<RefCell<Vec<FilmJob>>>;

struct CachedFile {
    path: PathBuf,
    mtime: Option<SystemTime>,
    parsed: Result<ParsedScene, String>,
}

pub(crate) struct Scenes {
    folder: PathBuf,
    files: BTreeMap<String, CachedFile>,
    fired_upto: BTreeMap<u32, f32>,
    saved_cam_rank: BTreeMap<u32, i32>,
    troubles: Vec<String>,
    film_queue: FilmQueue,
    pending_seek: Option<(String, f32)>,
    pending_stop: bool,
    pending_skip: bool,
}

impl Scenes {
    pub fn new(folder: PathBuf, film_queue: FilmQueue) -> Self {
        Self {
            folder,
            files: BTreeMap::new(),
            fired_upto: BTreeMap::new(),
            saved_cam_rank: BTreeMap::new(),
            troubles: Vec::new(),
            film_queue,
            pending_seek: None,
            pending_stop: false,
            pending_skip: false,
        }
    }

    fn load_scene(&mut self, name: &str) -> Result<ParsedScene, String> {
        let path = resolve_path(&self.folder, name);
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let fresh = self.files.get(name).is_some_and(|c| c.path == path && c.mtime == mtime);
        if !fresh {
            let parsed = std::fs::read_to_string(&path)
                .map_err(|e| format!("{}: {e}. Put the file next to start.aero", path.display()))
                .and_then(|txt| parse_scene(&txt));
            if let Err(ref why) = parsed {
                self.troubles.push(format!("{name}: {why}"));
            }
            self.files.insert(name.to_string(), CachedFile { path, mtime, parsed });
        }
        self.files[name].parsed.clone()
    }

    fn apply_at(&mut self, world: &mut World, scene: &ParsedScene, t: f32, prev_t: f32, fire_oneshots: bool) {
        for ((ent_n, comp, field), keys) in &scene.tracks {
            let Some(entity) = world.lookup(ent_n) else { continue };
            let val = eval_track(keys, t);
            set_scene_value(world, entity, comp, field, &val);
        }
        let mut last_cam_rail: Option<(f32, f32, Vec3, Vec3, Option<String>, SceneEase)> = None;
        for (bi, &(bt, ref beat)) in scene.beats.iter().enumerate() {
            match beat {
                SceneBeat::CamRail { from, to, look, ease } => {
                    if bt <= t {
                        let end_t = scene.beats[bi + 1..]
                            .iter()
                            .find(|(_, b)| matches!(b, SceneBeat::CamRail { .. } | SceneBeat::CamCut { .. } | SceneBeat::CamTo { .. } | SceneBeat::End))
                            .map_or(scene.duration, |(nt, _)| *nt)
                            .max(bt + 0.001);
                        last_cam_rail = Some((bt, end_t, *from, *to, look.clone(), ease.clone()));
                    }
                }
                SceneBeat::CamTo { pos, look, .. } if bt <= t && (!fire_oneshots || bt > prev_t) => {
                    apply_cam_pose(world, *pos, look.as_deref());
                }
                SceneBeat::CamCut { target } if bt <= t && (!fire_oneshots || bt > prev_t) => {
                    if let Some(cam) = world.lookup(target) {
                        self.saved_cam_rank.entry(cam.index).or_insert_with(|| {
                            world
                                .get(cam, "camera", "rank")
                                .ok()
                                .and_then(|v| match v { Value::I32(r) => Some(r), _ => None })
                                .unwrap_or(0)
                        });
                        let _ = world.set(cam, "camera", "rank", &Value::I32(100));
                    }
                }
                SceneBeat::Play { entity, clip } if bt <= t && (!fire_oneshots || bt > prev_t) => {
                    if let Some(e) = world.lookup(entity) {
                        let tid = world.texts.put(clip);
                        let _ = world.set(e, "animator", "clip", &Value::Text(tid));
                    }
                }
                SceneBeat::Say { text } if bt <= t => set_caption(world, text),
                SceneBeat::Call { event, entity } if fire_oneshots && bt <= t && bt > prev_t => {
                    let src = entity.as_deref().and_then(|n| world.lookup(n)).unwrap_or(Entity::NONE);
                    let kind = world.texts.put(event);
                    world.events.send(Event { kind, source: src, target: Entity::NONE, value: t, at: Vec3::ZERO });
                }
                SceneBeat::Sound { name, volume } if fire_oneshots && bt <= t && bt > prev_t => {
                    play_sound(world, name, *volume);
                    let kind = world.texts.put(&format!("sound:{name}"));
                    world.events.send(Event { kind, source: Entity::NONE, target: Entity::NONE, value: *volume, at: Vec3::ZERO });
                }
                _ => {}
            }
        }
        if let Some((t0, t1, from, to, look, ease)) = last_cam_rail {
            let u = ease.eval(((t - t0) / (t1 - t0)).clamp(0.0, 1.0));
            apply_cam_pose(world, from + (to - from) * u, look.as_deref());
        }
    }
}

impl System for Scenes {
    fn name(&self) -> &'static str { "scenes" }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[("scene", SCENE_HELP)]
    }

    fn troubles(&mut self, _: &World) -> Vec<String> {
        std::mem::take(&mut self.troubles)
    }

    fn command(&mut self, _: &World, verb: &str, args: &[String], _: &Pool) -> Option<Result<Said, String>> {
        if verb != "scene" {
            return None;
        }
        let sub = args.first().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
        Some((|| match sub.as_str() {
            "play" => {
                let name = args.get(1).ok_or("usage: scene play NAME")?;
                let _ = self.load_scene(name)?;
                Ok(Said::Edit(format!("add scene_player timeline file={name} playing=1 time=0 ended=0 skip=0")))
            }
            "stop" => {
                self.pending_stop = true;
                Ok(Said::Words("scene stopped".into()))
            }
            "skip" => {
                self.pending_skip = true;
                Ok(Said::Words("scene skipped".into()))
            }
            "at" => {
                let t: f32 = args.get(1).ok_or("usage: scene at SECONDS [NAME]")?.parse().map_err(|_| "seconds must be a number")?;
                let name = args.get(2).cloned().unwrap_or_default();
                if !name.is_empty() {
                    let _ = self.load_scene(&name)?;
                }
                self.pending_seek = Some((name, t.max(0.0)));
                Ok(Said::Words(format!("scene at {t:.2}s")))
            }
            "film" => {
                let name = args.get(1).ok_or("usage: scene film NAME FILE")?;
                let prefix = args.get(2).ok_or("usage: scene film NAME FILE")?;
                let parsed = self.load_scene(name)?;
                let frames = ((parsed.duration * 60.0).ceil() as u32).max(1);
                self.film_queue.borrow_mut().push(FilmJob { scene: name.clone(), prefix: prefix.clone(), frames });
                Ok(Said::Words(format!("filming {name} ({frames} frames) to {prefix}")))
            }
            _ => Err(format!("unknown scene command '{sub}'. Use: play, stop, at, skip, film")),
        })())
    }

    fn save(&self) -> Vec<u8> {
        let mut b = Vec::from(*b"SCN1");
        b.extend_from_slice(&(self.fired_upto.len() as u32).to_le_bytes());
        for (&idx, &t) in &self.fired_upto {
            b.extend_from_slice(&idx.to_le_bytes());
            b.extend_from_slice(&t.to_le_bytes());
        }
        b
    }

    fn load(&mut self, _: &World, bytes: &[u8]) -> Result<(), String> {
        self.fired_upto.clear();
        if bytes.is_empty() {
            return Ok(());
        }
        if bytes.len() < 8 || &bytes[..4] != b"SCN1" {
            return Err("bad scene state".into());
        }
        let n = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        let mut at = 8;
        for _ in 0..n {
            let s = bytes.get(at..at + 8).ok_or("truncated scene state")?;
            let idx = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
            let t = f32::from_bits(u32::from_le_bytes([s[4], s[5], s[6], s[7]]));
            self.fired_upto.insert(idx, t);
            at += 8;
        }
        Ok(())
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let dt = around.dt;
        if let Some((name, t)) = self.pending_seek.take() {
            let target_name = if !name.is_empty() {
                name
            } else {
                rows::<Timeline>(world).1.first().map(|tl| world.texts.get(tl.file).to_string()).unwrap_or_default()
            };
            if let Ok(parsed) = self.load_scene(&target_name) {
                self.apply_at(world, &parsed, t, -1.0, false);
                if let Some(&i) = rows::<Timeline>(world).0.first() {
                    if let Some(e) = world.entity(i) {
                        let _ = world.set(e, "timeline", "time", &Value::F32(t));
                        let _ = world.set(e, "timeline", "playing", &Value::U32(0));
                    }
                }
            }
        }
        let mut lock_controls = false;
        let count = rows::<Timeline>(world).0.len();
        for i in 0..count {
            let (ids, tls) = rows::<Timeline>(world);
            let index = ids[i];
            let tl = tls[i];
            let Some(entity) = world.entity(index) else { continue };
            if self.pending_stop {
                let _ = world.set(entity, "timeline", "playing", &Value::U32(0));
                restore_cams(world, &mut self.saved_cam_rank);
                set_caption(world, "");
                continue;
            }
            if tl.file.0 == 0 || (tl.playing == 0 && tl.skip == 0 && !self.pending_skip) {
                continue;
            }
            let name = world.texts.get(tl.file).to_string();
            let Ok(parsed) = self.load_scene(&name) else { continue };
            let prev = self.fired_upto.get(&index).copied().unwrap_or(tl.time - dt);
            let do_skip = tl.skip != 0 || self.pending_skip;
            let mut next_t = if do_skip { parsed.duration } else { tl.time + tl.speed * dt };
            let mut ended = 0u32;
            let mut playing = tl.playing;
            if parsed.duration > 0.0 && next_t >= parsed.duration {
                if tl.looping != 0 && !do_skip {
                    next_t %= parsed.duration;
                    self.fired_upto.insert(index, -0.001);
                } else {
                    next_t = parsed.duration;
                    ended = 1;
                    playing = 0;
                }
            }
            self.apply_at(world, &parsed, next_t, prev, !do_skip);
            self.fired_upto.insert(index, next_t);
            let _ = world.set(entity, "timeline", "time", &Value::F32(next_t));
            if do_skip {
                let _ = world.set(entity, "timeline", "skip", &Value::U32(0));
            }
            if ended != tl.ended {
                let _ = world.set(entity, "timeline", "ended", &Value::U32(ended));
            }
            if playing != tl.playing {
                let _ = world.set(entity, "timeline", "playing", &Value::U32(playing));
            }
            if ended != 0 {
                restore_cams(world, &mut self.saved_cam_rank);
            } else if tl.lock_controls != 0 {
                lock_controls = true;
            }
        }
        self.pending_stop = false;
        self.pending_skip = false;
        if lock_controls {
            let (cids, _) = rows::<Controls>(world);
            let entities: Vec<Entity> = cids.iter().filter_map(|&i| world.entity(i)).collect();
            for e in entities {
                let _ = world.set(e, "controls", "walk", &Value::Vec2(aero_math::Vec2::ZERO));
                let _ = world.set(e, "controls", "look", &Value::Vec2(aero_math::Vec2::ZERO));
                let _ = world.set(e, "controls", "held", &Value::U32(0));
                let _ = world.set(e, "controls", "pressed", &Value::U32(0));
                let _ = world.set(e, "controls", "released", &Value::U32(0));
            }
        }
    }
}

fn set_scene_value(world: &mut World, entity: Entity, comp: &str, field: &str, val: &SceneValue) {
    let want = match val {
        SceneValue::Num(n) => match world.get(entity, comp, field) {
            Ok(Value::U32(_)) => Value::U32(*n as u32),
            Ok(Value::I32(_)) => Value::I32(*n as i32),
            _ => Value::F32(*n),
        },
        SceneValue::Vec3(v) => Value::Vec3(*v),
        SceneValue::Vec4(v) => {
            if matches!(world.get(entity, comp, field), Ok(Value::Quat(_))) {
                Value::Quat(Quat::new(v.x, v.y, v.z, v.w).normalize())
            } else {
                Value::Vec4(*v)
            }
        }
        SceneValue::Text(s) => Value::Text(world.texts.put(s)),
    };
    let _ = world.set(entity, comp, field, &want);
}

fn ensure_entity(world: &mut World, name: &str, tables: &[&str]) -> Entity {
    if let Some(e) = world.lookup(name) {
        return e;
    }
    let e = world.spawn(Some(name));
    for &t in tables {
        if let Ok(num) = world.table_number(t) {
            let _ = world.add(e, num);
        }
    }
    e
}

fn play_sound(world: &mut World, name: &str, volume: f32) {
    let e = ensure_entity(world, "scene_sound", &["place", "sound"]);
    let src = world.texts.put(name);
    let _ = world.set(e, "sound", "source", &Value::Text(src));
    let _ = world.set(e, "sound", "volume", &Value::F32(volume.clamp(0.0, 4.0)));
    let _ = world.set(e, "sound", "reach", &Value::F32(0.0));
    let cur = world.get(e, "sound", "play").ok().and_then(|v| match v { Value::U32(n) => Some(n), _ => None }).unwrap_or(0);
    let _ = world.set(e, "sound", "play", &Value::U32(cur.wrapping_add(1)));
}

fn apply_cam_pose(world: &mut World, pos: Vec3, look: Option<&str>) {
    let is_new = world.lookup("scene_cam").is_none();
    let cam = ensure_entity(world, "scene_cam", &["place", "camera"]);
    if is_new {
        let _ = world.set(cam, "camera", "rank", &Value::I32(100));
    }
    let _ = world.set(cam, "place", "position", &Value::Vec3(pos));
    if let Some(target_s) = look {
        let target_pos = parse_vec3(target_s).or_else(|| {
            world.lookup(target_s).and_then(|e| match world.get(e, "place", "position") {
                Ok(Value::Vec3(p)) => Some(p),
                _ => None,
            })
        });
        if let Some(tp) = target_pos {
            let dir = (tp - pos).normalize_or(-Vec3::Z);
            let yaw = aero_math::atan2(-dir.x, -dir.z);
            let pitch = aero_math::atan2(dir.y, (dir.x * dir.x + dir.z * dir.z).sqrt());
            let q = (Quat::from_axis_angle(Vec3::Y, yaw) * Quat::from_axis_angle(Vec3::X, pitch)).normalize();
            let _ = world.set(cam, "place", "rotation", &Value::Quat(q));
        }
    }
}

fn set_caption(world: &mut World, text: &str) {
    let is_new = world.lookup("scene_caption").is_none();
    let e = ensure_entity(world, "scene_caption", &["place", "label"]);
    if is_new {
        let _ = world.set(e, "place", "position", &Value::Vec3(Vec3::new(0.5, 0.88, 0.0)));
        let _ = world.set(e, "label", "screen", &Value::U32(1));
        let _ = world.set(e, "label", "align", &Value::F32(0.5));
        let _ = world.set(e, "label", "size", &Value::F32(0.045));
    }
    let tid = world.texts.put(text);
    let _ = world.set(e, "label", "text", &Value::Text(tid));
}

fn restore_cams(world: &mut World, saved: &mut BTreeMap<u32, i32>) {
    for (idx, rank) in std::mem::take(saved) {
        if let Some(e) = world.entity(idx) {
            let _ = world.set(e, "camera", "rank", &Value::I32(rank));
        }
    }
}

fn resolve_path(folder: &Path, name: &str) -> PathBuf {
    let p = Path::new(name);
    if p.is_absolute() || p.exists() {
        return p.to_path_buf();
    }
    let direct = folder.join(name);
    if direct.exists() || name.ends_with(".scene") {
        direct
    } else {
        folder.join(format!("{name}.scene"))
    }
}

#[cfg(test)]
#[path = "scenes_tests.rs"]
mod tests;
