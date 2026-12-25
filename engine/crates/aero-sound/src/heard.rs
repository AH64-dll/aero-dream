//! Direction classification and heard-sound list for game agents (`heard: footstep behind`).
use aero_math::{Quat, Vec3};
use aero_world::Entity;

/// A sound audible to the player at the active camera during the current tick.
#[derive(Clone, Debug, PartialEq)]
pub struct HeardSound {
    pub entity: Entity,
    pub name: String,
    pub direction: &'static str,
    pub loudness: f32,
    pub occluded: bool,
}

impl HeardSound {
    /// Formats a compact cue string matching agent event logs (e.g. `"footstep behind"`).
    pub fn summary(&self) -> String {
        if self.occluded {
            format!("{} {} (muffled)", self.name, self.direction)
        } else {
            format!("{} {}", self.name, self.direction)
        }
    }
}

/// Classifies `world_pos` relative to listener `(cam_pos, cam_rot)` where `-Z` is forward and `+X` right.
pub fn classify_direction(cam_pos: Vec3, cam_rot: Quat, world_pos: Vec3) -> &'static str {
    let delta = world_pos - cam_pos;
    let dist_sq = delta.length_squared();
    if dist_sq < 0.04 {
        return "here";
    }
    let local = cam_rot.conjugate() * (delta / dist_sq.sqrt());
    let horiz = (local.x * local.x + local.z * local.z).sqrt();
    if local.y.abs() > 0.85 && horiz < 0.55 {
        return if local.y >= 0.0 { "above" } else { "below" };
    }
    let fwd = -local.z; // +1 ahead, -1 behind
    let right = local.x; // +1 right, -1 left
    if fwd > 0.707 {
        "ahead"
    } else if fwd < -0.707 {
        "behind"
    } else if right > 0.707 {
        "right"
    } else if right < -0.707 {
        "left"
    } else if fwd >= 0.0 && right >= 0.0 {
        "ahead-right"
    } else if fwd >= 0.0 {
        "ahead-left"
    } else if right >= 0.0 {
        "behind-right"
    } else {
        "behind-left"
    }
}
