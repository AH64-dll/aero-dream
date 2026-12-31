//! Fixed-tick character animation: clips, procedural bodies, life (<25m), quadrupeds, grip, IK, sockets.
#[path = "anim_gaze.rs"]
mod gaze;
#[path = "anim_eval.rs"]
pub(crate) mod eval;
#[path = "anim_joints.rs"]
mod joints;
#[path = "anim_springs.rs"]
mod springs;
#[path = "body_cache.rs"]
mod body_cache;
#[path = "beast_cook.rs"]
mod beast_cook;
#[path = "people_cook.rs"]
pub(crate) mod people_cook;
use aero_anim::hands::Touch;
use aero_anim::worn::{Hang, Weather, STEPS};
use eval::{
    Afloat, advance, advance_time, commit_animator, lay_hands, Grip, decode_state, encode_state, eval_base_pose, Heading, Large,
    commit_layer, select_clip, select_layer, Added, Job, JobOut, Grasp, LocoInput, Move, Person, Wears, WorkerScratch,
};
use springs::{SpringInput, Springs};

use crate::anim_rig::{ensure_body_registered, is_bare, norm, RigData};
use aero_anim::{
    apply_foot_ik_and_hip_drop, apply_look_at_chain, blend_additive, blend_masked,
    humanoid_stride, move_info, Figure, HumanoidGait, Pose,
    QuadrupedGait, SpringBoneChain, Want, HUMANOID_BONES,
};
use aero_assets::{CookedModelData, PictureFile};
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_math::{atan2, Affine, Quat, Vec3};
use aero_render::Library;
use aero_script::abi::RayAsk;
use aero_script::{
    row_of, rows, Agile, Animator, Blending, Body, Eyes, Goal, Locomotion, Model, Mover, Place, RagdollRig, Reach, Sits, Sky, Sound,
    SpringBone, Walker,
};
use aero_shape::people::{is_body_shape, parse_body_spec, BodySpec};
use aero_world::{Entity, Text, Value, World};
use crate::agile;
use crate::physics::Figures;
use crate::recordings::{Recordings, MOVES, USUAL};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// The takes of somebody who crouches, in a file of movements.
const DUCKING: &str = "crouched";
const LIFE_CUTOFF_M: f32 = 25.0;
/// Farther away, cloth goes with the body like a part of it.
const CLOTH_CUTOFF_M: f32 = 30.0;
/// The ends of the names of recordings that lead into a move and out of it.
const IN: &str = "_in";
const OUT: &str = "_out";

type LodEntry = (u32, bool, Vec<Affine>, Vec<f32>);
type CookDone = (String, Result<(CookedModelData, Vec<[PictureFile; 4]>), String>);

pub(crate) struct Playback {
    pub library: Library,
    waits: bool,
    cache_dir: PathBuf,
    standin_cooked: Option<CookedModelData>,
    pending_cook: BTreeSet<String>,
    cook_tx: Sender<(String, PathBuf)>,
    cook_rx: Receiver<CookDone>,
    checked: BTreeSet<Text>,
    checked_looks: BTreeSet<Text>,
    rigs: BTreeMap<String, Arc<RigData>>,
    rig_by_text: BTreeMap<Text, (u32, Arc<RigData>, Arc<aero_assets::CookedModelData>)>,
    /// Rigs of figures that only the renderer moves and whose joints somebody asked for.
    asked: std::cell::RefCell<BTreeMap<Text, Arc<RigData>>>,
    last_pos: BTreeMap<u32, (u32, Vec3)>,
    last_yaw: BTreeMap<u32, Heading>,
    sound_state: BTreeMap<u32, (u32, u32, f32)>,
    springs: BTreeMap<u32, Springs>,
    lod_cache: BTreeMap<u32, LodEntry>,
    recordings: Recordings,
    /// Clips that nobody has, and that were already complained about.
    told: BTreeSet<Text>,
    pub(crate) blends: crate::anim_blend::Plans,
    /// What was said about them.
    said: BTreeSet<String>,
    /// The style is that of its `locomotion`.
    figures: BTreeMap<u32, (u32, Text, Figure)>,
    /// How coats, skirts and hair hang on those who are near.
    hangs: BTreeMap<u32, (u32, Hang)>,
    /// Animals that may fall.
    beasts: BTreeMap<u32, (u32, Large)>,
    /// What physics is told of those who may fall.
    limbs: Figures,
    builds: crate::anim_rig::AllLimbs,
    last_tick: Option<u64>,
    /// Whose movements somebody measures.
    motions: crate::motion_report::Motions,
    /// Seconds of the last tick.
    dt: f32,
    results: Vec<JobOut>,
}

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// A person or an animal of these words.
pub(crate) fn cook_body(words: &str, lod: u8, cache_dir: &std::path::Path, pool: &Pool) -> Result<(CookedModelData, Vec<[PictureFile; 4]>), String> {
    let spec = parse_body_spec(words)?;
    if is_bare(words) {
        // A plain figure, the same for all, in case somebody looks after all.
        static PLAIN: std::sync::OnceLock<Option<CookedModelData>> = std::sync::OnceLock::new();
        let plain = PLAIN.get_or_init(|| aero_assets::cook_shape(&crate::anim_rig::body_to_shape("humanoid", 2).ok()?, pool).ok());
        return Ok((plain.clone().ok_or("no plain figure")?, Vec::new()));
    }
    if let Some(body) = body_cache::kept(cache_dir, words, lod) {
        return Ok(body);
    }
    let body = match spec {
        BodySpec::Human(spec) => people_cook::cook_humanoid_with_textures(&spec, lod, cache_dir, pool),
        BodySpec::Quad(spec) => beast_cook::cook(&spec, lod, cache_dir, pool),
    }?;
    body_cache::keep(cache_dir, words, lod, &body);
    Ok(body)
}

fn spawn_cook_worker() -> (Sender<(String, PathBuf)>, Receiver<CookDone>) {
    let (req_tx, req_rx) = channel::<(String, PathBuf)>();
    let (res_tx, res_rx) = channel::<CookDone>();
    let asked = Arc::new(std::sync::Mutex::new(req_rx));
    for _ in 0..(cores() / 4).clamp(1, 4) {
        let (asked, res_tx) = (asked.clone(), res_tx.clone());
        std::thread::spawn(move || {
            let pool = Pool::new(1);
            loop {
                // The lock is only held while waiting for the next one.
                let next = match asked.lock() {
                    Ok(from) => from.recv(),
                    Err(_) => return,
                };
                let Ok((words, cache_dir)) = next else { return };
                let res = cook_body(&words, 0, &cache_dir, &pool);
                if res_tx.send((words, res)).is_err() {
                    return;
                }
            }
        });
    }
    (req_tx, res_rx)
}

impl Playback {
    /// Creates `Playback` waiting synchronously for high-res people (used by tests and hidden runs).
    #[cfg(test)]
    pub fn new(library: Library) -> Playback {
        Self::with_waits(library, true, PathBuf::from("../../motions"))
    }

    /// Creates `Playback`. When `waits == false`, new people build on a background worker while showing a fast stand-in.
    /// `motions` is the folder of the engine's recordings.
    pub fn with_waits(library: Library, waits: bool, motions: PathBuf) -> Playback {
        let cache_dir = people_cook::people_cache_dir(library.folder());
        let (cook_tx, cook_rx) = spawn_cook_worker();
        library.make_with(|name| is_body_shape(name).then(|| crate::anim_rig::body_to_shape(name, 1).ok()).flatten());
        // Who is still being made is somebody plain for a moment, so that nothing waits.
        let standin = || aero_assets::cook_shape(&crate::anim_rig::body_to_shape("humanoid", 2).ok()?, &Pool::new(1)).ok();
        let standin_cooked = if waits { None } else { standin() };
        let recordings = Recordings::new(library.folder(), motions, waits);
        Playback {
            recordings,
            told: BTreeSet::new(),
            blends: Default::default(),
            said: BTreeSet::new(),
            figures: BTreeMap::new(),
            hangs: BTreeMap::new(),
            beasts: BTreeMap::new(),
            limbs: Figures::default(),
            builds: Default::default(),
            library,
            waits,
            cache_dir,
            standin_cooked,
            pending_cook: BTreeSet::new(),
            cook_tx,
            cook_rx,
            checked: BTreeSet::new(),
            checked_looks: BTreeSet::new(),
            rigs: BTreeMap::new(),
            rig_by_text: BTreeMap::new(),
            asked: Default::default(),
            last_pos: BTreeMap::new(),
            last_yaw: BTreeMap::new(),
            sound_state: BTreeMap::new(),
            springs: BTreeMap::new(),
            lod_cache: BTreeMap::new(),
            last_tick: None,
            motions: Default::default(),
            dt: 1.0 / 60.0,
            results: Vec::new(),
        }
    }

    fn poll_cooked_people(&mut self) {
        for name in self.library.rough().iter().filter(|n| !self.pending_cook.contains(*n)).cloned().collect::<Vec<_>>() {
            // What is wrong with their words is told by `troubles`.
            let _ = self.ensure_registered(&name);
        }
        while let Ok((name, res)) = self.cook_rx.try_recv() {
            self.pending_cook.remove(&name);
            if let Ok((cooked, textures)) = res {
                let _ = self.library.put_cooked(&name, cooked, textures);
                self.rigs.remove(&name);
                self.rig_by_text.clear();
                self.asked.borrow_mut().clear();
            }
        }
    }

