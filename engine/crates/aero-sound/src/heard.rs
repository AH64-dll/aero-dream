//! Short, deduplicated, distance-bucketed heard-sound summaries for agents (max 6 lines).
use aero_math::{Quat, Vec3};
use aero_world::Entity;

pub const MAX_HEARD: usize = 6;

/// A sound audible to the player at the active camera during the current tick.
#[derive(Clone, Debug, PartialEq)]
pub struct HeardSound {
    pub entity: Entity,
    pub name: String,
    pub direction: &'static str,
    pub distance: f32,
    pub loudness: f32,
    pub occluded: bool,
}

impl HeardSound {
    /// Short distance qualifier (`close` < 4 m, `near` < 12 m, else `far`).
    pub fn distance_label(&self) -> &'static str {
        if self.distance < 4.0 {
            "close"
        } else if self.distance < 12.0 {
            "near"
        } else {
            "far"
        }
    }

    /// Formats a short agent cue, e.g. `"steps behind left, close"`.
    pub fn summary(&self) -> String {
        let short = short_label(&self.name);
        if self.occluded {
            format!("{short} {}, {}, muffled", self.direction, self.distance_label())
        } else {
            format!("{short} {}, {}", self.direction, self.distance_label())
        }
    }
}

fn short_label(name: &str) -> &str {
    let low = name.trim();
    if low.starts_with("step_") || low == "step" || low == "footstep" || low == "footsteps" {
        "steps"
    } else if let Some(stuff) = low.strip_prefix("impact_") {
        match stuff {
            "wood" => "wood hit",
            "metal" => "metal hit",
            "glass" => "glass hit",
            "flesh" => "body hit",
            "dirt" => "thud",
            _ => "stone hit",
        }
    } else if low.starts_with("ui_") {
        "ui"
    } else if let Some(rest) = low.strip_prefix("speech:") {
        rest
    } else {
        low
    }
}

/// Deduplicates by `(short_name, direction)` keeping loudest, sorts loudest-first, caps at 6.
pub fn filter_top_heard(mut raw: Vec<HeardSound>) -> Vec<HeardSound> {
    raw.sort_by(|a, b| b.loudness.total_cmp(&a.loudness));
    let mut out: Vec<HeardSound> = Vec::with_capacity(MAX_HEARD);
    for h in raw {
        let key_name = short_label(&h.name);
        let dup = out.iter().any(|e| short_label(&e.name) == key_name && e.direction == h.direction);
        if !dup {
            out.push(h);
            if out.len() >= MAX_HEARD {
                break;
            }
        }
    }
    out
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
    let fwd = -local.z;
    let right = local.x;
    // 8 equal 45-degree sectors: cardinal cutoff is cos(22.5 deg) = 0.9238795.
    if fwd > 0.92388 {
        "ahead"
    } else if fwd < -0.92388 {
        "behind"
    } else if right > 0.92388 {
        "right"
    } else if right < -0.92388 {
        "left"
    } else if fwd >= 0.0 && right >= 0.0 {
        "ahead right"
    } else if fwd >= 0.0 {
        "ahead left"
    } else if right >= 0.0 {
        "behind right"
    } else {
        "behind left"
    }
}
