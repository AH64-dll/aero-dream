//! 2D platformer character controller with slopes, coyote time, jump buffering, platforms, and drop-through.

use crate::shape::Shape2D;
use crate::types::{BodyId2D, BodyKind2D, QueryFilter2D};
use crate::world::World2D;
use aero_math::Vec2;

#[derive(Clone, Copy, Debug)]
pub struct PlatformerSettings2D {
    pub radius: f32,
    pub half_height: f32,
    pub max_slope_angle: f32,
    pub max_step_height: f32,
    pub ground_snap: f32,
    /// Grace duration after leaving a ledge where jumping is still permitted (s).
    pub coyote_time: f32,
    /// Grace duration before landing where a queued jump triggers on touchdown (s).
    pub jump_buffer_time: f32,
    pub push_strength: f32,
    pub skin: f32,
    pub filter: QueryFilter2D,
}

impl Default for PlatformerSettings2D {
    fn default() -> Self {
        Self {
            radius: 0.35,
            half_height: 0.45,
            max_slope_angle: 0.85,
            max_step_height: 0.35,
            ground_snap: 0.2,
            coyote_time: 0.12,
            jump_buffer_time: 0.12,
            push_strength: 10.0,
            skin: 0.02,
            filter: QueryFilter2D::default(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PlatformerResult2D {
    pub position: Vec2,
    pub velocity: Vec2,
    pub grounded: bool,
    pub ground_normal: Vec2,
    pub ground_body: BodyId2D,
    pub coyote_ready: bool,
    pub jump_consumed: bool,
}

#[derive(Clone, Debug)]
pub struct PlatformerController2D {
    pub settings: PlatformerSettings2D,
    pub position: Vec2,
    pub velocity: Vec2,
    pub grounded: bool,
    pub ground_normal: Vec2,
    pub ground_body: BodyId2D,
    pub time_since_grounded: f32,
    pub jump_buffer_timer: f32,
    pub drop_through_timer: f32,
    pub last_plat_pos: Vec2,
    pub last_plat_angle: f32,
}

impl PlatformerController2D {
    pub fn new(settings: PlatformerSettings2D, position: Vec2) -> Self {
        Self {
            settings, position, velocity: Vec2::ZERO,
            grounded: false, ground_normal: Vec2::Y, ground_body: BodyId2D::INVALID,
            time_since_grounded: 999.0, jump_buffer_timer: 0.0, drop_through_timer: 0.0,
            last_plat_pos: Vec2::ZERO, last_plat_angle: 0.0,
        }
    }

    pub fn shape(&self) -> Shape2D {
        Shape2D::Capsule { half_height: self.settings.half_height, radius: self.settings.radius }
    }

    /// True if currently grounded or still inside the coyote-time window.
    pub fn can_jump(&self) -> bool {
        self.grounded || self.time_since_grounded <= self.settings.coyote_time
    }

    /// Records a jump press so it fires immediately or upon landing within `jump_buffer_time`.
    pub fn press_jump(&mut self) {
        self.jump_buffer_timer = self.settings.jump_buffer_time;
    }

    /// Allows falling through one-way platforms for `duration` seconds.
    pub fn drop_through_one_way(&mut self, duration: f32) {
        self.drop_through_timer = duration.max(0.0);
        self.grounded = false;
    }

    pub fn move_character(
        &mut self, world: &mut World2D, mut desired_vel: Vec2, jump_speed: f32, dt: f32,
    ) -> PlatformerResult2D {
        if dt <= 0.0 || !dt.is_finite() {
            return PlatformerResult2D {
                position: self.position, velocity: self.velocity, grounded: self.grounded,
                ground_normal: self.ground_normal, ground_body: self.ground_body,
                coyote_ready: self.can_jump(), jump_consumed: false,
            };
        }
        if self.drop_through_timer > 0.0 {
            self.drop_through_timer = (self.drop_through_timer - dt).max(0.0);
        }
        if self.jump_buffer_timer > 0.0 { self.jump_buffer_timer = (self.jump_buffer_timer - dt).max(0.0); }

        // Carry along with moving platform.
        if self.grounded && self.ground_body.is_valid() && world.is_valid(self.ground_body) {
            if let Some(pp) = world.position(self.ground_body) {
                let d = pp - self.last_plat_pos;
                if d.length_squared() < 16.0 { self.position += d; }
            }
        }

        let mut filter = self.settings.filter;
        if self.drop_through_timer > 0.0 || desired_vel.y > 0.1 {
            filter.include_one_way = false;
        }
        let min_up = aero_math::cos(self.settings.max_slope_angle);
        let sh = self.shape();
        let mut jump_consumed = false;

        if self.jump_buffer_timer > 0.0 && self.can_jump() && jump_speed > 0.0 {
            desired_vel.y = jump_speed;
            self.jump_buffer_timer = 0.0;
            self.time_since_grounded = 999.0;
            self.grounded = false;
            jump_consumed = true;
            filter.include_one_way = false;
        }

        let mut rem = desired_vel * dt;
        let mut hit_ground = false;
        let mut ground_n = Vec2::Y;
        let mut ground_b = BodyId2D::INVALID;

        // Horizontal step-up for stairs/ledges.
        if self.grounded && rem.x.abs() > 1e-5 && self.settings.max_step_height > 0.0 {
            let horiz = Vec2::new(rem.x, 0.0);
            if let Some(h) = world.shape_cast(&sh, self.position, 0.0, horiz, &filter) {
                if h.normal.y < min_up {
                    let up = Vec2::new(0.0, self.settings.max_step_height);
                    if world.shape_cast(&sh, self.position, 0.0, up, &filter).is_none() {
                        let raised = self.position + up;
                        let moved = match world.shape_cast(&sh, raised, 0.0, horiz, &filter) {
                            Some(fh) => raised + horiz * (fh.t - 0.01).max(0.0),
                            None => raised + horiz,
                        };
                        let down = Vec2::new(0.0, -self.settings.max_step_height - 0.02);
                        if let Some(dh) = world.shape_cast(&sh, moved, 0.0, down, &filter) {
                            if dh.normal.y >= min_up && dh.t < 0.99 {
                                self.position = moved + down * (dh.t - 0.002).max(0.0);
                                rem.x = 0.0;
                                hit_ground = true; ground_n = dh.normal; ground_b = dh.body;
                            }
                        }
                    }
                }
            }
        }

        for _ in 0..4 {
            let len = rem.length();
            if len < 1e-6 { break; }
            let Some(hit) = world.shape_cast(&sh, self.position, 0.0, rem, &filter) else {
                self.position += rem; break;
            };
            let skin_t = (self.settings.skin / len).min(hit.t);
            let mt = (hit.t - skin_t).max(0.0);
            self.position += rem * mt;
            if world.bodies.is_valid(hit.body)
                && world.bodies.kind[hit.body.index as usize] == BodyKind2D::Dynamic as u8
            {
                world.apply_impulse(hit.body, -hit.normal * (self.settings.push_strength * dt));
            }
            if hit.normal.y >= min_up && desired_vel.y <= 0.1 {
                hit_ground = true; ground_n = hit.normal; ground_b = hit.body;
            }
            rem *= 1.0 - mt;
            let vn = rem.dot(hit.normal);
            if vn < 0.0 { rem -= hit.normal * vn; }
            let vd = desired_vel.dot(hit.normal);
            if vd < 0.0 { desired_vel -= hit.normal * vd; }
        }

        if !hit_ground && self.grounded && !jump_consumed
            && desired_vel.y <= 0.1 && self.settings.ground_snap > 0.0
        {
            let snap = Vec2::new(0.0, -self.settings.ground_snap);
            if let Some(sh_hit) = world.shape_cast(&sh, self.position, 0.0, snap, &filter) {
                if sh_hit.normal.y >= min_up {
                    self.position += snap * (sh_hit.t - 0.002).max(0.0);
                    hit_ground = true; ground_n = sh_hit.normal; ground_b = sh_hit.body;
                    desired_vel.y = 0.0;
                }
            }
        }
        if !hit_ground && !jump_consumed && desired_vel.y <= 0.1 {
            let probe = Vec2::new(0.0, -0.06);
            if let Some(ph) = world.shape_cast(&sh, self.position, 0.0, probe, &filter) {
                if ph.normal.y >= min_up {
                    hit_ground = true; ground_n = ph.normal; ground_b = ph.body;
                }
            }
        }

        self.grounded = hit_ground;
        if hit_ground {
            self.time_since_grounded = 0.0;
            self.ground_normal = ground_n;
            self.ground_body = ground_b;
            self.last_plat_pos = world.position(ground_b).unwrap_or(Vec2::ZERO);
            self.last_plat_angle = world.angle(ground_b).unwrap_or(0.0);
        } else {
            self.time_since_grounded += dt;
            self.ground_body = BodyId2D::INVALID;
        }
        self.velocity = desired_vel;
        PlatformerResult2D {
            position: self.position, velocity: self.velocity, grounded: self.grounded,
            ground_normal: self.ground_normal, ground_body: self.ground_body,
            coyote_ready: self.can_jump(), jump_consumed,
        }
    }
}
