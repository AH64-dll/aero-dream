//! Run right, take the coins, reach the flag.
use aero_script::*;

component! {
    /// Runs and jumps with the player's controls.
    pub struct Runner("runner") {
        /// Metres per second.
        speed: f32 = 6.0, 0.0..=30.0;
        jump: f32 = 8.5, 0.0..=30.0;
        coins: u32 = 0;
        /// Where a fall puts it back.
        start: Vec3 = Vec3::ZERO;
        won: u32 = 0, 0.0..=1.0;
    }
    /// Can be taken.
    pub struct Coin("coin") {
        turn: f32 = 0.0;
    }
    /// The end of the level.
    pub struct GoalFlag("goal_flag") {
        reach: f32 = 1.0, 0.1..=10.0;
    }
    /// Goes away by itself.
    pub struct Brief("brief") {
        seconds: f32 = 1.0, 0.0..=60.0;
    }
    /// The camera follows something softly.
    pub struct Follow("follow") {
        target: Entity = Entity::NONE;
        /// Parts of the way each second.
        speed: f32 = 5.0, 0.0..=60.0;
    }
}

fn run_and_jump(g: &Game) {
    for (e, mut runner, controls, mut walker, mut place) in g.each4::<Runner, Controls, Walker, Place>() {
        if runner.start == Vec3::ZERO {
            runner.start = place.position;
        }
        let wish = Vec3::X * controls.walk.x * runner.speed;
        // Less grip in the air.
        let grip = if walker.grounded == 1 { 12.0 } else { 5.0 };
        walker.wish = walker.wish + (wish - walker.wish) * (grip * g.dt()).min(1.0);
        if controls.presses(Controls::JUMP) {
            walker.jump = runner.jump;
            g.send("jump", e, e, 0.0, place.position);
        }
        // Letting go early makes a low jump.
        if controls.releases(Controls::JUMP) && walker.velocity.y > 2.0 {
            walker.velocity.y *= 0.45;
        }
        if place.position.y < -8.0 {
            place.position = runner.start;
            walker.velocity = Vec3::ZERO;
            g.send("fell", e, e, 0.0, place.position);
        }
    }
}

fn take_coins(g: &Game) {
    let Some(player) = g.holder::<Runner>() else { return };
    let (Some(mut runner), Some(at)) = (g.get::<Runner>(player), g.get::<Place>(player)) else { return };
    for (e, mut coin, mut place, mut sprite) in g.each3::<Coin, Place, Sprite>() {
        coin.turn += g.dt() * 4.0;
        sprite.size.x = 0.5 * cos(coin.turn).abs().max(0.12);
        if (place.position - at.position).length() < 0.95 {
            runner.coins += 1;
            g.send("coin", e, player, 1.0, place.position);
            g.spawn("spark").with(*place).with(Effect { kind: g.text("sparks"), size: 0.4, burst: 1, ..Default::default() }).with(Brief::default());
            g.despawn(e);
        } else {
            place.position.y += cos(coin.turn * 0.6) * 0.15 * g.dt();
        }
    }
    for (e, flag, place) in g.each2::<GoalFlag, Place>() {
        if runner.won == 0 && (place.position - at.position).length() < flag.reach + 0.5 {
            runner.won = 1;
            g.send("win", e, player, runner.coins as f32, place.position);
        }
    }
    if let Some(mut label) = g.find("score").and_then(|e| g.get::<Label>(e)) {
        let words = if runner.won == 1 { "YOU WIN" } else { "" };
        label.text = g.text(&format!("{} coins {words}", runner.coins));
    }
}

fn follow(g: &Game) {
    for (_, follow, mut place) in g.each2::<Follow, Place>() {
        let Some(target) = g.get::<Place>(follow.target) else { continue };
        let want = Vec3::new(target.position.x + 2.0, target.position.y.max(0.0) * 0.5 + 2.6, place.position.z);
        let part = (follow.speed * g.dt()).min(1.0);
        place.position = place.position + (want - place.position) * part;
    }
}

fn end_brief(g: &Game) {
    for (e, mut brief) in g.each2::<Brief, Place>().map(|(e, b, _)| (e, b)) {
        brief.seconds -= g.dt();
        if brief.seconds <= 0.0 {
            g.despawn(e);
        }
    }
}

script! { components: [Runner, Coin, GoalFlag, Follow, Brief], systems: [run_and_jump, take_coins, end_brief, follow] }
