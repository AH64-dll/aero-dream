use crate::abi::{Bytes, Call, Host, RayAsk, RayHit, Spot, TableView};
use crate::Place;
use crate::Component;
use aero_math::{Rng, Vec3};
use aero_world::{Entity, Event, Text};
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::ptr::null;
use std::sync::atomic::Ordering;

enum Later {
    Add { to: Entity, table: u32, words: Vec<u32> },
    Remove { from: Entity, table: u32 },
    Despawn(Entity),
}

/// The world, as a script sees it during one system.
pub struct Game<'a> {
    call: &'a Call,
    host: &'a Host,
    later: RefCell<Vec<Later>>,
    rng: Cell<Rng>,
}

/// One component of one entity. Reads and writes go straight to the world.
///
/// The same one may be held several times, and each reads what another wrote last. One thing to avoid: giving one
/// function both a `&` and a `&mut` to the same component, because it may then read the number from before the write.
pub struct Mut<'a, T> {
    at: *mut T,
    _world: PhantomData<&'a T>,
}

impl<T> Deref for Mut<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // Sound because tables don't move during a system, and references made here are short.
        unsafe { &*self.at }
    }
}

impl<T> DerefMut for Mut<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.at }
    }
}

/// A view with its type.
#[derive(Clone, Copy)]
struct Rows<T> {
    view: TableView,
    kind: PhantomData<T>,
}

impl<T: Component> Rows<T> {
    fn row(&self, entity: u32) -> Option<usize> {
        if entity >= self.view.rows_len {
            return None;
        }
        let row = unsafe { *self.view.rows.add(entity as usize) };
        if row < self.view.len { Some(row as usize) } else { None }
    }
    fn at<'a>(&self, row: usize) -> Mut<'a, T> {
        // Sound because `row` is below `len`, and `table` checked that a row is one `T`.
        Mut { at: unsafe { self.view.words.add(row * self.view.stride as usize) as *mut T }, _world: PhantomData }
    }
    fn entity(&self, row: usize) -> u32 {
        unsafe { *self.view.entities.add(row) }
    }
}

macro_rules! each {
    ($method:ident $iterator:ident $($letter:ident $part:tt)*) => {
        /// Goes over the entities that have all of these.
        pub struct $iterator<'a, First, $($letter),*> {
            game: &'a Game<'a>,
            first: Rows<First>,
            /// Empty for `each`.
            #[allow(dead_code)]
            others: ($(Rows<$letter>,)*),
            next: usize,
        }

        impl<'a, First: Component, $($letter: Component),*> Iterator for $iterator<'a, First, $($letter),*> {
            type Item = (Entity, Mut<'a, First>, $(Mut<'a, $letter>),*);

            fn next(&mut self) -> Option<Self::Item> {
                while self.next < self.first.view.len as usize {
                    let row = self.next;
                    self.next += 1;
                    let index = self.first.entity(row);
                    $(
                        #[allow(non_snake_case)]
                        let Some($letter) = self.others.$part.row(index) else { continue };
                    )*
                    let entity = Entity { index, generation: (self.game.host.generation)(self.game.host.user, index) };
                    return Some((entity, self.first.at(row), $(self.others.$part.at($letter)),*));
                }
                None
            }
        }

        impl<'a> Game<'a> {
            /// Every entity that has all of these components. Name the rarest first.
            pub fn $method<First: Component, $($letter: Component),*>(&'a self) -> $iterator<'a, First, $($letter),*> {
                $iterator { game: self, first: self.table::<First>(), others: ($(self.table::<$letter>(),)*), next: 0 }
            }
        }
    };
}

each!(each Each);
each!(each1 Each1);
each!(each2 Each2 B 0);
each!(each3 Each3 B 0 C 1);
each!(each4 Each4 B 0 C 1 D 2);
each!(each5 Each5 B 0 C 1 D 2 E 3);
each!(each6 Each6 B 0 C 1 D 2 E 3 F 4);

/// A new entity, to give components to.
pub struct Spawned<'a> {
    game: &'a Game<'a>,
    entity: Entity,
}

impl Spawned<'_> {
    pub fn with<T: Component>(self, component: T) -> Self {
        self.game.add(self.entity, component);
        self
    }
    pub fn id(&self) -> Entity {
        self.entity
    }
}

