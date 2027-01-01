use crate::{Module, Result};
use aero_math::Affine;
use aero_script::abi::{Bytes, Call, Host, RayAsk, RayHit, Spot, TableView};
use aero_world::{Entity, Event, Schema, Text, World};
use std::ffi::c_void;
use std::time::Instant;

struct Loaded {
    module: Module,
    /// The world's table for each of the module's components.
    tables: Vec<u32>,
    /// Smoothed microseconds per tick of each system.
    cost: Vec<f32>,
}

/// All script modules of a game, in the order in which they run.
#[derive(Default)]
pub struct Scripts {
    loaded: Vec<Loaded>,
}

/// What a tick is given.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    pub dt: f32,
    /// Chosen once per game. Together with the tick it decides all random numbers.
    pub seed: u32,
}

/// What scripts can reach besides the world.
pub struct Side<'a> {
    pub ray: &'a dyn Fn(&RayAsk) -> Option<RayHit>,
    /// Where a joint is, seen from its figure, for those that only the renderer moves. The world knows all others.
    pub joint: &'a dyn Fn(&World, Entity, &str) -> Option<Affine>,
    /// Lines from `log`, for the developer.
    pub log: &'a mut Vec<String>,
}

/// What a swap changed, for the developer to read.
#[derive(Debug, PartialEq, Default)]
pub struct Swap {
    pub is_new: bool,
    /// Components whose fields are different now.
    pub changed: Vec<String>,
}

impl Scripts {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a module, or swaps the one of the same name. Values of components stay where field names match.
    /// If it fails, nothing has changed.
    pub fn put(&mut self, world: &mut World, module: Module) -> Result<Swap> {
        let mut done = self.put_batch(world, vec![module])?;
        Ok(done.pop().map_or_else(Swap::default, |(_, swap)| swap))
    }

    /// Adds or swaps several modules together, so a shared component whose fields changed can move cleanly
    /// without leaving another module reading the old layout. If any check fails, nothing has changed.
    pub fn put_batch(&mut self, world: &mut World, modules: Vec<Module>) -> Result<Vec<(String, Swap)>> {
        if modules.is_empty() {
            return Ok(Vec::new());
        }
        let incoming: Vec<&str> = modules.iter().map(|m| m.name.as_str()).collect();
        for (i, module) in modules.iter().enumerate() {
            if incoming[..i].contains(&module.name.as_str()) {
                return Err(format!("'{}' was given twice in one swap", module.name));
            }
        }
        // Check all schemas against the engine, untouched loaded modules, and each other before mutating anything.
        for (i, module) in modules.iter().enumerate() {
            for schema in &module.schemas {
                self.may_define_except(world, &module.name, schema, &incoming)?;
                for other in &modules[..i] {
                    if let Some(prev) = other.schemas.iter().find(|s| s.name == schema.name) {
                        if !prev.same_layout(schema) {
                            return Err(format!(
                                "{} has other fields for '{}' than {}. Rebuild both",
                                module.name, schema.name, other.name
                            ));
                        }
                    }
                }
            }
        }
        let mut swaps = Vec::with_capacity(modules.len());
        let mut defined: Vec<String> = Vec::new();
        for module in modules {
            let slot = self.loaded.iter().position(|l| l.module.name == module.name);
            let mut swap = Swap { is_new: slot.is_none(), changed: Vec::new() };
            let mut tables = Vec::new();
            for schema in &module.schemas {
                if !defined.contains(&schema.name)
                    && world.table(&schema.name).is_ok_and(|t| !t.schema().same_layout(schema))
                {
                    swap.changed.push(schema.name.clone());
                }
                if !defined.contains(&schema.name) {
                    defined.push(schema.name.clone());
                }
                tables.push(world.define(schema.clone())? as u32);
            }
            let name = module.name.clone();
            let cost = vec![0.0; module.systems.len()];
            let loaded = Loaded { module, tables, cost };
            match slot {
                Some(i) => self.loaded[i] = loaded,
                None => self.loaded.push(loaded),
            }
            swaps.push((name, swap));
        }
        Ok(swaps)
    }

