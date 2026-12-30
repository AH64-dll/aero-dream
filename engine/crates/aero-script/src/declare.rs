//! Turns a struct into a component, and functions into systems.
use aero_world::{Entity, Kind, Schema, Text, Value};
use aero_math::{Quat, Vec2, Vec3, Vec4};
use std::sync::atomic::AtomicU32;

/// Made by `component!`. A row of the table is exactly one of these.
///
/// # Safety
/// The struct is `repr(C)`, and its fields are those of the schema in the same order.
pub unsafe trait Component: Copy + 'static {
    const NAME: &'static str;
    fn schema() -> Schema;
    /// The host's table, plus one. 0 if it isn't known yet.
    fn slot() -> &'static AtomicU32;
    fn start() -> Self;
}

/// Every row of a component's table, for engine systems. Empty if the table has other fields.
pub fn rows<T: Component>(world: &aero_world::World) -> (&[u32], &[T]) {
    let Ok(table) = world.table(T::NAME) else { return (&[], &[]) };
    if table.is_empty() || table.stride() * 4 != std::mem::size_of::<T>() {
        return (&[], &[]);
    }
    // Sound because `T` has exactly the table's fields, all of whole words, in the same order.
    let rows = unsafe { std::slice::from_raw_parts(table.words().as_ptr() as *const T, table.len()) };
    (table.entities(), rows)
}

/// The same rows, to be changed. Their entities are those that `rows` gives, in the same order. Everybody who
/// watches the table believes afterwards that it has changed, so look first whether there is something to change.
pub fn rows_mut<T: Component>(world: &mut aero_world::World) -> &mut [T] {
    let Ok(number) = world.table_number(T::NAME) else { return &mut [] };
    let table = &mut world.tables_mut()[number];
    if table.is_empty() || table.stride() * 4 != std::mem::size_of::<T>() {
        return &mut [];
    }
    let count = table.len();
    // Sound for the same reason as in `rows`, and any words are a valid `T`.
    unsafe { std::slice::from_raw_parts_mut(table.words_mut().as_mut_ptr() as *mut T, count) }
}

/// One entity's component, by the entity's index.
pub fn row_of<T: Component>(world: &aero_world::World, index: u32) -> Option<&T> {
    let row = world.table(T::NAME).ok()?.row_of(index)?;
    rows::<T>(world).1.get(row)
}

/// Where something is in the world, with all its parents. A `Place` by itself is in the space of its parent.
pub fn placed(world: &aero_world::World, index: u32) -> Option<crate::Place> {
    let mut at = *row_of::<crate::Place>(world, index)?;
    // Nobody nests deeper, but somebody may make a ring.
    for _ in 0..32 {
        let Some(up) = Some(at.parent).filter(|p| world.is_alive(*p)).and_then(|p| row_of::<crate::Place>(world, p.index)) else { break };
        if let Some(joint) = joint_of(world, &at) {
            at.position = joint.point(at.position);
            at.rotation = joint.rotation * at.rotation;
            at.scale = joint.scale * at.scale;
        }
        at.position = up.position + up.rotation * (up.scale * at.position);
        at.rotation = up.rotation * at.rotation;
        at.scale = up.scale * at.scale;
        (at.parent, at.joint) = (up.parent, up.joint);
    }
    Some(at)
}

/// Where the joint is that a place hangs on, seen from its parent. `None` without one, or before its first pose.
fn joint_of(world: &aero_world::World, place: &crate::Place) -> Option<aero_math::Affine> {
    if place.joint.0 == 0 { None } else { world.joints.of(place.parent, world.texts.get(place.joint)) }
}

/// The same as `placed` for a place that isn't in the world like this yet, or for whoever goes on calculating.
pub fn in_world(world: &aero_world::World, place: &crate::Place) -> aero_math::Affine {
    let mut at = place.affine();
    let mut below = place;
    // The limit is for parents that go in a circle.
    for _ in 0..64 {
        if below.parent.is_none() || !world.is_alive(below.parent) {
            break;
        }
        let Some(above) = row_of::<crate::Place>(world, below.parent.index) else { break };
        if let Some(joint) = joint_of(world, below) {
            at = joint.child(&at);
        }
        at = above.affine().child(&at);
        below = above;
    }
    at
}

