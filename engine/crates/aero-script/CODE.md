Game code is one file, FOLDER/code/lib.rs. `code` builds it and swaps it in while the game runs. All state lives in
components, so nothing is lost. If it panics, the game goes back to the tick before and keeps the old code.

use aero_script::*;                          // also Vec2 Vec3 Quat, sin cos, Text, Entity
component! { /// What it is, for help.
  pub struct Coin("coin") { /// Radians per second.
    speed: f32 = 2.0, 0.0..=20.0;            // type = default, range. f32 i32 u32 Vec2 Vec3 Vec4 Quat Text Entity
    taken: u32 = 0; } }
fn turn(g: &Game) { for (e, coin, mut place) in g.each2::<Coin, Place>() { place.rotation = place.rotation.integrate(Vec3::Y * coin.speed, g.dt()); } }
script! { components: [Coin], systems: [turn] }   // systems run in this order, 60 times a second

each1..each6::<A, B>() gives (entity, a, b). `mut b` to change it. Changes show at once
pairs::<A, B>() gives (a, b) of each entity
get::<A>(e) one::<A>() holder::<A>() has::<A>(e) count::<A>() find("name") is_alive(e)
spawn("name").with(Place { position, ..Default::default() }).with(Coin::default()).id()
add(e, A {..}) remove::<A>(e) despawn(e)      when the system ends
dt() time() tick() every(0.5) random(0.0, 1.0) chance(0.1)      same in every replay: never use a clock
text("words") -> Text, read(text) -> String, log("for the developer")
placed(e) -> Option<Place> in the world, with all its parents. get::<Place> is as seen from the parent
joint(figure, "hand_r") -> Option<Place> in the world, as the last tick left it
ray(from, direction, metres, ignore) -> Option<RayHit { entity, point, normal, distance }>
send("kind", source, target, value, at), heard("kind") -> events of the last tick, with the same fields; events() -> all kinds
  engine kinds: hit (value: speed), enter, leave (source: the sensor, target: who), shatter, crumble, splash, joint_break, sees, loses, hears, arrived, stuck
Controls on the player: walk (right, forward), look (radians), holds(Controls::SPRINT), presses(Controls::JUMP | ATTACK | USE ..)
Component names in code: place -> Place, walker -> Walker. Their fields: help COMPONENT