    /// The engine and other modules read their components with fields that were fixed when they were compiled.
    /// Changing such a component under them would make them read nonsense.
    fn may_define_except(&self, world: &World, name: &str, schema: &Schema, replacing: &[&str]) -> Result<()> {
        let Ok(table) = world.table(&schema.name) else { return Ok(()) };
        if table.schema().same_layout(schema) {
            return Ok(());
        }
        let what = &schema.name;
        if aero_script::engine_schemas().iter().any(|s| s.name == *what) {
            return Err(format!("{name} has other fields for '{what}' than the engine. Rebuild it, or rename it"));
        }
        let has = |l: &&Loaded| !replacing.contains(&l.module.name.as_str()) && l.module.components().any(|c| c == *what);
        match self.loaded.iter().find(has) {
            Some(l) => Err(format!("{name} has other fields for '{what}' than {}. Rebuild both", l.module.name)),
            None => Ok(()),
        }
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.loaded.len();
        self.loaded.retain(|l| l.module.name != name);
        self.loaded.len() != before
    }

    /// The code that runs now, for a trial or to go back to it.
    pub fn modules(&self) -> Vec<Module> {
        self.loaded.iter().map(|l| l.module.clone()).collect()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.loaded.iter().map(|l| l.module.name.as_str())
    }

    /// Microseconds that each system takes, as `module.system`.
    pub fn costs(&self) -> impl Iterator<Item = (String, f32)> + '_ {
        self.loaded.iter().flat_map(|l| {
            l.module.systems.iter().zip(&l.cost).map(|(s, c)| (format!("{}.{s}", l.module.name), *c))
        })
    }

    /// Finds the tables again, after another world was loaded.
    pub fn attach(&mut self, world: &mut World) -> Result<()> {
        for l in &mut self.loaded {
            for (table, schema) in l.tables.iter_mut().zip(&l.module.schemas) {
                *table = world.define(schema.clone())? as u32;
            }
        }
        Ok(())
    }

    /// Runs every system once. The caller ends the tick, since the engine's own systems belong to it too.
    pub fn run(&mut self, world: &mut World, clock: Clock, side: &mut Side) {
        let tick = world.tick;
        let seed = clock.seed ^ (tick as u32).wrapping_mul(0x9e37_79b9) ^ (tick >> 32) as u32;
        let mut inner = Inner { world, side };
        let host = inner.host();
        for (number, l) in self.loaded.iter_mut().enumerate() {
            for (system, cost) in l.cost.iter_mut().enumerate() {
                let call = Call {
                    host: &host,
                    tables: l.tables.as_ptr(),
                    table_count: l.tables.len() as u32,
                    system: system as u32,
                    tick,
                    dt: clock.dt,
                    seed: seed.wrapping_add((number as u32).wrapping_mul(0x85eb_ca6b)),
                };
                let started = Instant::now();
                // Sound because the module was described to need exactly these tables.
                unsafe { (l.module.run)(&call) };
                let time = started.elapsed().as_secs_f32() * 1e6;
                *cost = if *cost == 0.0 { time } else { *cost * 0.95 + time * 0.05 };
            }
        }
    }
}

/// What the pointer behind `Host::user` points to.
struct Inner<'w, 's, 'a> {
    world: &'w mut World,
    side: &'s mut Side<'a>,
}

/// Sound because each function below is only called while `Scripts::run` holds the `Inner`, on the same thread.
unsafe fn inner<'x>(user: *mut c_void) -> &'x mut Inner<'x, 'x, 'x> {
    unsafe { &mut *(user as *mut Inner) }
}

impl Inner<'_, '_, '_> {
    fn host(&mut self) -> Host {
        Host {
            user: self as *mut Self as *mut c_void,
            table,
            generation,
            spawn,
            despawn,
            add,
            remove,
            find,
            put_text,
            get_text,
            send,
            events,
            log,
            ray,
            placed,
        }
    }
}

fn words(bytes: Bytes) -> String {
    String::from_utf8_lossy(unsafe { bytes.get() }).to_string()
}

