//! A script module for `script-check`: built as a shared object in a good version and several broken ones.
use aero_script::*;

component! {
    /// Moves in a straight line and turns.
    pub struct Mover("mover") {
        speed: Vec3 = Vec3::X;
        turn: f32 = 1.0;
    }
}

const PACE: f32 = if cfg!(feature = "fast") { 2.0 } else { 1.0 };

fn go(g: &Game) {
    let (dt, limit) = (g.dt() * PACE, 100.0);
    for (_, mut mover, mut place) in g.each2::<Mover, Place>() {
        let at = place.position + mover.speed * dt;
        if at.length_squared() > limit * limit {
            mover.speed = -mover.speed;
        }
        place.position = at;
        place.rotation = place.rotation.integrate(Vec3::Y * mover.turn, dt);
    }
}

fn trouble(g: &Game) {
    if g.tick() % 8 != 5 {
        return;
    }
    if cfg!(feature = "panics") {
        panic!("this script is broken on purpose");
    }
    if cfg!(feature = "hangs") {
        loop {
            std::hint::spin_loop();
        }
    }
    if cfg!(feature = "nan") {
        for (_, mut place) in g.each::<Place>() {
            place.position.x = 0.0 / (place.position.x - place.position.x);
        }
    }
    if cfg!(feature = "wild") {
        unsafe { (16 as *mut u32).write_volatile(1) };
    }
}

script! { components: [Mover, Place], systems: [go, trouble] }