    /// Makes many people at the same time, for those who wait for them.
    fn make_all(&self, names: &[String]) {
        let new: Vec<&String> =
            names.iter().filter(|n| !self.library.has(n) && parse_body_spec(n).is_ok()).collect();
        if !self.waits || new.len() < 2 {
            return;
        }
        let mut made: Vec<_> = new.iter().map(|_| None).collect();
        let folder = &self.cache_dir;
        Pool::new(cores().min(new.len())).slices(&mut made, 1, |first, some| {
            let pool = Pool::new(1);
            for (i, to) in some.iter_mut().enumerate() {
                *to = cook_body(new[first + i], 0, folder, &pool).ok();
            }
        });
        // Who is missing now is tried once more by `ensure_registered`, which says what is wrong.
        for (name, made) in new.iter().zip(made) {
            if let Some((cooked, textures)) = made {
                let _ = self.library.put_cooked(name, cooked, textures);
            }
        }
    }

    fn ensure_registered(&mut self, shape: &str) -> Result<(), String> {
        if !is_body_shape(shape) {
            return Ok(());
        }
        if self.library.has(shape) && !self.pending_cook.contains(shape) {
            return Ok(());
        }
        if self.waits || is_bare(shape) {
            let pool = Pool::new(2);
            return ensure_body_registered(&self.library, shape, 0, &self.cache_dir, &pool);
        }
        if !self.pending_cook.contains(shape) {
            // Immediately reuse pre-built stand-in (~0.02 ms, ZERO hitch!) and build full textured person on worker.
            if !self.library.has(shape) {
                if let Some(standin) = self.standin_cooked.as_ref().filter(|_| matches!(parse_body_spec(shape), Ok(BodySpec::Human(_)))) {
                    let _ = self.library.put_cooked(shape, standin.clone(), Vec::new());
                } else if let Ok(fast) = crate::anim_rig::body_to_shape(shape, 2) {
                    let _ = self.library.put(shape, &fast);
                }
            }
            if parse_body_spec(shape).is_ok() {
                self.pending_cook.insert(shape.to_string());
                let _ = self.cook_tx.send((shape.to_string(), self.cache_dir.clone()));
            }
        }
        Ok(())
    }

    /// Something that is wrong, once.
    pub(crate) fn tell(&mut self, why: String) {
        if self.said.len() < 1000 && self.said.insert(why.clone()) {
            self.recordings.wrong.push(why);
        }
    }

    /// How long a recorded move is.
    pub(crate) fn recorded_seconds(&mut self, name: &str) -> Option<f32> {
        let finder = self.recordings.get(MOVES)?;
        finder.motions.find(name).map(|t| (t.count - 1) as f32 / aero_anim::RATE)
    }

    /// Recorded moves go before those that code makes.
    pub(crate) fn move_at(&mut self, name: &str, seconds: f32) -> Option<Move> {
        let recorded = self.recordings.get(MOVES).and_then(|f| Move::recorded(&f, name, seconds));
        recorded.or_else(|| move_info(name).map(|_| Move::Code(name.to_string(), seconds)))
    }

    /// Whether a move ends by itself, however often it is asked to go on: a recorded one that doesn't go round.
    fn is_done_once(&mut self, name: &str) -> bool {
        self.recordings.get(MOVES).is_some_and(|f| f.motions.find(name).is_some_and(|t| !f.motions.is_round(t)))
    }

    /// The recorded way into a move or out of it, if it has one: `sit_in` and `sit_out` for `sit`.
    fn way(&mut self, name: &str, end: &str) -> Option<String> {
        let finder = self.recordings.get(MOVES).filter(|_| !name.is_empty())?;
        let way = format!("{name}{end}");
        finder.motions.find(&way).map(|_| way)
    }

    /// Chooses what goes on now, when that isn't simply the clip that is asked for: people sit down before they sit,
    /// and get up before they do something else.
    fn find_way(&mut self, world: &mut World, a: &mut Animator) {
        let is_wanted = |own: &str, wanted: &str| own.strip_suffix(IN) == Some(wanted);
        let (active, wanted) = (world.texts.get(a.active).to_string(), world.texts.get(a.clip).to_string());
        let mut go = |a: &mut Animator, name: &str, fades: bool| {
            (a.previous, a.previous_time) = if fades && a.blend > 0.0 { (a.active, a.time) } else { (Text(0), 0.0) };
            (a.active, a.time, a.blend_elapsed, a.ended) = (world.texts.put(name), 0.0, 0.0, 0);
        };
        if active == wanted || a.speed <= 0.0 {
            return;
        }
        let is_over = a.ended != 0;
        if is_wanted(&active, &wanted) && self.way(&wanted, IN).is_some() {
            if is_over {
                go(a, &wanted, false);
            }
            return;
        }
        let is_on_way_out = active.strip_suffix(OUT).is_some_and(|of| self.way(of, OUT).is_some());
        if is_on_way_out && !is_over {
            return;
        }
        if !is_on_way_out {
            if let Some(out) = self.way(active.strip_suffix(IN).unwrap_or(&active), OUT) {
                go(a, &out, true);
                return;
            }
        }
        if let Some(way) = self.way(&wanted, IN) {
            let fades = a.active.0 != 0;
            go(a, &way, fades);
        } else if is_on_way_out {
            go(a, &wanted, true);
        }
    }

    pub(crate) fn clip_duration(&mut self, shape_name: &str, clip_name: &str) -> Result<f32, String> {
        if is_body_shape(shape_name) || shape_name == "humanoid" {
            if let Some(seconds) = self.recorded_seconds(clip_name) {
                return Ok(seconds);
            }
            if let Some((dur, _)) = move_info(clip_name) {
                return Ok(dur);
            }
        }
        self.library.duration(shape_name, clip_name)
    }

    fn rig_for_text(&mut self, world: &World, shape_id: Text) -> Option<(Arc<RigData>, Arc<aero_assets::CookedModelData>)> {
        if let Some((_, rig, cooked)) = self.rig_by_text.get(&shape_id) {
            return Some((rig.clone(), cooked.clone()));
        }
        let shape = world.texts.get(shape_id).to_string();
        let (rig, cooked) = self.rig_for(&shape)?;
        let ver = rig.version;
        self.rig_by_text.insert(shape_id, (ver, rig.clone(), cooked.clone()));
        Some((rig, cooked))
    }

    fn rig_for(&mut self, shape: &str) -> Option<(Arc<RigData>, Arc<aero_assets::CookedModelData>)> {
        if is_body_shape(shape) {
            let _ = self.ensure_registered(shape);
        }
        let loaded = self.library.get(shape, self.waits).ok().flatten()?;
        let cached = self.rigs.get(shape).filter(|r| r.version == loaded.version).cloned();
        let rig = match cached {
            Some(r) => r,
            None => {
                let r = RigData::build(shape, &loaded)?;
                self.rigs.insert(shape.to_string(), r.clone());
                r
            }
        };
        Some((rig, loaded.cooked.clone()))
    }
}

/// How somebody swims who moves like that, and how fast.
fn stroke(velocity: Vec3, ahead: f32, is_under: bool) -> (&'static str, f32) {
    let speed = velocity.length();
    if speed < 0.3 {
        ("tread", 0.9)
    } else if ahead < -0.2 {
        ("swim_back", (speed / 1.2).clamp(0.7, 1.4))
    } else if speed < 1.35 || is_under {
        ("swim_breast", (speed / 1.1).clamp(0.75, 1.4))
    } else {
        ("swim", (speed / 1.8).clamp(0.8, 1.5))
    }
}

