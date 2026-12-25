//! Find the crystals while a guard looks for you.
use aero_script::*;

component! {
    /// Walks and looks with the player's controls.
    pub struct Visitor("visitor") {
        /// Metres per second.
        speed: f32 = 4.2, 0.0..=30.0;
        turned: Vec2 = Vec2::ZERO;
        crystals: u32 = 0;
        /// 1 has got away, 2 was caught.
        end: u32 = 0, 0.0..=2.0;
    }
    pub struct Crystal("crystal") {
        turn: f32 = 0.0;
    }
    /// Opens when all crystals are found.
    pub struct Gate("gate") {
        open: f32 = 0.0, 0.0..=1.0;
    }
    pub struct Guard("guard") {
        /// The corner that it walks to while it sees nobody.
        corner: u32 = 0;
        /// Seconds since it saw somebody.
        lost: f32 = 100.0;
    }
}

const CORNERS: [Vec3; 4] = [Vec3::new(0.0, 1.0, -9.0), Vec3::new(-10.0, 1.0, -3.0), Vec3::new(0.0, 1.0, 5.0), Vec3::new(9.0, 1.0, -1.0)];

fn walk(g: &Game) {
    for (_, mut visitor, controls, mut walker) in g.each3::<Visitor, Controls, Walker>() {
        if visitor.end != 0 {
            walker.wish = Vec3::ZERO;
            continue;
        }
        visitor.turned.x += controls.look.x;
        visitor.turned.y = (visitor.turned.y + controls.look.y).clamp(-1.4, 1.4);
        let turn = Quat::from_axis_angle(Vec3::Y, -visitor.turned.x);
        let speed = if controls.holds(Controls::SPRINT) { visitor.speed * 1.5 } else { visitor.speed };
        walker.wish = turn * Vec3::new(controls.walk.x, 0.0, -controls.walk.y) * speed;
        if controls.presses(Controls::JUMP) {
            walker.jump = 5.0;
        }
    }
}

fn look(g: &Game) {
    let Some(player) = g.holder::<Visitor>() else { return };
    let Some(visitor) = g.get::<Visitor>(player) else { return };
    if let Some(mut place) = g.get::<Place>(player) {
        place.rotation = Quat::from_axis_angle(Vec3::Y, -visitor.turned.x);
    }
    for (_, _, mut place) in g.each2::<Camera, Place>() {
        place.rotation = Quat::from_axis_angle(Vec3::X, visitor.turned.y);
    }
}

fn collect(g: &Game) {
    let Some(player) = g.holder::<Visitor>() else { return };
    let (Some(mut visitor), Some(at)) = (g.get::<Visitor>(player), g.get::<Place>(player)) else { return };
    for (e, mut crystal, mut place) in g.each2::<Crystal, Place>() {
        crystal.turn += g.dt();
        place.rotation = Quat::from_axis_angle(Vec3::Y, crystal.turn);
        place.position.y = 1.0 + sin(crystal.turn * 2.0) * 0.1;
        if (place.position - at.position).length() < 1.2 {
            visitor.crystals += 1;
            g.send("crystal", e, player, visitor.crystals as f32, place.position);
            g.despawn(e);
        }
    }
    for (_, mut gate, mut place) in g.each2::<Gate, Place>() {
        if visitor.crystals >= 3 && gate.open < 1.0 {
            gate.open = (gate.open + g.dt() * 0.5).min(1.0);
            place.position.y = 1.5 - gate.open * 3.2;
        }
    }
    if visitor.end == 0 && at.position.x > 15.0 {
        visitor.end = 1;
        g.send("free", player, player, 1.0, at.position);
    }
    if let Some(mut label) = g.find("hint").and_then(|e| g.get::<Label>(e)) {
        label.text = g.text(&match (visitor.end, visitor.crystals) {
            (1, _) => "You got away".to_string(),
            (2, _) => "Caught".to_string(),
            (_, 3) => "The gate in the east is open".to_string(),
            (_, n) => format!("{n} of 3 crystals"),
        });
    }
}

fn hunt(g: &Game) {
    let Some(player) = g.holder::<Visitor>() else { return };
    let (Some(mut visitor), Some(at)) = (g.get::<Visitor>(player), g.get::<Place>(player)) else { return };
    for (e, mut guard, mut goal, eyes) in g.each3::<Guard, Goal, Eyes>() {
        let Some(mut place) = g.get::<Place>(e) else { continue };
        guard.lost = if eyes.seeing == 1 && eyes.best_target == player { 0.0 } else { guard.lost + g.dt() };
        goal.active = (visitor.end == 0) as u32;
        if guard.lost < 3.0 {
            goal.target = player;
            goal.speed = 4.0;
        } else {
            goal.target = Entity::NONE;
            goal.speed = 2.2;
            if goal.state >= 3 {
                guard.corner = (guard.corner + 1) % CORNERS.len() as u32;
            }
            goal.position = CORNERS[guard.corner as usize];
        }
        // Looks where it goes.
        if let Some(walker) = g.get::<Walker>(e) {
            let v = Vec3::new(walker.velocity.x, 0.0, walker.velocity.z);
            if v.length() > 0.3 {
                let to = Quat::from_axis_angle(Vec3::Y, atan2(-v.x, -v.z));
                place.rotation = place.rotation.slerp(to, (6.0 * g.dt()).min(1.0));
            }
        }
        if visitor.end == 0 && (place.position - at.position).length() < 1.1 {
            visitor.end = 2;
            g.send("caught", e, player, 1.0, at.position);
        }
    }
}

script! { components: [Visitor, Crystal, Gate, Guard], systems: [walk, look, collect, hunt] }
