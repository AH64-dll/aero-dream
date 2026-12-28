//! A script module for `script-check`: built as a shared object in a good version and several broken ones.
use aero_script::*;

#[cfg(not(feature = "fast"))]
component! {
    /// Moves in a straight line and turns.
    pub struct Mover("drifter") {
        speed: Vec3 = Vec3::X;
        turn: f32 = 1.0;
    }
}

#[cfg(feature = "fast")]
component! {
    /// Inserts a field between the original fields so migration must follow their names.
    pub struct Mover("drifter") {
        speed: Vec3 = Vec3::X;
        gain: f32 = 2.0;
        turn: f32 = 1.0;
    }
}

fn go(g: &Game) {
    let (dt, limit) = (g.dt(), 100.0);
    for (mut mover, mut place) in g.pairs::<Mover, Place>() {
        #[cfg(feature = "fast")]
        let dt = dt * mover.gain;
        let at = place.position + mover.speed * dt;
        if at.length_squared() > limit * limit {
            mover.speed = -mover.speed;
        }
        place.position = at;
        place.rotation = place.rotation.integrate(Vec3::Y * mover.turn, dt);
    }
}

fn trouble(g: &Game) {
    if cfg!(feature = "late") && g.tick() == 137 {
        panic!("delayed test failure after the 60-tick trial");
    }
    while cfg!(feature = "stuck") && g.tick() == 137 {
        std::hint::spin_loop();
    }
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
        unsafe { *std::hint::black_box(16 as *mut u32) = 1 };
    }
}

script! { components: [Mover], systems: [go, trouble] }
