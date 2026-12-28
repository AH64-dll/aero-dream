//! Light five lanterns. Villagers wander, the guard walks after whoever comes near, and a keg takes a house down.
use aero_script::*;

component! {
    /// Lights lanterns.
    pub struct Finder("finder") {
        lit: u32 = 0;
    }
    /// Lights up when a finder comes near.
    pub struct Lantern("lantern") {
        lit: u32 = 0, 0.0..=1.0;
    }
    /// Walks to some place around its home, waits, and goes on.
    pub struct Wanders("wanders") {
        home: Vec3 = Vec3::ZERO;
        reach: f32 = 9.0, 0.0..=200.0;
        /// Seconds until it sets off.
        rest: f32 = 1.0;
        walks: u32 = 0;
    }
    /// Follows whom it sees, and goes back.
    pub struct Guard("guard") {
        post: Vec3 = Vec3::ZERO;
        meets: u32 = 0;
    }
    /// Explodes some seconds after somebody used it.
    pub struct Keg("keg") {
        fuse: f32 = -1.0;
    }
}

fn wander(g: &Game) {
    for (e, mut wanders, mut goal, place) in g.each3::<Wanders, Goal, Place>() {
        if wanders.rest > 0.0 {
            wanders.rest -= g.dt();
            continue;
        }
        if goal.active == 1 && goal.state != 3 && goal.state != 4 {
            continue;
        }
        wanders.walks += 1;
        // Each has its own way, and the same one in every run.
        let turn = e.index as f32 * 2.4 + wanders.walks as f32 * 1.9;
        let far = wanders.reach * (0.4 + 0.6 * sin(turn * 3.7).abs());
        goal.position = wanders.home + Vec3::new(cos(turn), 0.0, sin(turn)) * far;
        goal.position.y = place.position.y;
        (goal.active, goal.state, goal.repath) = (1, 1, 1);
        wanders.rest = 1.0 + 2.0 * sin(turn * 5.1).abs();
    }
}

fn watch(g: &Game) {
    for (_, mut guard, mut goal, eyes, place) in g.each4::<Guard, Goal, Eyes, Place>() {
        if guard.post == Vec3::ZERO {
            guard.post = place.position;
        }
        goal.active = 1;
        if eyes.seeing == 1 {
            if goal.target != eyes.best_target {
                guard.meets += 1;
            }
            (goal.target, goal.stop_dist) = (eyes.best_target, 2.0);
        } else {
            (goal.target, goal.position, goal.stop_dist) = (Entity::NONE, guard.post, 0.6);
        }
    }
}

fn lanterns(g: &Game) {
    for (_, mut lantern, place, mut light, mut model) in g.each4::<Lantern, Place, Light, Model>() {
        for (who, mut finder, at) in g.each2::<Finder, Place>() {
            if lantern.lit == 0 && (place.position - at.position).length() < 2.6 {
                lantern.lit = 1;
                finder.lit += 1;
                (light.power, model.glow) = (80.0, 4.0);
                g.send("lantern", who, who, finder.lit as f32, place.position);
            }
        }
    }
}

fn kegs(g: &Game) {
    for (e, mut keg, place, mut blast) in g.each3::<Keg, Place, Blast>() {
        for (_, controls, at) in g.each2::<Controls, Place>() {
            if keg.fuse < 0.0 && controls.presses(Controls::USE) && (place.position - at.position).length() < 2.0 {
                keg.fuse = 2.5;
            }
        }
        if keg.fuse > 0.0 {
            keg.fuse -= g.dt();
            if keg.fuse <= 0.0 {
                blast.go += 1;
                g.remove::<Model>(e);
                keg.fuse = 0.0;
            }
        }
    }
}

script! { components: [Finder, Lantern, Wanders, Guard, Keg], systems: [wander, watch, lanterns, kegs] }