/// Whether it or something that it belongs to hangs on a joint, so that it moves although no `place` does.
pub fn hangs_on_joint(world: &aero_world::World, place: &crate::Place) -> bool {
    let mut below = place;
    for _ in 0..64 {
        if below.joint.0 != 0 && world.joints.has(below.parent) {
            return true;
        }
        let Some(above) = Some(below.parent).filter(|p| world.is_alive(*p)).and_then(|p| row_of::<crate::Place>(world, p.index)) else { return false };
        below = above;
    }
    false
}

/// Types that a component's field can have.
pub trait IsField: Copy {
    const KIND: Kind;
    fn value(self) -> Value;
}

macro_rules! fields {
    ($($type:ty => $kind:ident;)*) => {
        $(impl IsField for $type {
            const KIND: Kind = Kind::$kind;
            fn value(self) -> Value {
                Value::$kind(self)
            }
        })*
    };
}

fields! {
    i32 => I32;
    u32 => U32;
    f32 => F32;
    Vec2 => Vec2;
    Vec3 => Vec3;
    Vec4 => Vec4;
    Quat => Quat;
    Entity => Entity;
    Text => Text;
}

/// Declares components.
///
/// `NAME: TYPE = DEFAULT, LEAST..=MOST;` for each field, where the range is optional. Types are `f32 i32 u32
/// Vec2 Vec3 Vec4 Quat Entity Text`. For yes or no, use a `u32` with the range `0.0..=1.0`. Doc comments become
/// the help that agents see.
#[macro_export]
macro_rules! component {
    ($(
        $(#[doc = $help:literal])*
        pub struct $type:ident($name:literal) {
            $(
                $(#[doc = $field_help:literal])*
                $field:ident: $kind:ty = $default:expr $(, $least:literal..=$most:literal)?;
            )*
        }
    )*) => {
        $(
            $(#[doc = $help])*
            #[repr(C)]
            #[derive(Clone, Copy, PartialEq, Debug)]
            pub struct $type {
                $($(#[doc = $field_help])* pub $field: $kind,)*
            }

            // Never true. See `parts::Shared`.
            impl<'never> Unpin for $type where $crate::parts::Shared<'never>: Unpin {}

            impl Default for $type {
                fn default() -> Self {
                    Self { $($field: $default,)* }
                }
            }

            unsafe impl $crate::Component for $type {
                const NAME: &'static str = $name;

                fn schema() -> $crate::Schema {
                    let start = <$type as Default>::default();
                    let _ = start;
                    let fields = vec![$(
                        $crate::Field::new(stringify!($field).trim_start_matches("r#"), <$kind as $crate::IsField>::KIND)
                            .default(<$kind as $crate::IsField>::value(start.$field))
                            $(.range($least, $most))?
                            .help(concat!($($field_help,)* "").trim()),
                    )*];
                    match $crate::Schema::new($name, fields) {
                        Ok(schema) => schema.help(concat!($($help,)* "").trim()),
                        Err(why) => panic!("{}", why),
                    }
                }

                fn slot() -> &'static $crate::parts::AtomicU32 {
                    static SLOT: $crate::parts::AtomicU32 = $crate::parts::AtomicU32::new(0);
                    &SLOT
                }

                fn start() -> Self {
                    Self::default()
                }
            }
        )*
    };
}

/// Makes a crate a script module. `systems` run once per tick, in this order.
///
/// `components` lists the crate's own ones. Those of the engine are always there.
/// It defines `describe` and `run`, and exports them to C if the crate's feature `module` is on.
#[macro_export]
macro_rules! script {
    (components: [$($component:ty),* $(,)?], systems: [$($system:ident),* $(,)?]) => {
        /// The components, as bytes for `World::load_schemas`.
        pub fn describe() -> Vec<u8> {
            let all = $crate::parts::needed(vec![$($crate::parts::Needed::of::<$component>(),)*]);
            let all: Vec<$crate::Schema> = all.iter().map(|n| (n.schema)()).collect();
            $crate::parts::World::save_schemas(&all)
        }

        /// The systems' names, separated by spaces.
        pub const SYSTEMS: &str = concat!($(stringify!($system), " ",)*);

        /// Runs one system.
        ///
        /// # Safety
        /// `call` is what this module was described to need.
        pub unsafe extern "C" fn run(call: *const $crate::abi::Call) {
            let call = unsafe { &*call };
            static NEEDED: std::sync::OnceLock<Vec<$crate::parts::Needed>> = std::sync::OnceLock::new();
            let all = NEEDED.get_or_init(|| $crate::parts::needed(vec![$($crate::parts::Needed::of::<$component>(),)*]));
            for (i, needed) in all.iter().enumerate().take(call.table_count as usize) {
                let table = unsafe { *call.tables.add(i) };
                (needed.slot)().store(table + 1, $crate::parts::Ordering::Relaxed);
            }
            let game = unsafe { $crate::Game::new(call) };
            let all: &[fn(&$crate::Game)] = &[$($system as fn(&$crate::Game),)*];
            if let Some(system) = all.get(call.system as usize) {
                system(&game);
            }
            game.finish();
        }

        #[cfg(feature = "module")]
        mod exports {
            #[cfg(feature = "rattle")]
            #[global_allocator]
            static HEAP: std::alloc::Heap = std::alloc::Heap;

            /// 0 gives the version, 1 the length of the description, 2 of the names. `copy` fills them in.
            #[unsafe(no_mangle)]
            pub extern "C" fn aero_module_size(what: u32) -> usize {
                match what {
                    0 => $crate::abi::VERSION as usize,
                    1 => super::describe().len(),
                    _ => super::SYSTEMS.len(),
                }
            }

            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn aero_module_copy(what: u32, to: *mut u8, size: usize) {
                let bytes = if what == 1 { super::describe() } else { super::SYSTEMS.as_bytes().to_vec() };
                unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len().min(size)) };
            }

            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn aero_module_run(call: *const $crate::abi::Call) {
                unsafe { super::run(call) }
            }
        }
    };
}

#[cfg(test)]
mod placed_tests {
    use super::placed;
    use aero_math::{Quat, Vec3, PI};
    use aero_world::{Value, World};

    #[test]
    fn all_parents_count_and_a_ring_ends() {
        let mut world = World::new();
        crate::engine_schemas().into_iter().for_each(|s| assert!(world.define(s).is_ok()));
        let table = world.table_number("place").unwrap();
        let mut add = |at: Vec3, turn: Quat, size: f32| {
            let e = world.spawn(None);
            world.add(e, table).unwrap();
            for (field, value) in [("position", Value::Vec3(at)), ("rotation", Value::Quat(turn)), ("scale", Value::Vec3(Vec3::splat(size)))] {
                world.set(e, "place", field, &value).unwrap();
            }
            e
        };
        let ship = add(Vec3::new(100.0, 0.0, 0.0), Quat::from_axis_angle(Vec3::Y, PI * 0.5), 2.0);
        let mast = add(Vec3::new(0.0, 0.0, -3.0), Quat::IDENTITY, 1.0);
        let flag = add(Vec3::Y, Quat::IDENTITY, 1.0);
        world.set(mast, "place", "parent", &Value::Entity(ship)).unwrap();
        world.set(flag, "place", "parent", &Value::Entity(mast)).unwrap();
        let at = placed(&world, flag.index).unwrap();
        assert!((at.position - Vec3::new(94.0, 2.0, 0.0)).length() < 1e-4 && (at.scale.x - 2.0).abs() < 1e-6, "{at:?}");
        world.set(ship, "place", "parent", &Value::Entity(flag)).unwrap();
        assert!(placed(&world, flag.index).is_some());
    }
}