extern "C" fn table(user: *mut c_void, number: u32, out: *mut TableView) {
    let world = unsafe { &mut inner(user).world };
    let Some(table) = world.tables_mut().get_mut(number as usize) else { return };
    let (stride, len) = (table.stride() as u32, table.len() as u32);
    let at = table.words_mut().as_mut_ptr();
    let (entities, rows) = (table.entities(), table.row_numbers());
    let view = TableView {
        words: at,
        entities: entities.as_ptr(),
        rows: rows.as_ptr(),
        stride,
        len,
        rows_len: rows.len() as u32,
    };
    unsafe { out.write(view) };
}

extern "C" fn generation(user: *mut c_void, index: u32) -> u32 {
    unsafe { inner(user) }.world.entity(index).map_or(0, |e| e.generation)
}

extern "C" fn spawn(user: *mut c_void, name: Bytes) -> Entity {
    let name = words(name);
    unsafe { inner(user) }.world.spawn(if name.is_empty() { None } else { Some(&name) })
}

extern "C" fn despawn(user: *mut c_void, e: Entity) {
    unsafe { inner(user) }.world.despawn(e);
}

extern "C" fn add(user: *mut c_void, e: Entity, number: u32, row: *const u32) {
    let world = unsafe { &mut inner(user).world };
    // It fails if another system has despawned the entity meanwhile, which is no mistake.
    if world.add(e, number as usize).is_err() {
        return;
    }
    let table = &mut world.tables_mut()[number as usize];
    let (Some(at), stride) = (table.row_of(e.index), table.stride()) else { return };
    let row = unsafe { std::slice::from_raw_parts(row, stride) };
    table.words_mut()[at * stride..(at + 1) * stride].copy_from_slice(row);
}

extern "C" fn remove(user: *mut c_void, e: Entity, number: u32) {
    unsafe { inner(user) }.world.remove(e, number as usize);
}

extern "C" fn find(user: *mut c_void, name: Bytes) -> Entity {
    let world = unsafe { &inner(user).world };
    let name = String::from_utf8_lossy(unsafe { name.get() });
    // Not `World::find`, which searches for the closest name to put into its error.
    world.names().get(name.as_ref()).copied().unwrap_or(Entity::NONE)
}

extern "C" fn put_text(user: *mut c_void, text: Bytes) -> u32 {
    unsafe { inner(user) }.world.texts.put(&words(text)).0
}

extern "C" fn get_text(user: *mut c_void, text: u32, out: *mut Bytes) {
    let world = unsafe { &inner(user).world };
    unsafe { out.write(Bytes::of(world.texts.get(Text(text)).as_bytes())) };
}

extern "C" fn send(user: *mut c_void, event: *const Event) {
    let event = unsafe { *event };
    unsafe { inner(user) }.world.events.send(event);
}

extern "C" fn events(user: *mut c_void, out: *mut *const Event) -> usize {
    let last = unsafe { inner(user) }.world.events.last();
    unsafe { out.write(last.as_ptr()) };
    last.len()
}

/// A script that logs in every tick mustn't use up all memory. Above that the older half goes.
const MOST_LINES: usize = 4000;

extern "C" fn log(user: *mut c_void, line: Bytes) {
    let log = &mut unsafe { inner(user) }.side.log;
    if log.len() >= MOST_LINES {
        log.drain(..MOST_LINES / 2);
    }
    log.push(words(line));
}

extern "C" fn ray(user: *mut c_void, ask: *const RayAsk, out: *mut RayHit) -> bool {
    let ask = unsafe { *ask };
    match (unsafe { inner(user) }.side.ray)(&ask) {
        Some(hit) => {
            unsafe { out.write(hit) };
            true
        }
        None => false,
    }
}

extern "C" fn placed(user: *mut c_void, e: Entity, joint: Bytes, out: *mut Spot) -> bool {
    let inner = unsafe { inner(user) };
    let world = &*inner.world;
    if !world.is_alive(e) {
        return false;
    }
    let name = String::from_utf8_lossy(unsafe { joint.get() });
    let Some(place) = aero_script::row_of::<aero_script::Place>(world, e.index) else { return false };
    let mut at = aero_script::in_world(world, place);
    if !name.is_empty() {
        let Some(joint) = world.joints.of(e, &name).or_else(|| (inner.side.joint)(world, e, &name)) else { return false };
        at = at.child(&joint);
    }
    unsafe { out.write(Spot { position: at.position, rotation: at.rotation, scale: at.scale }) };
    true
}
