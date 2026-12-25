use aero_script::*;

component! {
    /// Walks and looks around with the player's controls.
    pub struct Visitor("visitor") {
        /// Metres per second.
        speed: f32 = 4.0, 0.0..=50.0;
        turned: Vec2 = Vec2::ZERO;
        coins: u32 = 0;
    }
    /// The player collects it by walking into it.
    pub struct Coin("coin") {
        worth: u32 = 1;
    }
}

fn walk(g: &Game) {
    for (_, mut visitor, controls, mut walker, mut place) in g.each4::<Visitor, Controls, Walker, Place>() {
        visitor.turned.x += controls.look.x;
        place.rotation = Quat::from_axis_angle(Vec3::Y, -visitor.turned.x);
        walker.wish = place.rotation * Vec3::new(controls.walk.x, 0.0, -controls.walk.y) * visitor.speed;
    }
}

fn collect(g: &Game) {
    let Some(player) = g.holder::<Visitor>() else { return };
    let (Some(mut visitor), Some(at)) = (g.get::<Visitor>(player), g.get::<Place>(player)) else { return };
    for (e, coin, place) in g.each2::<Coin, Place>() {
        if (place.position - at.position).length() > 1.0 {
            continue;
        }
        visitor.coins += coin.worth;
        if visitor.coins > 100 {
            g.despawn(e);
        }
    }
}

script! { components: [Visitor, Coin], systems: [walk, collect] }