fn words_of<T: Component>(component: &T) -> Vec<u32> {
    let count = std::mem::size_of::<T>() / 4;
    // Sound because every field of a component is made of whole 4-byte words with no gaps.
    unsafe { std::slice::from_raw_parts(component as *const T as *const u32, count) }.to_vec()
}

impl<'a> Game<'a> {
    /// # Safety
    /// `call` comes from a host of this version.
    #[doc(hidden)]
    pub unsafe fn new(call: &'a Call) -> Self {
        let seed = Rng::new((call.seed as u64) << 32 | call.system as u64);
        Self { call, host: unsafe { &*call.host }, later: RefCell::new(Vec::new()), rng: Cell::new(seed) }
    }

    /// Like each2 when no entity handle is needed. Skip the host generation callback.
    /// Join through the second table's row index, including for differently ordered tables.
    pub fn pairs<A: Component, B: Component>(&'a self) -> impl Iterator<Item = (Mut<'a, A>, Mut<'a, B>)> + 'a {
        let first = self.table::<A>();
        let second = self.table::<B>();
        assert_ne!(self.number::<A>(), self.number::<B>(), "pairs requires distinct tables");
        (0..first.view.len as usize).filter_map(move |i| {
            let j = second.row(first.entity(i))?;
            Some((first.at(i), second.at(j)))
        })
    }

    fn number<T: Component>(&self) -> u32 {
        match T::slot().load(Ordering::Relaxed) {
            0 => panic!("{} is missing from the list of components in script!", T::NAME),
            n => n - 1,
        }
    }

    fn table<T: Component>(&self) -> Rows<T> {
        let mut view =
            TableView { words: std::ptr::null_mut(), entities: null(), rows: null(), stride: 0, len: 0, rows_len: 0 };
        (self.host.table)(self.host.user, self.number::<T>(), &mut view);
        assert!(view.stride as usize * 4 == std::mem::size_of::<T>(), "{} has another shape in the engine", T::NAME);
        Rows { view, kind: PhantomData }
    }

    // Time and chance

    /// Seconds in a tick.
    pub fn dt(&self) -> f32 {
        self.call.dt
    }
    pub fn tick(&self) -> u64 {
        self.call.tick
    }
    /// Seconds since the game began.
    pub fn time(&self) -> f32 {
        (self.call.tick as f64 * self.call.dt as f64) as f32
    }
    /// True once every so many seconds.
    pub fn every(&self, seconds: f32) -> bool {
        let ticks = (seconds / self.call.dt).round().max(1.0) as u64;
        self.call.tick % ticks == 0
    }
    /// Random, but the same in a replay.
    pub fn random(&self, least: f32, most: f32) -> f32 {
        let mut rng = self.rng.get();
        let out = rng.range(least, most);
        self.rng.set(rng);
        out
    }
    pub fn chance(&self, part: f32) -> bool {
        self.random(0.0, 1.0) < part
    }

    // Entities

    pub fn find(&self, name: &str) -> Option<Entity> {
        let e = (self.host.find)(self.host.user, Bytes::of(name.as_bytes()));
        if e.is_none() { None } else { Some(e) }
    }
    pub fn is_alive(&self, e: Entity) -> bool {
        !e.is_none() && (self.host.generation)(self.host.user, e.index) == e.generation
    }
    /// The entity exists at once. Its components come when this system ends.
    pub fn spawn(&'a self, name: &str) -> Spawned<'a> {
        Spawned { game: self, entity: (self.host.spawn)(self.host.user, Bytes::of(name.as_bytes())) }
    }
    pub fn despawn(&self, e: Entity) {
        self.later.borrow_mut().push(Later::Despawn(e));
    }

    // Components

    pub fn has<T: Component>(&self, e: Entity) -> bool {
        self.get::<T>(e).is_some()
    }
    /// To read or to change in place.
    pub fn get<T: Component>(&self, e: Entity) -> Option<Mut<'a, T>> {
        if !self.is_alive(e) {
            return None;
        }
        let table = self.table::<T>();
        table.row(e.index).map(|row| table.at(row))
    }
    /// The only one of its kind, or the first.
    pub fn one<T: Component>(&self) -> Option<Mut<'a, T>> {
        let table = self.table::<T>();
        if table.view.len == 0 { None } else { Some(table.at(0)) }
    }
    /// The entity that has the first one.
    pub fn holder<T: Component>(&self) -> Option<Entity> {
        let table = self.table::<T>();
        if table.view.len == 0 {
            return None;
        }
        let index = table.entity(0);
        Some(Entity { index, generation: (self.host.generation)(self.host.user, index) })
    }
    pub fn count<T: Component>(&self) -> usize {
        self.table::<T>().view.len as usize
    }
    /// When this system ends. Replaces one that is there.
    pub fn add<T: Component>(&self, to: Entity, component: T) {
        let later = Later::Add { to, table: self.number::<T>(), words: words_of(&component) };
        self.later.borrow_mut().push(later);
    }
    /// When this system ends.
    pub fn remove<T: Component>(&self, from: Entity) {
        self.later.borrow_mut().push(Later::Remove { from, table: self.number::<T>() });
    }

