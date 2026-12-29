//! One hand that rules a street: it breaks, holds, spins, pushes, lifts, freezes, rewinds, and says how heavy the world is.
use aero_script::*;

component! {
    /// Uses powers with the player's controls.
    pub struct Wielder("wielder") {
        /// Which of `POWERS` it has in its hand.
        power: u32 = 1, 0.0..=7.0;
        name: Text = Text(0);
        help: Text = Text(0);
        /// How many things it rules now.
        rules: u32 = 0;
        /// 1 while things go around it.
        spins: u32 = 0, 0.0..=1.0;
        /// Which of `WEIGHTS` the world has.
        weight: u32 = 0;
        slow: u32 = 0, 0.0..=1.0;
        /// Seconds for which the whole street still rewinds.
        rewinds: f32 = 0.0;
    }
}

struct Power {
    name: &'static str,
    help: &'static str,
    color: Vec3,
}

const POWERS: [Power; 8] = [
    Power { name: "Break", help: "Hold to cut through walls", color: Vec3::new(1.0, 0.35, 0.1) },
    Power { name: "Hold", help: "Hold to lift what is loose, right button throws it", color: Vec3::new(0.3, 0.6, 1.0) },
    Power { name: "Orbit", help: "Press: everything loose circles you. Right button throws it", color: Vec3::new(0.6, 0.3, 1.0) },
    Power { name: "Push", help: "Hold for a wave that blows things away", color: Vec3::new(0.9, 0.9, 0.7) },
    Power { name: "Float", help: "Hold: things fall up where you look", color: Vec3::new(0.3, 1.0, 0.8) },
    Power { name: "Freeze", help: "Hold: things stop in the air", color: Vec3::new(0.6, 0.9, 1.0) },
    Power { name: "Rewind", help: "Hold: what is broken flies together again", color: Vec3::new(1.0, 0.8, 0.2) },
    Power { name: "Gravity", help: "Press to change how heavy the world is", color: Vec3::new(1.0, 0.3, 0.8) },
];

const WEIGHTS: [f32; 5] = [9.81, 3.0, 0.0, -1.5, 25.0];

fn wield(g: &Game) {
    let (Some(eye), Some(hand), Some(halo), Some(spot)) = (g.find("eye"), g.find("hand"), g.find("halo"), g.find("spot")) else { return };
    for (hero, mut own, controls, place, mover) in g.each4::<Wielder, Controls, Place, Mover>() {
        let steps = controls.presses(Controls::NEXT) as u32 + 7 * controls.presses(Controls::LAST) as u32;
        own.power = (own.power + steps) % 8;
        for (key, power) in [(Controls::A, 0), (Controls::B, 1), (Controls::C, 6)] {
            if controls.presses(key) {
                own.power = power;
            }
        }
        let power = &POWERS[own.power as usize];
        (own.name, own.help) = (g.text(power.name), g.text(power.help));
        let turn = Quat::from_axis_angle(Vec3::Y, mover.turn) * Quat::from_axis_angle(Vec3::X, mover.tilt);
        let (from, ahead) = (place.position + Vec3::Y * 0.7, turn * -Vec3::Z);
        let seen = g.ray(from, ahead, 60.0, hero).map_or(60.0, |h| h.distance);
        // Zones open at most 13 metres away, also where one looks through a hole.
        let hit = from + ahead * if matches!(own.power, 4..=6) { seen.min(13.0) } else { seen };
        let uses = controls.holds(Controls::ATTACK);
        let presses = controls.presses(Controls::ATTACK);

        // What the hand holds, and what circles.
        if own.power == 2 && presses {
            own.spins = 1 - own.spins;
        }
        let throws = controls.presses(Controls::BLOCK) || controls.presses(Controls::AIM);
        if let Some(mut force) = g.get::<Force>(hand) {
            if throws && force.on == 1 {
                force.throw = Vec3::new(0.0, 3.0, -32.0);
            } else {
                force.on = (own.power == 1 && uses) as u32;
            }
        }
        if let Some(mut force) = g.get::<Force>(halo) {
            if throws && own.spins == 1 {
                // The halo doesn't look up and down, so it is told the way.
                force.throw = place.rotation.conjugate() * (ahead * 34.0 + Vec3::Y * 2.0);
                own.spins = 0;
            } else {
                force.on = own.spins;
            }
        }

        // What happens where it looks.
        own.rewinds = (own.rewinds - g.dt()).max(0.0);
        if controls.presses(Controls::RELOAD) {
            own.rewinds = 3.2;
        }
        let (does, reach, strength, way) = match own.power {
            0 => ("break", 1.8, 10.0, ahead * 7.0),
            3 => ("push", 16.0, 90.0, Vec3::ZERO),
            4 => ("weight", 9.0, 10.0, Vec3::Y * 4.0),
            5 => ("freeze", 16.0, 10.0, Vec3::ZERO),
            _ => ("mend", 9.0, 12.0, Vec3::ZERO),
        };
        let mut is_on = uses && matches!(own.power, 0 | 3 | 4 | 5 | 6);
        if let (Some(mut force), Some(mut at)) = (g.get::<Force>(spot), g.get::<Place>(spot)) {
            if own.rewinds > 0.0 {
                is_on = true;
                (force.does, force.reach, force.strength, at.position) = (g.text("mend"), 200.0, 8.0, Vec3::ZERO);
            } else {
                (force.does, force.reach, force.strength, force.way) = (g.text(does), reach, strength, way);
                // A push comes from the hand, so that things fly away from it. A zone stays where it was opened.
                if own.power == 3 {
                    at.position = from + ahead * 1.5;
                } else if !uses || presses || own.power == 0 {
                    at.position = hit;
                }
            }
            force.on = is_on as u32;
        }

        // How it looks.
        for (e, on) in [(hand, own.power == 1 && uses), (spot, is_on)] {
            if let Some(mut effect) = g.get::<Effect>(e) {
                (effect.on, effect.color) = (on as u32, power.color * 2.0);
                if e == spot {
                    (effect.around, effect.pull) = (reach * 0.6, if own.power == 3 { -40.0 } else { 14.0 });
                }
            }
        }
        if let Some(mut light) = g.get::<Light>(spot) {
            (light.color, light.power) = (power.color, if is_on { 160.0 } else { 0.0 });
        }

        // The world as a whole.
        if own.power == 7 && presses {
            own.weight = (own.weight + 1) % WEIGHTS.len() as u32;
        }
        if let Some(mut sky) = g.one::<Sky>() {
            let to = WEIGHTS[own.weight as usize];
            if sky.gravity != to {
                sky.gravity = to;
            }
        }
        if controls.presses(Controls::DASH) {
            own.slow = 1 - own.slow;
        }
        if let Some(mut tempo) = g.one::<Tempo>() {
            let to = if own.slow == 1 { 0.2 } else { 1.0 };
            tempo.speed += (to - tempo.speed) * 0.2;
        }
        if controls.presses(Controls::HEAVY) {
            if let Some((mut blast, mut at)) = g.find("bomb").and_then(|b| Some((g.get::<Blast>(b)?, g.get::<Place>(b)?))) {
                at.position = hit - ahead * 0.4;
                blast.go += 1;
            }
        }
        own.rules = [hand, halo, spot].iter().filter_map(|e| g.get::<Force>(*e)).filter(|f| f.on == 1).map(|f| f.held).sum();
        let _ = eye;
    }
}

script! { components: [Wielder], systems: [wield] }