impl System for Playback {
    fn name(&self) -> &'static str { "animation" }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[
            ("shape", crate::models::SHAPE_HELP),
            ("looks", crate::models::LOOKS_HELP),
            ("motion", "motion NAME start|stop - watches how somebody moves from now on. After some steps, motion NAME gives JSON: how much each foot slides while it stands, and the tick and joint of the largest jump, knee turn and drop of the hips, with notes on what looks wrong"),
        ]
    }

    fn troubles(&mut self, world: &World) -> Vec<String> {
        let all: BTreeSet<Text> =
            rows::<Model>(world).1.iter().map(|m| m.shape).filter(|t| t.0 != 0).collect();
        let names: Vec<String> = all
            .difference(&self.checked)
            .map(|t| world.texts.get(*t).to_string())
            .collect();
        self.make_all(&names.iter().filter(|n| is_body_shape(n)).cloned().collect::<Vec<_>>());
        let mut wrong = std::mem::take(&mut self.recordings.wrong);
        for name in names {
            if is_body_shape(&name) {
                if let Err(why) = self.ensure_registered(&name) {
                    wrong.push(why);
                    continue;
                }
            }
            if let Err(why) = self.library.get(&name, false) {
                wrong.push(why);
            }
        }
        // Rigs of who isn't there any more hold whole bodies.
        if self.rig_by_text.len() > all.len() + 16 {
            self.rig_by_text.retain(|t, _| all.contains(t));
            let names: BTreeSet<&str> = all.iter().map(|t| world.texts.get(*t)).collect();
            self.rigs.retain(|name, _| names.contains(name.as_str()));
        }
        self.checked = all;
        wrong.extend(self.library.left_out());
        wrong.extend(crate::models::unknown_looks(world, &mut self.checked_looks));
        wrong
    }

    fn command(&mut self, world: &World, verb: &str, args: &[String], pool: &Pool) -> Option<Result<Said, String>> {
        if verb == "motion" {
            return Some(self.motions.command(world, args, self.dt).map(Said::Words));
        }
        self.library.poll();
        if verb == "looks" {
            return Some(Ok(Said::Words(crate::models::looks())));
        }
        if verb != "shape" {
            return None;
        }
        let words = args.join(" ");
        if is_body_shape(&words) && !self.library.has(&words) {
            if let Err(why) = ensure_body_registered(&self.library, &words, 0, &self.cache_dir, pool) {
                return Some(Err(why));
            }
        }
        Some(crate::models::shape(&self.library, &words).map(Said::Words))
    }

    fn save(&self) -> Vec<u8> {
        encode_state(&self.last_pos, &self.last_yaw, &self.springs, &self.figures, &self.hangs, &self.beasts)
    }

    fn load(&mut self, world: &World, bytes: &[u8]) -> Result<(), String> {
        self.last_pos.clear();
        self.last_yaw.clear();
        self.rig_by_text.clear();
        self.asked.borrow_mut().clear();
        self.sound_state.clear();
        self.springs.clear();
        self.figures.clear();
        self.hangs.clear();
        self.beasts.clear();
        self.lod_cache.clear();
        self.last_tick = None;
        decode_state(bytes, &mut self.last_pos, &mut self.last_yaw, &mut self.springs, &mut self.figures, &mut self.hangs, &mut self.beasts)?;
        self.tell_limbs(world, 1.0 / 60.0);
        Ok(())
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let dt = around.dt;
        if let Some(physics) = around.find::<crate::physics::Physics>() {
            self.pick_up(world, physics.fallen());
        }
        self.poll_cooked_people();
        self.library.poll();
        let follows = self.last_tick.is_some_and(|t| world.tick == t + 1);
        self.last_tick = Some(world.tick);
        self.step_blends(world, dt);
        self.step_animators(world, dt);
        if !self.waits && world.tick % 128 == 0 {
            self.recordings.look_again();
            self.figures.retain(|index, f| world.entity(*index).is_some_and(|e| e.generation == f.0));
        }
        if world.tick % 128 == 0 {
            self.hangs.retain(|index, h| world.entity(*index).is_some_and(|e| e.generation == h.0));
            self.beasts.retain(|index, b| world.entity(*index).is_some_and(|e| e.generation == b.0));
            self.springs.retain(|index, s| world.entity(*index).is_some_and(|e| e.generation == s.generation));
        }
        let (jobs, phases) = self.build_jobs(world, around, false);
        for (e, phase, air_time, land_time) in phases {
            for (field, value) in [("phase", phase), ("air_time", air_time), ("land_time", land_time)] {
                let _ = world.set(e, "locomotion", field, &Value::F32(value));
            }
        }
        let stays = jobs.iter().map(|j| j.0.entity.index).collect();
        let posed = self.eval_and_commit(world, around, dt, follows, jobs);
        Self::commit_joints(&mut world.joints, &posed, &stays);
        self.attach(world, &world.joints, follows);
        self.dt = dt;
        for e in self.motions.watched(world) {
            self.note_motion(world, e);
        }
        self.tell_limbs(world, dt);
        let felt: Vec<u32> = rows::<Locomotion>(world).0.iter().zip(rows::<Locomotion>(world).1).filter(|l| l.1.jolt != Vec3::ZERO).map(|l| *l.0).collect();
        for e in felt.into_iter().filter_map(|i| world.entity(i)).collect::<Vec<_>>() {
            let _ = world.set(e, "locomotion", "jolt", &Value::Vec3(Vec3::ZERO));
        }
    }

    fn joint(&self, world: &World, figure: Entity, name: &str) -> Option<Affine> {
        self.joint_now(world, figure, name)
    }

    fn look(&mut self, world: &World, around: &Around) {
        // As the next tick would see it, and then as if nobody had looked. Whoever was put somewhere else didn't run there.
        let (sounds, springs) = (self.sound_state.clone(), self.springs.clone());
        let (figures, hangs, beasts) = (self.figures.clone(), self.hangs.clone(), self.beasts.clone());
        let (mut jobs, _) = self.build_jobs(world, around, true);
        jobs.iter_mut().for_each(|j| j.0.lod_skip = false);
        let stays = jobs.iter().map(|j| j.0.entity.index).collect();
        let posed = self.eval_and_commit(world, around, around.dt, false, jobs);
        let mut joints = world.joints.clone();
        Self::commit_joints(&mut joints, &posed, &stays);
        self.attach(world, &joints, false);
        (self.sound_state, self.springs) = (sounds, springs);
        (self.figures, self.hangs, self.beasts) = (figures, hangs, beasts);
    }
}

/// Wind is never the same twice, nor at two places at once.
fn gust(wind: Vec3, at: Vec3, seconds: f32) -> Vec3 {
    if wind == Vec3::ZERO {
        return wind;
    }
    let of = |fast: f32, wide: f32| aero_math::sin(seconds * fast + (at.x + at.z * 0.7) * wide);
    let aside = wind.cross(Vec3::Y) * (of(1.9, 0.6) * 0.22 + of(4.3, 1.7) * 0.10);
    wind * (0.85 + of(1.1, 0.35) * 0.30 + of(3.1, 0.9) * 0.22) + aside
}

impl Playback {
    fn note_motion(&mut self, world: &World, e: Entity) {
        let Some(shape) = row_of::<Model>(world, e.index).map(|m| m.shape) else { return };
        let (Some((_, rig, _)), Some(moved), Some(body)) = (self.rig_by_text.get(&shape), self.library.pose_of(e), aero_render::whereabouts(world, e)) else { return };
        if !(rig.is_humanoid || rig.quad.is_some()) {
            return;
        }
        let stands = self.figures.get(&e.index).filter(|f| f.0 == e.generation).map(|f| f.2.planted());
        self.motions.note(world.tick, e, &body, &rig.skeleton, &moved, stands);
    }
}

/// How far a walk is, seconds in the air and since landing, of one figure after this tick.
type Phase = (Entity, f32, f32, f32);

impl Playback {
    pub fn with_figures(mut self, limbs: Figures) -> Playback {
        self.limbs = limbs;
        self
    }

    /// Goes on from how physics left those who get up.
    fn pick_up(&mut self, world: &World, fallen: &[aero_mech::Fallen]) {
        if fallen.is_empty() {
            return;
        }
        for one in fallen {
            let Some(place) = row_of::<Place>(world, one.entity.index) else { continue };
            let words = row_of::<Model>(world, one.entity.index).map_or("", |m| world.texts.get(m.shape));
            let limbs = self.builds.get(words);
            let bones = limbs.bones_of(&one.poses);
            let style = row_of::<Locomotion>(world, one.entity.index).map_or(Text(0), |l| l.style);
            let entry = self.figures.entry(one.entity.index).or_insert_with(|| (one.entity.generation, style, Figure::default()));
            (entry.0, entry.1) = (one.entity.generation, style);
            entry.2.take_over(&bones, &place.affine(), &limbs.skeleton);
        }
    }

    /// How everybody who may fall is right now.
    fn tell_limbs(&mut self, world: &World, dt: f32) {
        let mut limbs = self.limbs.borrow_mut();
        limbs.clear();
        let (ids, rigs) = rows::<RagdollRig>(world);
        if ids.is_empty() {
            return;
        }
        for index in ids.iter().zip(rigs).filter(|r| r.1.active == 0).map(|r| *r.0) {
            let (Some(entity), Some(place)) = (world.entity(index), row_of::<Place>(world, index)) else { continue };
            let body = place.affine();
            let of = self.builds.get(row_of::<Model>(world, index).map_or("", |m| world.texts.get(m.shape)));
            let large = |before: bool| -> Option<Vec<(Quat, Vec3)>> {
                if of.quad.is_some() {
                    let (_, large) = self.beasts.get(&index).filter(|b| b.0 == entity.generation)?;
                    let bones = &large[before as usize];
                    return (!bones.is_empty()).then(|| bones.iter().map(|(q, p)| ((body.rotation * *q).normalize(), body.position + body.rotation * *p)).collect());
                }
                let (_, _, figure) = self.figures.get(&index).filter(|f| f.0 == entity.generation)?;
                figure.large_bones(before, &body, &of.skeleton).map(|all| all.to_vec())
            };
            let Some(now) = large(false) else { continue };
            let poses = of.bodies_of(&now);
            let speeds = large(true).map(|before| {
                let per = 1.0 / dt.max(1e-3);
                of.bodies_of(&before).iter().zip(&poses).map(|(a, b)| {
                    let turn = b.1 * a.1.conjugate();
                    let spin = turn.vector() * (2.0 * per * if turn.w < 0.0 { -1.0 } else { 1.0 });
                    let limit = |v: Vec3, most: f32| v * (most / v.length().max(most));
                    (limit((b.0 - a.0) * per, 8.0), limit(spin, 15.0))
                }).collect::<Vec<_>>()
            });
            let speeds = speeds.unwrap_or_else(|| vec![(Vec3::ZERO, Vec3::ZERO); poses.len()]);
            limbs.insert(index, aero_mech::FigureNow { entity, poses, speeds });
        }
    }

