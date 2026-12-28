//! Light the embers, cross the water, blow up the wall, leave through the gate. Everybody walks in the plane z = 0.
use aero_script::*;

component! {
    /// Runs and jumps to the left and right with the player's controls.
    pub struct Climber("climber") {
        /// Metres per second.
        speed: f32 = 4.5, 0.0..=30.0;
        jump: f32 = 6.5, 0.0..=30.0;
        embers: u32 = 0;
        won: u32 = 0, 0.0..=1.0;
        /// Seconds since it stood on something, so that a jump just after an edge still counts.
        fell: f32 = 0.0;
        /// Where the water puts it back.
        start: Vec3 = Vec3::ZERO;
    }
    /// Burns once somebody has come near.
    pub struct Ember("ember") {
        lit: u32 = 0, 0.0..=1.0;
    }
    /// Goes to and fro along x, `reach` metres each way.
    pub struct Ferry("ferry") {
        reach: f32 = 2.0, 0.0..=50.0;
        speed: f32 = 0.9, 0.0..=10.0;
        middle: Vec3 = Vec3::ZERO;
        time: f32 = 0.0;
    }
    /// Explodes some seconds after the player used it.
    pub struct Keg("keg") {
        /// Seconds left, or below 0 while nobody has lit it.
        fuse: f32 = -1.0;
    }
    /// Opens when all embers burn.
    pub struct Gate("gate") {
        open: f32 = 0.0, 0.0..=1.0;
    }
    /// The camera follows something softly.
    pub struct Follow("follow") {
        target: Entity = Entity::NONE;
        /// Parts of the way each second.
        speed: f32 = 4.0, 0.0..=60.0;
    }
}

const COYOTE: f32 = 0.12;

fn climb(g: &Game) {
    for (e, mut climber, controls, mut walker, mut place) in g.each4::<Climber, Controls, Walker, Place>() {
        if climber.start == Vec3::ZERO {
            climber.start = place.position;
        }
        let want = if climber.won == 1 { 0.0 } else { controls.walk.x * climber.speed };
        let grip = if walker.grounded == 1 { 12.0 } else { 5.0 };
        walker.wish.x += (want - walker.wish.x) * (grip * g.dt()).min(1.0);
        // Blasts and rubble push it out of the plane, and it walks back.
        walker.wish.z = -place.position.z * 6.0;
        climber.fell = if walker.grounded == 1 { 0.0 } else { climber.fell + g.dt() };
        if controls.presses(Controls::JUMP) && climber.fell < COYOTE {
            walker.jump = climber.jump;
            climber.fell = COYOTE;
            g.send("jump", e, e, 0.0, place.position);
        }
        if place.position.y < -1.2 {
            g.send("splash", e, e, 0.0, place.position);
            place.position = climber.start;
            walker.velocity = Vec3::ZERO;
        } else if walker.grounded == 1 && place.position.x > climber.start.x + 18.0 {
            // On the other side for the first time: from here on it starts there.
            climber.start = place.position;
        }
    }
}

fn ferry(g: &Game) {
    for (_, mut ferry, mut place) in g.each2::<Ferry, Place>() {
        if ferry.middle == Vec3::ZERO {
            ferry.middle = place.position + Vec3::X * ferry.reach;
        }
        ferry.time += g.dt();
        // Begins at its left end.
        place.position.x = ferry.middle.x - cos(ferry.time * ferry.speed) * ferry.reach;
    }
}

fn embers(g: &Game) {
    let Some(player) = g.holder::<Climber>() else { return };
    let (Some(mut climber), Some(at)) = (g.get::<Climber>(player), g.get::<Place>(player)) else { return };
    for (e, mut ember, place, mut light, mut model) in g.each4::<Ember, Place, Light, Model>() {
        if ember.lit == 0 && (place.position - at.position).length() < 1.3 {
            ember.lit = 1;
            climber.embers += 1;
            g.add(e, Effect { kind: g.text("fire"), size: 0.35, ..Default::default() });
            g.send("ember", e, player, climber.embers as f32, place.position);
        }
        if ember.lit == 1 {
            let flicker = 0.85 + 0.15 * sin(g.time() * 11.0 + place.position.x * 5.0);
            light.power += (70.0 * flicker - light.power) * (4.0 * g.dt()).min(1.0);
            model.glow = 3.0 * flicker;
        }
    }
    for (_, mut gate, mut place) in g.each2::<Gate, Place>() {
        if climber.embers >= 3 && gate.open < 1.0 {
            gate.open = (gate.open + g.dt() * 0.5).min(1.0);
            place.position.y = 1.6 - gate.open * 3.3;
        }
        if climber.won == 0 && at.position.x > place.position.x + 1.0 {
            climber.won = 1;
            g.send("win", player, player, 1.0, at.position);
        }
    }
}

fn powder(g: &Game) {
    let Some(player) = g.holder::<Climber>() else { return };
    let (Some(at), Some(controls)) = (g.get::<Place>(player), g.get::<Controls>(player)) else { return };
    for (e, mut keg, place, mut blast) in g.each3::<Keg, Place, Blast>() {
        if keg.fuse < 0.0 {
            if controls.presses(Controls::USE) && (place.position - at.position).length() < 1.8 {
                keg.fuse = 2.5;
                g.add(e, Effect { kind: g.text("sparks"), size: 0.4, ..Default::default() });
                g.send("fuse", e, player, keg.fuse, place.position);
            }
            continue;
        }
        let before = keg.fuse;
        keg.fuse = (keg.fuse - g.dt()).max(0.0);
        if before > 0.0 && keg.fuse == 0.0 {
            blast.go += 1;
            g.remove::<Model>(e);
            g.remove::<Effect>(e);
        }
    }
}

fn tell(g: &Game) {
    let Some(climber) = g.one::<Climber>() else { return };
    let fuse = g.one::<Keg>().map_or(0.0, |k| k.fuse);
    if let Some(mut label) = g.find("hint").and_then(|e| g.get::<Label>(e)) {
        label.text = g.text(&match climber.embers {
            _ if climber.won == 1 => "You made it".to_string(),
            _ if fuse > 0.0 => "Run!".to_string(),
            3 if fuse < 0.0 => "The gate is open. Use the powder".to_string(),
            3 => "The gate is open".to_string(),
            n => format!("{n} of 3 embers"),
        });
    }
}

fn follow(g: &Game) {
    for (_, follow, mut place) in g.each2::<Follow, Place>() {
        let Some(target) = g.get::<Place>(follow.target) else { continue };
        let want = Vec3::new(target.position.x + 1.5, target.position.y.max(0.0) * 0.6 + 2.2, place.position.z);
        let part = (follow.speed * g.dt()).min(1.0);
        place.position = place.position + (want - place.position) * part;
    }
}

script! { components: [Climber, Ember, Ferry, Keg, Gate, Follow], systems: [climb, ferry, embers, powder, tell, follow] }
