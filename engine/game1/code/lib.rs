use aero_script::*;

component! {
    /// Walks and looks around with the player's controls.
    pub struct Visitor("visitor") {
        /// Metres per second.
        speed: f32 = 4.0, 0.0..=50.0;
        turned: Vec2 = Vec2::ZERO;
    }
}

fn visit(g: &Game) {
    for (_, mut visitor, controls, mut place) in g.each3::<Visitor, Controls, Place>() {
        visitor.turned += controls.look;
        place.rotation = Quat::from_axis_angle(Vec3::Y, -visitor.turned.x) * Quat::from_axis_angle(Vec3::X, visitor.turned.y);
        let way = Quat::from_axis_angle(Vec3::Y, -visitor.turned.x) * Vec3::new(controls.walk.x, 0.0, -controls.walk.y);
        place.position += way * visitor.speed * g.dt();
    }
}

script! { components: [Visitor], systems: [visit] }