    fn step_animators(&mut self, world: &mut World, dt: f32) {
        for i in 0..rows::<Animator>(world).0.len() {
            let (ids, anims) = rows::<Animator>(world);
            let (index, a) = (ids[i], anims[i]);
            let Some(entity) = world.entity(index) else { continue };
            let Some(shape) = row_of::<Model>(world, index).map(|m| m.shape) else { continue };
            let shape_name = world.texts.get(shape).to_string();

            let mut next = a;
            if a.active != a.clip && (is_body_shape(&shape_name) || shape_name == "humanoid") {
                self.find_way(world, &mut next);
            }
            let is_on_way = next.active != a.clip && next.active.0 != 0 && {
                let active = world.texts.get(next.active).to_string();
                [IN, OUT].iter().any(|end| active.strip_suffix(end).is_some_and(|of| self.way(of, end).is_some()))
            };
            if a.clip.0 == 0 && !is_on_way {
                // The last clip stays until `blend` has taken over.
                let fades = row_of::<Blending>(world, index).is_some_and(|b| b.share < 1.0 && b.clips.0 != 0);
                if a.active.0 != 0 && !fades {
                    for f in ["active", "previous", "active_shape"] {
                        let _ = world.set(entity, "animator", f, &Value::Text(Text(0)));
                    }
                    for f in ["time", "previous_time", "blend_elapsed"] {
                        let _ = world.set(entity, "animator", f, &Value::F32(0.0));
                    }
                    let _ = world.set(entity, "animator", "ended", &Value::U32(0));
                }
            } else if let Ok(req_dur) = self.clip_duration(&shape_name, world.texts.get(if is_on_way { next.active } else { a.clip })) {
                if is_on_way {
                    next.active_shape = shape;
                } else {
                    select_clip(&mut next, shape, req_dur, is_body_shape(&shape_name) || shape_name == "humanoid");
                }
                let dur = if is_on_way || next.active == a.clip {
                    req_dur
                } else if let Ok(cur) = self.clip_duration(&shape_name, world.texts.get(next.active)) {
                    cur
                } else {
                    next.active = a.clip;
                    next.previous = Text(0);
                    next.time = if a.speed < 0.0 { req_dur } else { 0.0 };
                    req_dur
                };
                let mut going = next;
                if a.looping != 0 && self.is_done_once(world.texts.get(next.active)) {
                    going.looping = 0;
                }
                let (time, ended) = advance(&going, dur, dt);
                if next.previous.0 != 0 {
                    next.blend_elapsed += dt;
                    if next.blend_elapsed + dt * 0.0001 >= a.blend {
                        next.previous = Text(0);
                    } else if let Ok(d) = self.clip_duration(&shape_name, world.texts.get(next.previous)) {
                        let mut old = a;
                        old.time = next.previous_time;
                        next.previous_time = advance(&old, d, dt).0;
                    } else {
                        next.previous = Text(0);
                    }
                    if next.older.0 != 0 {
                        let old = Animator { time: next.older_time, ..a };
                        let long = self.clip_duration(&shape_name, world.texts.get(next.older)).unwrap_or(0.0);
                        next.older_time = advance(&old, long, dt).0;
                    }
                }
                if next.previous.0 == 0 {
                    (next.older, next.older_time, next.older_share) = (Text(0), 0.0, 0.0);
                    next.previous_time = 0.0;
                    next.blend_elapsed = 0.0;
                }
                commit_animator(world, entity, &a, &next, time, ended);
            } else if is_body_shape(&shape_name) && !self.told.contains(&a.clip) && self.recordings.get(MOVES).is_some() {
                self.told.insert(a.clip);
                self.recordings.wrong.push(format!("people have no move \"{}\": see `help animator`", world.texts.get(a.clip)));
            } else if !is_body_shape(&shape_name) && shape_name != "humanoid" && !self.told.contains(&a.clip) {
                // One that is still loading has none yet, and says nothing about them.
                if let Err(why) = self.library.duration(&shape_name, world.texts.get(a.clip)) {
                    if why.contains("has no clip") {
                        self.told.insert(a.clip);
                        self.recordings.wrong.push(why);
                    }
                }
            }
            let mut long = |clip: Text| {
                let name = world.texts.get(clip);
                (self.clip_duration(&shape_name, name).unwrap_or(0.0), !self.is_done_once(name))
            };
            let mut on = |clip: Text, time: f32, speed: f32, looping: u32| {
                if clip.0 == 0 {
                    return time;
                }
                let (dur, may_loop) = long(clip);
                advance_time(time, speed, looping != 0 && may_loop, dur, dt)
            };
            let Some(mut now) = row_of::<Animator>(world, index).copied() else { continue };
            let mut has_news = select_layer(&mut now, dt);
            for (time, next) in [
                (&mut now.layer_time, on(a.layer_clip, a.layer_time, a.layer_speed, a.layer_looping)),
                (&mut now.additive_time, on(a.additive_clip, a.additive_time, a.additive_speed, a.additive_looping)),
                (&mut now.added_2_time, on(a.added_2_clip, a.added_2_time, a.added_2_speed, a.added_2_looping)),
            ] {
                has_news |= *time != next;
                *time = next;
            }
            if now.layer_previous.0 != 0 {
                now.layer_previous_time = on(now.layer_previous, now.layer_previous_time, now.layer_speed, now.layer_looping);
            }
            now.layer_active_time = now.layer_time;
            if has_news {
                commit_layer(world, entity, &now);
            }
        }
    }