    // Events, words and questions

    /// Others see it in the next tick.
    pub fn send(&self, kind: &str, source: Entity, target: Entity, value: f32, at: Vec3) {
        let event = Event { kind: self.text(kind), source, target, value, at };
        (self.host.send)(self.host.user, &event);
    }
    /// All that was sent in the last tick.
    pub fn events(&self) -> Vec<Event> {
        let mut at: *const Event = null();
        let count = (self.host.events)(self.host.user, &mut at);
        if count == 0 {
            return Vec::new();
        }
        unsafe { std::slice::from_raw_parts(at, count) }.to_vec()
    }
    /// Those of one kind.
    pub fn heard(&self, kind: &str) -> Vec<Event> {
        let kind = self.text(kind);
        self.events().into_iter().filter(|e| e.kind == kind).collect()
    }
    pub fn text(&self, text: &str) -> Text {
        Text((self.host.put_text)(self.host.user, Bytes::of(text.as_bytes())))
    }
    pub fn read(&self, text: Text) -> String {
        let mut bytes = Bytes { at: null(), len: 0 };
        (self.host.get_text)(self.host.user, text.0, &mut bytes);
        String::from_utf8_lossy(unsafe { bytes.get() }).to_string()
    }
    /// For whoever is developing. Players never see it.
    pub fn log(&self, line: &str) {
        (self.host.log)(self.host.user, Bytes::of(line.as_bytes()));
    }
    /// The first solid thing along a line. `ignore` is usually the one who asks.
    pub fn ray(&self, from: Vec3, direction: Vec3, reach: f32, ignore: Entity) -> Option<RayHit> {
        let ask = RayAsk { from, direction: direction.normalize(), reach, ignore };
        let mut hit = RayHit::default();
        if (self.host.ray)(self.host.user, &ask, &mut hit) { Some(hit) } else { None }
    }
    /// Where something is in the world: with all its parents, and with the joint that it or one of them hangs on.
    /// `get::<Place>` tells it as seen from the parent.
    pub fn placed(&self, e: Entity) -> Option<Place> {
        self.spot(e, "")
    }
    /// Where a joint of a figure is in the world, such as `hand_r` or `head`, as the last tick left it. What is there
    /// moves on by up to one more tick before it is seen. `None` if the figure has no such joint, or no pose yet.
    pub fn joint(&self, figure: Entity, name: &str) -> Option<Place> {
        if name.is_empty() { None } else { self.spot(figure, name) }
    }
    fn spot(&self, e: Entity, joint: &str) -> Option<Place> {
        let mut at = Spot::default();
        let is_there = (self.host.placed)(self.host.user, e, Bytes::of(joint.as_bytes()), &mut at);
        is_there.then(|| Place { position: at.position, rotation: at.rotation, scale: at.scale, ..Place::default() })
    }

    #[doc(hidden)]
    pub fn finish(self) {
        let (host, user) = (self.host, self.host.user);
        for later in self.later.borrow().iter() {
            match later {
                Later::Add { to, table, words } => (host.add)(user, *to, *table, words.as_ptr()),
                Later::Remove { from, table } => (host.remove)(user, *from, *table),
                Later::Despawn(e) => (host.despawn)(user, *e),
            }
        }
    }
}