    fn build_jobs(&mut self, world: &World, around: &Around, preview: bool) -> (Vec<(Job, Option<String>)>, Vec<Phase>) {
        let dt = around.dt;
        // Scan attachments once: record which parents need sockets and which hands grip a held prop.
        let mut grip_map: BTreeMap<u32, (f32, f32)> = BTreeMap::new();
        let mut socket_parents: BTreeSet<u32> = BTreeSet::new();
        {
            let (_, places) = rows::<Place>(world);
            for p in places {
                if p.parent.is_none() || p.joint.0 == 0 || !world.is_alive(p.parent) {
                    continue;
                }
                socket_parents.insert(p.parent.index);
                let j = world.texts.get(p.joint);
                let entry = grip_map.entry(p.parent.index).or_insert((0.0, 0.0));
                if j.contains("hand_l") || j.contains("forearm_l") {
                    entry.0 = 1.0;
                } else if j.contains("hand_r") || j.contains("forearm_r") {
                    entry.1 = 1.0;
                }
            }
        }

        let mut wanted = BTreeSet::new();
        for &i in rows::<Locomotion>(world).0 { wanted.insert(i); }
        for &i in rows::<SpringBone>(world).0 { wanted.insert(i); }
        for &i in rows::<Blending>(world).0 { wanted.insert(i); }
        for (&i, a) in rows::<Animator>(world).0.iter().zip(rows::<Animator>(world).1) {
            // The clips of a file are played by the renderer from the time in `animator`: only our own moves need joints.
            let mut moves = |clip: Text| clip.0 != 0 && (move_info(world.texts.get(clip)).is_some() || self.recorded_seconds(world.texts.get(clip)).is_some());
            let has_more = [a.layer_clip, a.layer_previous, a.additive_clip, a.added_2_clip, a.older].iter().any(|t| t.0 != 0);
            if moves(a.clip) || moves(a.active) || has_more {
                wanted.insert(i);
            }
        }
        // Cloth on whoever does nothing but fall.
        for &i in rows::<RagdollRig>(world).0 {
            let wears = row_of::<Model>(world, i).and_then(|m| self.rig_for_text(world, m.shape)).is_some_and(|r| r.0.worn.is_some());
            if wears { wanted.insert(i); }
        }
        // Any entity holding a prop needs its sockets evaluated.
        for &pi in &socket_parents { wanted.insert(pi); }

        let sky_wind = rows::<Sky>(world).1.first().map_or(Vec3::ZERO, |s| s.wind);
        // Of everybody who plays: what is left out for one is left out on all computers.
        let mut eyes: Vec<Vec3> = aero_script::views(world).iter().filter_map(|e| aero_script::placed(world, e.index).map(|p| p.position)).collect();
        if eyes.is_empty() {
            eyes.push(Vec3::ZERO);
        }

        // Pre-collect nearby entities once only when at least one person enables `look_near`.
        let any_look_near = rows::<Locomotion>(world).1.iter().any(|l| l.look_near != 0);
        let mut near_targets: Vec<(u32, Vec3, bool)> = Vec::new();
        if any_look_near {
            for (&pi, p) in rows::<Place>(world).0.iter().zip(rows::<Place>(world).1) {
                let is_person = row_of::<Locomotion>(world, pi).is_some();
                let spd = row_of::<Walker>(world, pi).map_or(0.0, |w| w.velocity.length())
                    .max(row_of::<Body>(world, pi).map_or(0.0, |b| b.velocity.length()));
                let moving = spd > 0.15;
                if is_person || moving {
                    let head_y = if is_person { 0.65 } else { 0.20 };
                    near_targets.push((pi, p.position + Vec3::Y * head_y, moving));
                }
            }
        }

        let mut jobs = Vec::with_capacity(wanted.len());
        let mut phase_updates = Vec::new();
        for index in wanted {
            let Some(entity) = world.entity(index) else { continue };
            let Some(model) = row_of::<Model>(world, index) else { continue };
            let Some(place_c) = row_of::<Place>(world, index) else { continue };
            let Some((rig, cooked)) = self.rig_for_text(world, model.shape) else { continue };
            let place = place_c.affine();

            let dist = eyes.iter().map(|e| place.position.distance(*e)).fold(f32::MAX, f32::min);
            let life_enabled = dist <= LIFE_CUTOFF_M;
            let lod_far = row_of::<Locomotion>(world, index).map_or(35.0, |l| l.lod_far);
            let lod_skip = if dist >= lod_far * 2.0 {
                (world.tick + index as u64) % 4 != 0
            } else if dist >= lod_far {
                (world.tick + index as u64) % 2 != 0
            } else {
                false
            };

            let forward_w = place.rotation * -Vec3::Z;
            let right_w = place.rotation * Vec3::X;
            let yaw = aero_math::atan2(-forward_w.x, -forward_w.z);
            let before = self.last_yaw.get(&index).filter(|h| h.generation == entity.generation).copied();
            // A preview needs the saved gaze, knee bend and gait, but an editor
            // transform is not a turn or a step. Only ticks commit this history.
            let prev_yaw = before.filter(|_| !preview).map_or(yaw, |h| h.yaw);
            let mut dyaw = yaw - prev_yaw;
            while dyaw > aero_math::PI { dyaw -= aero_math::TAU; }
            while dyaw < -aero_math::PI { dyaw += aero_math::TAU; }
            let turn_rate = if dt > 1e-6 { dyaw / dt } else { 0.0 };
            let mut heading = Heading { generation: entity.generation, yaw, ..before.unwrap_or_default() };

            let walker = row_of::<Walker>(world, index);
            let body = row_of::<Body>(world, index);
            let vel = if let Some(w) = walker { w.velocity }
                else if let Some(b) = body { b.velocity }
                else if let Some(&(g, p)) = self.last_pos.get(&index).filter(|_| !preview) {
                    if g == entity.generation && dt > 1e-6 { (place.position - p) / dt } else { Vec3::ZERO }
                } else { Vec3::ZERO };

            // Detect speech from `Sound` component (looping or recently triggered).
            let speaking = if life_enabled {
                if let Some(snd) = row_of::<Sound>(world, index) {
                    let st = self.sound_state.entry(index).or_insert((entity.generation, snd.play, 0.0));
                    if st.0 != entity.generation { *st = (entity.generation, snd.play, 0.0); }
                    if snd.play != st.1 { st.1 = snd.play; st.2 = 1.4; }
                    else { st.2 = (st.2 - dt).max(0.0); }
                    snd.source.0 != 0 && (snd.looping != 0 || st.2 > 0.0)
                } else { false }
            } else { false };

            // Resolve look target from `locomotion.look_at`, `eyes`, or `goal`.
            let mut look_world: Option<Vec3> = None;
            if let Some(l) = row_of::<Locomotion>(world, index) {
                if !l.look_at.is_none() && world.is_alive(l.look_at) {
                    look_world = aero_script::placed(world, l.look_at.index).map(|p| p.position);
                }
            }
            if look_world.is_none() && life_enabled {
                if let Some(eyes) = row_of::<Eyes>(world, index) {
                    if eyes.seeing != 0 {
                        if !eyes.best_target.is_none() && world.is_alive(eyes.best_target) {
                            look_world = aero_script::placed(world, eyes.best_target.index).map(|p| p.position);
                        } else if eyes.best_pos.is_finite() {
                            look_world = Some(eyes.best_pos);
                        }
                    }
                }
            }
            if look_world.is_none() && life_enabled {
                if let Some(goal) = row_of::<Goal>(world, index) {
                    if goal.active != 0 && goal.state == 1 {
                        if !goal.target.is_none() && world.is_alive(goal.target) {
                            look_world = aero_script::placed(world, goal.target.index).map(|p| p.position);
                        } else if goal.position.is_finite() {
                            look_world = Some(goal.position);
                        }
                    }
                }
            }
            if look_world.is_none() && life_enabled && !near_targets.is_empty() {
                if let Some(l) = row_of::<Locomotion>(world, index) {
                    if l.look_near != 0 {
                        let my_eye = place.position + Vec3::Y * 0.65;
                        let mut best_score = f32::MAX;
                        let mut best_pos = None;
                        for &(ti, tp, moving) in &near_targets {
                            if ti == index { continue; }
                            let to = tp - my_eye;
                            let d = to.length();
                            if d < 0.35 || d > 6.5 { continue; }
                            if (to / d).dot(forward_w) < 0.15 { continue; }
                            // Prefer moving things over stationary neighbors.
                            let score = if moving { d * 0.55 } else { d };
                            if score < best_score {
                                best_score = score;
                                best_pos = Some(tp);
                            }
                        }
                        if let Some(bp) = best_pos {
                            look_world = Some(bp);
                        }
                    }
                }
            }
            let look_target = look_world.map(|tp| place.rotation.conjugate() * (tp - place.position));
            if rig.is_humanoid {
                let eyes = (rig.humanoid_anchors[aero_anim::H_EYE_L] + rig.humanoid_anchors[aero_anim::H_EYE_R]) * 0.5;
                heading.gaze.step(look_target, eyes, dt);
            } else {
                heading.gaze = gaze::Gaze::default();
            }
            let (grip_left, grip_right) = grip_map.get(&index).map(|x| *x).unwrap_or((0.0, 0.0));

            let (mut loco_in, mut quad_gait, mut foot_deltas, mut person) = (None, None, None, None);
            let mut water = None;
            // Whoever is far away moves on by several ticks at once.
            let ticks = if dist >= lod_far * 2.0 { 4.0 } else if dist >= lod_far { 2.0 } else { 1.0 };
            if let Some(l) = row_of::<Locomotion>(world, index) {
                if rig.is_humanoid {
                    // Match the knee bend to the transition into and out of the crouch take.
                    let step = dt / 0.20;
                    heading.crouch = (heading.crouch + if l.crouching != 0 { step } else { -step }).clamp(0.0, 1.0);
                }
                let swims = walker.is_some_and(Walker::swims);
                let grounded = walker.map_or(true, |w| w.grounded != 0 || w.flying == 2 || swims);
                let fwd = Vec3::new(vel.x, 0.0, vel.z).dot(forward_w);
                let side = Vec3::new(vel.x, 0.0, vel.z).dot(right_w);
                let spd = (fwd * fwd + side * side).sqrt();
                let air_time = if grounded { 0.0 } else { l.air_time + dt };
                let land_time = if grounded && l.air_time > 0.15 { 0.25 } else { (l.land_time - dt).max(0.0) };
                let stride = humanoid_stride(spd, l.walk_speed, l.run_speed);
                let next_p = l.phase + if spd > 0.08 && grounded { dt * spd / stride } else { 0.0 };
                let mut phase = if spd > 0.08 { next_p - next_p.floor() } else { l.phase };
                if let Some(quad) = &rig.quad {
                    let gait = &mut heading.pace;
                    let soft = |have: &mut f32, want: f32, seconds: f32| *have += (want - *have) * (dt * ticks / seconds).min(1.0);
                    soft(&mut gait[0], fwd, 0.12);
                    soft(&mut gait[1], side, 0.12);
                    soft(&mut gait[2], turn_rate, 0.15);
                    soft(&mut gait[3], if air_time > 0.06 { 1.0 } else { 0.0 }, 0.08);
                    let [forward, side, turning, air] = heading.pace;
                    phase = l.phase + quad.strides(forward, side, turning) * dt * (1.0 - air);
                    phase -= phase.floor();
                    // A figure of physics is held by its middle, others by the ground they stand on.
                    let below = walker.map_or(0.0, |w| w.height * 0.5);
                    let mut ground = [0.0; 4];
                    if !lod_skip && dist <= 25.0 && l.foot_ik != 0 && grounded && !swims {
                        let high = 0.6 * rig.height;
                        ground = quad.toes.map(|toe| {
                            let at = place.position + place.rotation * toe - Vec3::Y * below;
                            let ask = RayAsk { from: at + Vec3::Y * high, direction: -Vec3::Y, reach: high * 2.0, ignore: entity };
                            around.ray(&ask).filter(|hit| hit.distance > 0.0).map_or(0.0, |hit| hit.point.y - at.y)
                        });
                    }
                    quad_gait = Some(QuadrupedGait {
                        forward_speed: forward, side_speed: side, turn_rate: turning, phase,
                        time: world.tick as f32 * dt, seed: index, below, ground, air, climb: vel.y,
                    });
                }
                if let Some(w) = walker.filter(|_| swims && rig.is_humanoid) {
                    let (stroke, rate) = stroke(vel, fwd, w.depth > w.height * 1.05);
                    let seconds = self.recorded_seconds(stroke).or_else(|| move_info(stroke).map(|m| m.0)).unwrap_or(2.0);
                    phase = l.phase + dt * rate / seconds;
                    phase -= phase.floor();
                    // The hips are a bit under the surface. Deep down they are in the middle.
                    let (below, tips) = match stroke {
                        "tread" => (0.5, 0.0),
                        "swim_breast" => (0.18, 1.0),
                        "swim_back" => (0.02, -1.0),
                        _ => (0.14, 1.0),
                    };
                    let climb = tips * atan2(vel.y, spd.max(0.3)).clamp(-1.3, 1.3);
                    let lift = (w.depth - w.height * 0.5 - below).min(0.36 - below * 0.2);
                    water = self.move_at(stroke, phase * seconds).map(|m| (m, Afloat { lift, climb }));
                }
                if (phase - l.phase).abs() > 1e-6 || (air_time - l.air_time).abs() > 1e-6 || (land_time - l.land_time).abs() > 1e-6 {
                    phase_updates.push((entity, phase, air_time, land_time));
                }
                if rig.quad.is_none() {
                    let pick = |t: Text, fb: Option<usize>| if t.0 != 0 { rig.clip_index(world.texts.get(t)) } else { fb };
                    loco_in = Some(LocoInput {
                        gait: HumanoidGait {
                            forward_speed: fwd, side_speed: side, turn_rate,
                            walk_speed: l.walk_speed, run_speed: l.run_speed, phase,
                            grounded, air_time, climb: vel.y, land_time, crouching: l.crouching != 0,
                            time: world.tick as f32 * dt, life_enabled,
                            entity_seed: index.wrapping_add(1), speaking,
                            eye_target: None, grip_left, grip_right,
                        },
                        idle: pick(l.idle, rig.auto.idle), walk: pick(l.walk, rig.auto.walk),
                        run: pick(l.run, rig.auto.run), strafe_l: pick(l.strafe_left, rig.auto.strafe_left),
                        strafe_r: pick(l.strafe_right, rig.auto.strafe_right), back: pick(l.back, rig.auto.back),
                        jump: pick(l.jump, rig.auto.jump), fall: pick(l.fall, rig.auto.fall),
                        land: pick(l.land, rig.auto.land), crouch: pick(l.crouch, rig.auto.crouch),
                    });
                    let looks_down = !lod_skip && dist <= 15.0 && l.foot_ik != 0 && grounded && !swims && walker.is_none_or(|w| w.flying != 2);
                    if looks_down && !rig.is_humanoid && rig.leg_bones.is_some() {
                        let foot_y = place.position.y;
                        let cast = |ox: f32| {
                            let xz = place.position + place.rotation * Vec3::new(ox, 0.0, 0.0);
                            let ask = RayAsk { from: Vec3::new(xz.x, foot_y + 0.55, xz.z), direction: -Vec3::Y, reach: 1.2, ignore: entity };
                            around.ray(&ask).map_or(0.0, |hit| (hit.point.y - foot_y).clamp(-0.35, 0.35))
                        };
                        foot_deltas = Some((cast(-0.1), cast(0.1)));
                    }
                    if rig.is_humanoid && !lod_skip {
                        let mut want = Want {
                            at: place.position, velocity: vel, wish: walker.map_or(vel, |w| w.wish), heading: yaw, turning: turn_rate,
                            ground: None, grounded: grounded && row_of::<Sits>(world, index).is_none(),
                            dip: 0.17 * aero_math::smoothstep(0.0, 1.0, heading.crouch), dt: dt * ticks,
                        };
                        let style = match world.texts.get(l.style) {
                            "" => USUAL,
                            other => other,
                        };
                        let finder = self.recordings.get(style);
                        let known = self.figures.get(&index).filter(|f| f.0 == entity.generation);
                        let mut figure = known.map_or_else(Figure::default, |f| f.2.clone());
                        if known.is_some_and(|f| f.1 != l.style) {
                            figure.elsewhere();
                        }
                        figure.sway.feel(vel, want.wish, l.jolt, grounded, walker.is_some_and(|w| w.flying == 2), want.dt);
                        // How high it is where the feet were in the last tick.
                        if let Some(balls) = figure.balls().filter(|_| looks_down) {
                            let foot_y = place.position.y - 0.9;
                            want.ground = Some([0, 1].map(|side| {
                                let mut at = balls[side];
                                if (at - place.position).length() > 1.8 {
                                    at = place.position + place.rotation * Vec3::new(side as f32 * 0.2 - 0.1, 0.0, 0.0);
                                }
                                let ask = RayAsk { from: Vec3::new(at.x, foot_y + 0.55, at.z), direction: -Vec3::Y, reach: 1.2, ignore: entity };
                                around.ray(&ask).filter(|hit| hit.distance > 0.0).map_or((0.0, Vec3::Y), |hit| (hit.point.y - foot_y, if hit.normal.y > 0.5 { hit.normal } else { Vec3::Y }))
                            }));
                        }
                        let recorded = finder.and_then(|f| {
                            // The usual recordings also have somebody who ducks.
                            let own = f.motions.takes.first().map_or("", |t| aero_anim::style_of(&t.name)).to_string();
                            let is_ducking = l.crouching != 0;
                            if is_ducking && !f.has_style(DUCKING) { None } else { Some((f, if is_ducking { DUCKING.to_string() } else { own })) }
                        });
                        person = Some(Person { figure, want, rotation: place.rotation, recorded });
                    }
                }
            }

            let (mut base_clip, mut prev_clip, mut older_clip, mut base_move, mut prev_move, mut layer, mut layer_before, mut added, mut mask_name) =
                (None, None, None, None, None, None, None, [None, None], None);
            if let Some(a) = row_of::<Animator>(world, index) {
                let active_t = if a.active.0 != 0 { a.active } else { a.clip };
                // Who has done something goes on standing and walking.
                let is_over = a.ended != 0 && person.is_some() && self.is_done_once(world.texts.get(active_t));
                if active_t.0 != 0 && !is_over {
                    let aname = world.texts.get(active_t);
                    if let Some(ci) = rig.clip_index(aname) {
                        base_clip = Some((ci, a.time, a.looping != 0));
                        if a.previous.0 != 0 && a.blend > 0.0 {
                            if let Some(pi) = rig.clip_index(world.texts.get(a.previous)) {
                                prev_clip = Some((pi, a.previous_time, a.looping != 0, (a.blend_elapsed / a.blend).clamp(0.0, 1.0)));
                                older_clip = rig.clip_index(world.texts.get(a.older)).map(|oi| (oi, a.older_time, a.older_share));
                            }
                        }
                    } else if rig.is_humanoid {
                        base_move = self.move_at(aname, a.time);
                        if base_move.is_some() && a.previous.0 != 0 && a.blend > 0.0 {
                            let before = self.move_at(world.texts.get(a.previous), a.previous_time);
                            prev_move = before.map(|b| (b, (a.blend_elapsed / a.blend).clamp(0.0, 1.0)));
                        }
                    }
                }
                let mut layer_of = |clip: Text, time: f32| {
                    let cname = world.texts.get(clip);
                    let index = rig.clip_index(cname);
                    let shown = if index.is_none() && rig.is_humanoid { self.move_at(cname, time) } else { None };
                    let mut weight = a.layer_weight;
                    if shown.is_some() && self.is_done_once(cname) {
                        // It comes and goes by itself.
                        let long = self.recorded_seconds(cname).unwrap_or(0.0);
                        let part = (time.min(long - time) / 0.25).clamp(0.0, 1.0);
                        weight *= part * part * (3.0 - 2.0 * part);
                    }
                    (index, shown, time, weight, a.layer_looping != 0)
                };
                if a.layer_weight > 0.0 {
                    mask_name = (a.layer_mask.0 != 0).then(|| world.texts.get(a.layer_mask).to_string());
                    // From and to nothing only the weight changes.
                    let part = if a.layer_blend > 0.0 { (a.layer_elapsed / a.layer_blend).clamp(0.0, 1.0) } else { 1.0 };
                    let part = part * part * (3.0 - 2.0 * part);
                    layer = (a.layer_clip.0 != 0).then(|| layer_of(a.layer_clip, a.layer_time));
                    layer_before = (a.layer_previous.0 != 0 && part < 1.0).then(|| layer_of(a.layer_previous, a.layer_previous_time));
                    match (&mut layer, &mut layer_before) {
                        (Some(l), Some(b)) => (l.3, b.3) = (b.3 + (l.3 - b.3) * part, part),
                        (Some(l), None) => l.3 *= part,
                        (None, Some(b)) => {
                            b.3 *= 1.0 - part;
                            layer = layer_before.take();
                        }
                        (None, None) => {}
                    }
                }
                let mut add = |clip: Text, time: f32, from: f32, weight: f32, looping: u32| {
                    if clip.0 == 0 || weight <= 0.0 {
                        return None;
                    }
                    let cname = world.texts.get(clip);
                    let index = rig.clip_index(cname);
                    let shown = if index.is_none() && rig.is_humanoid { self.move_at(cname, time).zip(self.move_at(cname, from)) } else { None };
                    Some(Added { clip: index, shown, time, from, weight, looping: looping != 0 })
                };
                added = [
                    add(a.additive_clip, a.additive_time, a.additive_from, a.additive_weight, a.additive_looping),
                    add(a.added_2_clip, a.added_2_time, a.added_2_from, a.added_2_weight, a.added_2_looping),
                ];
            }

            let (mut afloat, mut rungs) = (None, None);
            if base_clip.is_none() && base_move.is_none() {
                if let Some((stroke, how)) = water {
                    (base_move, afloat) = (Some(stroke), Some(how));
                }
            }
            if let Some(a) = row_of::<Agile>(world, index).filter(|a| a.doing.0 != 0 && a.long > 0.0 && rig.is_humanoid) {
                let name = world.texts.get(a.doing);
                if name == crate::ladders::NAME {
                    rungs = crate::ladders::holds(world, a, &place, row_of::<Walker>(world, index).map_or(1.8, |w| w.height));
                    if let Some(r) = &rungs {
                        (base_move, prev_move, afloat) = (Some(Move::Code(name.to_string(), r.seconds)), None, None);
                        (base_clip, prev_clip) = (None, None);
                    }
                }
                let unturned = place.rotation.conjugate();
                let mut of = |take: &str, share: f32, holds: f32| {
                    let seconds = self.recorded_seconds(take)? * share;
                    let Some(Move::Recorded { finder, moment, part, .. }) = self.move_at(take, seconds) else { return None };
                    let grasp = (holds > 0.0).then(|| Grasp {
                        // The palm lies on the edge, so the wrist is a bit above it and before it.
                        at: unturned * (a.edge + Vec3::Y * 0.05 - place.position), along: Vec3::X, holds,
                    });
                    // On the ground the body rises by itself, elsewhere all of the figure goes up.
                    Some(Move::Recorded { finder, moment, part, grasp, rises: matches!(name, "roll" | "duck" | "up_front" | "up_back") })
                };
                if let Some(shown) = agile::shown(a, name) {
                    (base_move, afloat) = (of(shown.take, shown.part, shown.holds), None);
                    prev_move = shown.before.and_then(|(share, blend)| Some((of("pull", share, 0.0)?, blend)));
                    (base_clip, prev_clip) = (None, None);
                }
            }

            // Whoever swims, climbs or gets over a wall has no feet on the ground.
            let acts = afloat.is_some() || rungs.is_some() || row_of::<Agile>(world, index).is_some_and(|a| a.doing.0 != 0);
            let mix = if acts || lod_skip { None } else { self.mix_of(world, entity, &rig) };

            let spring = row_of::<SpringBone>(world, index).and_then(|s| {
                let before = self.springs.get(&index).filter(|s| s.generation == entity.generation).cloned();
                SpringInput::new(world, s, &rig, place_c, before, sky_wind, dt)
            });
            let needs_sockets = socket_parents.contains(&index);
            let wears = rig.worn.is_some().then(|| {
                let limp = self.library.ragdoll_bones(entity);
                let (is_near, is_limp) = (dist <= CLOTH_CUTOFF_M && !lod_skip, limp.is_some());
                let hips = limp.as_ref().and_then(|b| b.first()).map_or(place.position, |b| b.0 * rig.humanoid_anchors[0] + b.1);
                let ask = RayAsk { from: hips + Vec3::Y * 0.2, direction: -Vec3::Y, reach: 2.2, ignore: entity };
                let ground = if is_near { around.ray(&ask).map(|hit| hit.point.y) } else { None };
                let jolt = row_of::<Locomotion>(world, index).map_or(Vec3::ZERO, |l| l.jolt);
                let mut hang = self.hangs.get(&index).filter(|h| h.0 == entity.generation && is_near).map(|h| h.1.clone());
                if let (Some(cloth), Some(&(_, pivot))) = (hang.as_mut().filter(|_| !is_limp), self.last_pos.get(&index)) {
                    cloth.turn_with_body(pivot, dyaw, dt);
                }
                Wears { limp, hang, place, is_near, weather: Weather { wind: gust(sky_wind, hips, world.tick as f32 * dt), ground, jolt, dt, steps: if dist < 12.0 { STEPS } else if dist < 20.0 { 3 } else { 2 }, is_limp } }
            });
            let touches = if person.is_some() && !lod_skip { self.touches(world, around, entity, &rig, base_move.is_some()) } else { [None; 2] };
            if !preview {
                self.last_pos.insert(index, (entity.generation, place.position));
                self.last_yaw.insert(index, heading);
            }
            jobs.push((Job {
                gaze: heading.gaze, entity, rig, cooked, lod_skip, needs_sockets, base_clip, prev_clip, older_clip, base_move, afloat, rungs, prev_move,
                layer, layer_before, added, mix, loco: loco_in, quad_gait, foot_deltas, look_target, spring, person, wears, touches,
            }, mask_name));
        }

        (jobs, phase_updates)
    }

    /// What the hands of somebody are on: what `reach` says, or a wall that they push against.
    fn touches(&self, world: &World, around: &Around, entity: Entity, rig: &RigData, acts: bool) -> [Option<Grip>; 2] {
        let Some(place) = row_of::<Place>(world, entity.index) else { return [None; 2] };
        if let Some(r) = row_of::<Reach>(world, entity.index) {
            return [(r.left, r.left_at), (r.right, r.right_at)].map(|(thing, at)| {
                let its = if thing.is_none() || !world.is_alive(thing) { None } else { row_of::<Place>(world, thing.index) }?;
                // What hangs at a bone of this body goes with it, everything else is where it is.
                let bone = if its.parent == entity && its.joint.0 != 0 { rig.joint_index(&norm(world.texts.get(its.joint))) } else { None };
                let from = if bone.is_some() { its.affine() } else { aero_render::whereabouts(world, thing)? };
                let touch = Touch { what: thing.index, at: from.point(at), palm: from.rotation * r.palm, closed: r.closed };
                Some(Grip { touch, on: bone })
            });
        }
        let Some(w) = row_of::<Walker>(world, entity.index).filter(|w| w.grounded != 0 && w.flying == 0 && !acts) else { return [None; 2] };
        let hurry = w.wish.length();
        if hurry < 0.5 || w.velocity.dot(w.wish) > hurry * hurry * 0.6 {
            return [None; 2];
        }
        let ahead = Vec3::new(w.wish.x, 0.0, w.wish.z) * (1.0 / hurry);
        if (place.rotation * -Vec3::Z).dot(ahead) < 0.7 {
            return [None; 2];
        }
        let right = ahead.cross(Vec3::Y);
        [-0.19, 0.19].map(|aside| {
            // As high as the chest, or lower if what is there isn't.
            let hit = [0.36, 0.08, -0.15].iter().find_map(|up| {
                let ask = RayAsk { from: place.position + right * aside + Vec3::Y * *up, direction: ahead, reach: 0.75, ignore: entity };
                around.ray(&ask).filter(|hit| hit.distance > 0.05 && hit.normal.dot(ahead) < -0.5)
            })?;
            Some(Grip { touch: Touch { what: hit.entity.index, at: hit.point, palm: -hit.normal, closed: 0.0 }, on: None })
        })
    }

    /// Riders go up and down with the back that they sit on.
    fn seat_riders(&mut self, world: &World, jobs: &[(Job, Option<String>)]) {
        for (index, sits) in rows::<Sits>(world).0.iter().zip(rows::<Sits>(world).1).filter(|s| s.1.state != 0) {
            let find = |e: u32| jobs.iter().position(|j| j.0.entity.index == e);
            let Some((rider, ride)) = world.entity(*index).and_then(|e| Some((e, crate::seats::ride(world, e)?))) else { continue };
            let Some((me, beast)) = find(*index).zip(find(ride.thing.index)) else { continue };
            let Some(gait) = jobs[beast].0.quad_gait.as_ref().filter(|_| self.results[me].has_pose && self.results[beast].has_pose) else { continue };
            let Some(back) = self.results[beast].transforms.get(aero_anim::quadruped::Q_SPINE).copied() else { continue };
            let (Some(its), Some(own)) = (row_of::<Place>(world, ride.thing.index), row_of::<Place>(world, rider.index)) else { continue };
            let (its, own) = (its.affine(), own.affine());
            // The place of the seat, seen from the animal, and where that part of its back is now.
            let at = its.rotation.conjugate() * (ride.point - its.position);
            let now = back.point(at + Vec3::Y * gait.below);
            // Who rides stays more upright than the back.
            let part = if sits.state == 1 { (sits.time / sits.long.max(0.01)).min(1.0) } else { 1.0 };
            let tilt = its.rotation * Quat::IDENTITY.slerp(back.rotation, 0.65 * part) * its.rotation.conjugate();
            let to = ride.point + its.rotation * ((now - at) * part);
            let turn = own.rotation.conjugate() * tilt * own.rotation;
            let shift = own.rotation.conjugate() * (to + tilt * (own.position - ride.point) - own.position);
            let moved = Affine { position: shift, rotation: turn.normalize(), scale: Vec3::ONE };
            self.results[me].transforms.iter_mut().for_each(|t| *t = moved.child(t));
            self.results[me].socket_joints.iter_mut().for_each(|j| *j = moved.child(j));
        }
    }

    fn eval_and_commit(&mut self, world: &World, around: &Around, dt: f32, follows: bool, jobs: Vec<(Job, Option<String>)>) -> Vec<joints::Posed> {
        self.results.resize_with(jobs.len(), JobOut::default);
        let grain = (jobs.len() / around.pool.threads().max(1)).max(4);
        around.pool.slices(&mut self.results[..jobs.len()], grain, |start, chunk| {
            let mut ws = WorkerScratch {
                pose: Pose::new(HUMANOID_BONES + 4, 0), other: Pose::new(HUMANOID_BONES + 4, 0),
                third: Pose::new(HUMANOID_BONES + 4, 0), out: Pose::new(HUMANOID_BONES + 4, 0), mixed: Pose::new(HUMANOID_BONES + 4, 0),
                model: vec![Affine::IDENTITY; HUMANOID_BONES + 4], knots: Vec::new(), bones: Vec::new(), moves: Vec::new(),
            };
            for (k, out) in chunk.iter_mut().enumerate() {
                let (job, mask_name) = &jobs[start + k];
                out.entity = job.entity;
                out.has_pose = false;
                out.socket_joints.clear();
                out.spring_state = None;
                out.figure = None;
                out.hang = None;
                out.limp_knots.clear();
                if job.lod_skip { continue; }
                out.figure = job.person.as_ref().map(|p| p.figure.clone());
                eval_base_pose(job, &mut out.figure, &mut ws);
                let (rig, skel) = (&job.rig, &job.rig.skeleton);
                if let Some((clip_opt, ref shown, ltime, lweight, lloop)) = job.layer {
                    let write = |clip: Option<usize>, shown: &Option<Move>, time: f32, looping: bool, below: &Pose, to: &mut Pose| {
                        to.reset_from(if matches!(shown, Some(Move::Recorded { .. })) { below } else { &skel.rest_soa });
                        match clip {
                            Some(ci) => { rig.clips[ci].sample_into(skel, time, looping, to); true }
                            None => shown.as_ref().is_some_and(|m| m.write(skel, to)),
                        }
                    };
                    let ok = write(clip_opt, shown, ltime, lloop, &ws.out, &mut ws.other);
                    if ok && lweight > 0.0 {
                        if let Some((clip, ref shown, time, part, looping)) = job.layer_before {
                            if write(clip, shown, time, looping, &ws.out, &mut ws.third) {
                                ws.mixed.reset_from(&ws.other);
                                aero_anim::crossfade(&ws.third, &ws.other, part, &mut ws.mixed);
                                std::mem::swap(&mut ws.other, &mut ws.mixed);
                            }
                        }
                        let mask = mask_name.as_deref().map_or_else(
                            || aero_anim::BoneMask::filled(skel.joint_count(), 1.0),
                            |m| rig.mask_for(m),
                        );
                        ws.pose.reset_from(&ws.out);
                        blend_masked(&ws.pose, &ws.other, &mask, lweight, &mut ws.out);
                    }
                }
                for add in job.added.iter().flatten() {
                    ws.other.reset_from(&skel.rest_soa);
                    ws.third.reset_from(&skel.rest_soa);
                    let ok = match add.clip {
                        Some(ci) => {
                            rig.clips[ci].sample_into(skel, add.time, add.looping, &mut ws.other);
                            rig.clips[ci].sample_into(skel, add.from, false, &mut ws.third);
                            true
                        }
                        // A recording is seen from how it begins.
                        None => add.shown.as_ref().is_some_and(|(now, begun)| now.write(skel, &mut ws.other) && (matches!(begun, Move::Code(..)) || begun.write(skel, &mut ws.third))),
                    };
                    if ok {
                        ws.pose.reset_from(&ws.out);
                        blend_additive(&ws.pose, &ws.other, &ws.third, None, add.weight, &mut ws.out);
                    }
                }
                if let (Some(p), Some(f)) = (&job.person, &out.figure) {
                    f.sway.bend(p.want.heading, &mut ws.out);
                }
                if let (Some((dl, dr)), Some([tl, sl, fl, tr, sr, fr])) = (job.foot_deltas, rig.leg_bones) {
                    apply_foot_ik_and_hip_drop(skel, &mut ws.out, rig.root_bone, tl, sl, fl, tr, sr, fr, dl, dr, -Vec3::Z * 0.5, &mut ws.model);
                }
                if let (Some(p), Some(f)) = (&job.person, out.figure.as_mut()) {
                    f.stand(p.recorded.as_ref().map(|r| &*r.0), &p.want, skel, &mut ws.out, &mut ws.model);
                }
                if let Some(m) = &job.base_move {
                    m.hold(skel, &mut ws.out, &mut ws.model);
                }
                if let (Some(worn), Some(_)) = (&rig.worn, &job.person) {
                    skel.compute_model(&ws.out, &mut ws.model);
                    worn.spread_arms(skel, &mut ws.out, &mut ws.model, job.touches.map(|t| t.is_none()));
                }
                if rig.is_humanoid {
                    let near = job.loco.as_ref().is_some_and(|l| l.gait.life_enabled);
                    job.gaze.apply(skel, &mut ws.out, &mut ws.model, near);
                } else if let (Some(target), Some(head)) = (job.look_target, rig.head_bone) {
                    apply_look_at_chain(skel, &mut ws.out, head, rig.torso_bone, target, 0.72, 0.42, &mut ws.model);
                }
                // Head tracking turns the torso. Resolve hand contacts after it.
                if let (Some(p), Some(f)) = (&job.person, out.figure.as_mut()) {
                    lay_hands(job, p, &mut f.hands, &mut ws);
                }
                if let Some(sp) = &job.spring {
                    out.spring_state = Some(sp.step(job.entity.generation, skel, &mut ws.out, &mut ws.model, dt));
                }
                rig.write_node_transforms(&ws.out, &job.cooked, &mut ws.model, &mut out.transforms, &mut out.weights);
                // For people and animals that has just worked out the joints too.
                if !rig.is_humanoid && rig.quad.is_none() {
                    skel.compute_model(&ws.out, &mut ws.model);
                }
                out.socket_joints.extend_from_slice(&ws.model[..skel.joint_count()]);
                if let (Some(w), Some(worn)) = (&job.wears, &rig.worn) {
                    w.hang_on(worn, &mut ws, out);
                }
                out.is_world = rig.is_humanoid || rig.quad.is_some();
                out.has_pose = true;
            }
        });

        self.seat_riders(world, &jobs);
        let mut poses_out = Vec::with_capacity(jobs.len());
        let mut posed = Vec::with_capacity(jobs.len());
        for (idx, out) in self.results[..jobs.len()].iter_mut().enumerate() {
            let e = out.entity;
            let rig = &jobs[idx].0.rig;
            match joints::limp(&self.library, world, e, rig) {
                Some(limp) => posed.push((e, rig.joint_names.clone(), limp)),
                None if out.has_pose => posed.push((e, rig.joint_names.clone(), std::mem::take(&mut out.socket_joints))),
                None => {}
            }
            if let Some(figure) = out.figure.take() {
                let style = row_of::<Locomotion>(world, e.index).map_or(Text(0), |l| l.style);
                self.figures.insert(e.index, (e.generation, style, figure));
            }
            if let Some(hang) = out.hang.take() {
                self.hangs.insert(e.index, (e.generation, hang));
            } else if out.has_pose && jobs[idx].0.wears.is_some() {
                self.hangs.remove(&e.index);
            }
            if !out.limp_knots.is_empty() {
                self.library.hang_on_ragdoll(e, out.limp_knots.drain(..));
            }
            if out.has_pose && jobs[idx].0.rig.quad.is_some() && row_of::<RagdollRig>(world, e.index).is_some() {
                let now = aero_anim::Quadruped::LARGE.iter().filter_map(|b| out.transforms.get(*b)).map(|t| (t.rotation, t.position)).collect();
                let (generation, large) = self.beasts.entry(e.index).or_default();
                let before = std::mem::replace(&mut large[0], now);
                large[1] = if *generation == e.generation { before } else { Vec::new() };
                *generation = e.generation;
            }
            if out.has_pose {
                if jobs[idx].0.rig.is_humanoid && row_of::<Mover>(world, e.index).is_some() {
                    self.library.set_neck(e, jobs[idx].0.rig.skeleton.bind_model[aero_anim::H_NECK].position);
                }
                if let Some(now) = out.spring_state.take() {
                    self.springs.insert(e.index, now);
                }
                if jobs[idx].0.needs_sockets {
                    self.lod_cache.insert(e.index, (e.generation, out.is_world, out.transforms.clone(), out.weights.clone()));
                }
                poses_out.push((e, std::mem::take(&mut out.transforms), std::mem::take(&mut out.weights), out.is_world));
            } else if let Some((gen, is_w, trs, wts)) = self.lod_cache.get(&e.index) {
                if *gen == e.generation {
                    poses_out.push((e, trs.clone(), wts.clone(), *is_w));
                }
            } else {
                poses_out.push((e, Vec::new(), Vec::new(), true));
            }
        }
        self.library.set_poses(poses_out.into_iter(), follows);
        posed
    }
}

#[cfg(test)]
#[path = "animation_tests.rs"]
mod motion_tests;
