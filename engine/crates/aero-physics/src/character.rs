//! Kinematic 3D character controller with stairs, slopes, ground snap, platforms, crouch, and swim hooks.

use crate::shape::Shape;
use crate::types::{BodyId, BodyKind, QueryFilter};
use crate::world::World;
use aero_math::{Quat, Vec3};

/// Configuration for a capsule-based 3D character controller.
#[derive(Clone, Copy, Debug)]
pub struct CharacterSettings {
    pub radius: f32,
    pub standing_half_height: f32,
    pub crouching_half_height: f32,
    /// Maximum vertical step height the character automatically climbs (m).
    pub max_step_height: f32,
    /// Steepest walkable floor angle from vertical up (radians).
    pub max_slope_angle: f32,
    /// Downward distance used to stick to floors and stairs (m).
    pub ground_snap: f32,
    /// Character mass in kilograms used when trading momentum with dynamic bodies and blasts.
    pub mass: f32,
    /// Maximum horizontal push force (Newtons) applied to dynamic bodies.
    pub push_strength: f32,
    /// Skin gap kept off walls to prevent getting wedged in corners.
    pub skin: f32,
    pub filter: QueryFilter,
}

impl Default for CharacterSettings {
    fn default() -> Self {
        Self {
            radius: 0.35,
            standing_half_height: 0.55,
            crouching_half_height: 0.25,
            max_step_height: 0.35,
            max_slope_angle: 0.8,
            ground_snap: 0.25,
            mass: 75.0,
            push_strength: 650.0,
            skin: 0.02,
            filter: QueryFilter::default(),
        }
    }
}

impl CharacterSettings {
    /// Somebody of this size: as heavy and strong as a person would be who had it.
    pub fn sized(radius: f32, half_height: f32) -> Self {
        let person = Self::default();
        let tall = |half: f32, radius: f32| half + radius;
        let times = (radius / person.radius) * (radius / person.radius) * tall(half_height, radius) / tall(person.standing_half_height, person.radius);
        let times = times.clamp(0.005, 1000.0);
        Self { radius, standing_half_height: half_height, mass: person.mass * times, push_strength: person.push_strength * times, ..person }
    }
}

/// Optional water volume hook enabling buoyancy and swimming drag inside `CharacterController`.
#[derive(Clone, Copy, Debug)]
pub struct SwimState {
    pub in_water: bool,
    pub surface_y: f32,
    pub buoyancy: f32,
    pub drag: f32,
}

/// Result returned by `CharacterController::move_character`.
#[derive(Clone, Copy, Debug)]
pub struct CharacterMoveResult {
    pub position: Vec3,
    pub velocity: Vec3,
    pub grounded: bool,
    pub ground_normal: Vec3,
    pub ground_body: BodyId,
    pub crouching: bool,
    pub stepped_up: bool,
    pub in_water: bool,
}

/// Stateful capsule character controller supporting moving platforms and crouching.
#[derive(Clone, Debug)]
pub struct CharacterController {
    pub settings: CharacterSettings,
    pub position: Vec3,
    pub velocity: Vec3,
    pub grounded: bool,
    pub ground_normal: Vec3,
    pub ground_body: BodyId,
    pub crouching: bool,
    pub last_platform_pos: Vec3,
    pub last_platform_rot: Quat,
}

/// The world that somebody walks through: they push things in it, or only find out where they would get.
enum Ground<'a> {
    Moved(&'a mut World),
    Seen(&'a World),
}

impl std::ops::Deref for Ground<'_> {
    type Target = World;
    fn deref(&self) -> &World {
        match self {
            Ground::Moved(world) => world,
            Ground::Seen(world) => world,
        }
    }
}

impl Ground<'_> {
    fn apply_impulse_at(&mut self, body: BodyId, impulse: Vec3, at: Vec3) {
        if let Ground::Moved(world) = self {
            world.apply_impulse_at(body, impulse, at);
        }
    }

    fn set_transform(&mut self, body: BodyId, at: Vec3, turn: Quat) {
        if let Ground::Moved(world) = self {
            world.set_transform(body, at, turn);
        }
    }
}

impl CharacterController {
    pub fn new(settings: CharacterSettings, position: Vec3) -> Self {
        Self {
            settings,
            position,
            velocity: Vec3::ZERO,
            grounded: false,
            ground_normal: Vec3::Y,
            ground_body: BodyId::INVALID,
            crouching: false,
            last_platform_pos: Vec3::ZERO,
            last_platform_rot: Quat::IDENTITY,
        }
    }

    pub fn current_shape(&self) -> Shape {
        let hh = if self.crouching {
            self.settings.crouching_half_height
        } else {
            self.settings.standing_half_height
        };
        Shape::Capsule { half_height: hh, radius: self.settings.radius }
    }

    /// Requests crouching or standing up; refuses to stand if headroom is blocked.
    pub fn set_crouch(&mut self, world: &World, crouch: bool) -> bool {
        if crouch == self.crouching {
            return true;
        }
        if crouch {
            let dh = self.settings.standing_half_height - self.settings.crouching_half_height;
            self.position.y -= dh;
            self.crouching = true;
            return true;
        }
        // Check headroom with the standing capsule raised by half the height difference.
        let dh = self.settings.standing_half_height - self.settings.crouching_half_height;
        let test_pos = Vec3::new(self.position.x, self.position.y + dh, self.position.z);
        let stand = Shape::Capsule {
            half_height: self.settings.standing_half_height,
            radius: (self.settings.radius - self.settings.skin * 0.5).max(0.05),
        };
        let mut hits = Vec::new();
        world.overlap_shape(&stand, test_pos, Quat::IDENTITY, &self.settings.filter, &mut hits);
        if hits.is_empty() {
            self.position = test_pos;
            self.crouching = false;
            true
        } else {
            false
        }
    }

    /// Moves the character through `world` by `desired_vel * dt`, resolving stairs, slopes, and pushes.
    pub fn move_character(
        &mut self,
        world: &mut World,
        desired_vel: Vec3,
        dt: f32,
        swim: Option<SwimState>,
    ) -> CharacterMoveResult {
        self.walk(Ground::Moved(world), desired_vel, dt, swim)
    }

    /// Where it would get, if nothing else moved meanwhile.
    pub fn foresee(&mut self, world: &World, desired_vel: Vec3, dt: f32, swim: Option<SwimState>) -> CharacterMoveResult {
        self.walk(Ground::Seen(world), desired_vel, dt, swim)
    }

    fn walk(&mut self, mut world: Ground, desired_vel: Vec3, dt: f32, swim: Option<SwimState>) -> CharacterMoveResult {
        if dt <= 0.0 || !dt.is_finite() {
            return self.result(false, swim.map(|s| s.in_water).unwrap_or(false));
        }
        let min_up_cos = aero_math::cos(self.settings.max_slope_angle);
        let mut in_water = false;

        // Carry character along with moving or rotating platform from previous tick.
        if self.grounded && self.ground_body.is_valid() && world.is_valid(self.ground_body) {
            let g = self.ground_body;
            if let (Some(pp), Some(pr)) = (world.position(g), world.rotation(g)) {
                let dq = (pr * self.last_platform_rot.conjugate()).normalize();
                let rel = self.position - self.last_platform_pos;
                let carried = pp + dq * rel;
                let delta = carried - self.position;
                if delta.length_squared() < 25.0 {
                    self.position += delta;
                }
            }
        }

        let mut vel = desired_vel;
        if let Some(sw) = swim {
            if sw.in_water {
                in_water = true;
                let depth = (sw.surface_y - self.position.y).max(0.0);
                vel.y += sw.buoyancy * depth.min(2.0) * dt;
                let damp = (1.0 / (1.0 + sw.drag.max(0.0) * dt)).clamp(0.0, 1.0);
                vel *= damp;
            }
        }

        let shape = self.current_shape();
        self.depenetrate(&mut world, &shape, dt);

        let mut disp = vel * dt;
        let mut stepped_up = false;
        let horiz = Vec3::new(disp.x, 0.0, disp.z);
        if self.grounded && horiz.length_squared() > 1e-8 && self.settings.max_step_height > 0.0 {
            let filt = &self.settings.filter;
            if let Some(hit) = world.shape_cast(&shape, self.position, Quat::IDENTITY, horiz, filt) {
                if hit.normal.y < min_up_cos {
                    let step = Vec3::new(0.0, self.settings.max_step_height + 0.02, 0.0);
                    let up_hit = world.shape_cast(
                        &shape, self.position, Quat::IDENTITY, step, &self.settings.filter,
                    );
                    if up_hit.map(|u| u.t > 0.95).unwrap_or(true) {
                        let raised = self.position + step;
                        let h_len = horiz.length();
                        let h_dir = horiz / h_len;
                        // Probe past the lip so the capsule lands on the tread, not the corner.
                        let step_horiz = h_dir * h_len.max(self.settings.radius * 0.5);
                        let fwd_hit = world.shape_cast(
                            &shape, raised, Quat::IDENTITY, step_horiz, &self.settings.filter,
                        );
                        let move_frac = match fwd_hit {
                            Some(fh) => (fh.t - 0.01).max(0.0),
                            None => 1.0,
                        };
                        let moved = raised + step_horiz * move_frac;
                        let down = Vec3::new(0.0, -step.y - 0.02, 0.0);
                        if let Some(dh) = world.shape_cast(
                            &shape, moved, Quat::IDENTITY, down, &self.settings.filter,
                        ) {
                            if dh.normal.y >= min_up_cos && dh.t < 0.95 {
                                let landing = moved + down * (dh.t - 0.002).max(0.0);
                                if landing.y > self.position.y + 0.02 {
                                    self.position = landing;
                                    disp.x = 0.0;
                                    disp.z = 0.0;
                                    stepped_up = true;
                                }
                            }
                        }
                    }
                }
            }
        }

        // Iterative sweep-and-slide with dynamic body pushing.
        let mut rem = disp;
        let mut hit_ground = false;
        let mut ground_n = Vec3::Y;
        let mut ground_b = BodyId::INVALID;
        for _ in 0..4 {
            let rem_len = rem.length();
            if rem_len < 1e-6 {
                break;
            }
            let filt = &self.settings.filter;
            let Some(hit) = world.shape_cast(&shape, self.position, Quat::IDENTITY, rem, filt) else {
                self.position += rem;
                break;
            };
            let skin_t = (self.settings.skin / rem_len).min(hit.t);
            let move_t = (hit.t - skin_t).max(0.0);
            self.position += rem * move_t;
            // One that stands exactly on something would find it again in every direction, and never move.
            let gap = -(rem * (hit.t - move_t)).dot(hit.normal);
            self.position += hit.normal * (CLEAR - gap).clamp(0.0, CLEAR);

            // Push dynamic bodies based on character mass, push strength, and contact speed.
            let mut body_is_light_dyn = false;
            if world.bodies.is_valid(hit.body)
                && world.bodies.kind[hit.body.index as usize] == BodyKind::Dynamic as u8
            {
                let cm = self.settings.mass.max(1.0);
                let bm = world.mass(hit.body).unwrap_or(1.0).max(0.05);
                let push_dir = (-hit.normal).normalize_or(rem.normalize());
                let bv = world.linear_velocity(hit.body).unwrap_or(Vec3::ZERO);
                let rel_v = (vel - bv).dot(push_dir);
                let max_imp = self.settings.push_strength.max(0.0) * dt;
                // Transfer enough momentum to match walking speed without launching light debris.
                let want_dv = (vel.dot(push_dir) + 0.25 - bv.dot(push_dir)).max(0.0);
                let raw_imp = if rel_v > 0.0 { rel_v * (cm * bm / (cm + bm)) } else { 0.0 };
                let imp_mag = raw_imp.max(want_dv * bm).min(max_imp);
                if imp_mag > 0.0 {
                    world.apply_impulse_at(hit.body, push_dir * imp_mag, hit.point);
                }
                if bm > cm * 0.5 && rel_v > 0.0 {
                    let recoil = (imp_mag / cm).min(rel_v);
                    vel -= push_dir * recoil;
                }
                body_is_light_dyn = bm < cm * 0.5 && hit.normal.y < min_up_cos;
            }

            if hit.normal.y >= min_up_cos {
                hit_ground = true;
                ground_n = hit.normal;
                ground_b = hit.body;
            }
            rem = rem * (1.0 - move_t);
            if !body_is_light_dyn {
                let vn = rem.dot(hit.normal);
                if vn < 0.0 {
                    rem -= hit.normal * vn;
                }
                let v_dot = vel.dot(hit.normal);
                if v_dot < 0.0 {
                    vel -= hit.normal * v_dot;
                }
            }
        }

        // Ground snap sticks character cleanly when walking down ramps/stairs.
        if !hit_ground && self.grounded && vel.y <= 0.1 && !in_water && self.settings.ground_snap > 0.0 {
            let snap = Vec3::new(0.0, -self.settings.ground_snap, 0.0);
            let filt = &self.settings.filter;
            if let Some(sh) = world.shape_cast(&shape, self.position, Quat::IDENTITY, snap, filt) {
                if sh.normal.y >= min_up_cos {
                    self.position += snap * (sh.t - CLEAR / self.settings.ground_snap);
                    hit_ground = true;
                    ground_n = sh.normal;
                    ground_b = sh.body;
                    vel.y = 0.0;
                }
            }
        }

        // Probe slightly downward if still checking groundedness.
        if !hit_ground && !in_water {
            let probe = Vec3::new(0.0, -0.05, 0.0);
            let filt = &self.settings.filter;
            if let Some(ph) = world.shape_cast(&shape, self.position, Quat::IDENTITY, probe, filt) {
                if ph.normal.y >= min_up_cos {
                    hit_ground = true;
                    ground_n = ph.normal;
                    ground_b = ph.body;
                }
            }
        }

        self.grounded = hit_ground;
        self.ground_normal = ground_n;
        self.ground_body = ground_b;
        self.velocity = vel;
        if self.grounded && ground_b.is_valid() {
            self.last_platform_pos = world.position(ground_b).unwrap_or(Vec3::ZERO);
            self.last_platform_rot = world.rotation(ground_b).unwrap_or(Quat::IDENTITY);
        }
        self.result(stepped_up, in_water)
    }

    fn depenetrate(&mut self, world: &mut Ground, shape: &Shape, dt: f32) {
        let mut overlaps = Vec::new();
        let mut manifolds = Vec::new();
        let cm = self.settings.mass.max(1.0);
        let max_self_push = (self.settings.radius * 0.6).max(0.05);
        let mut pushed_self = 0.0f32;
        for _ in 0..4 {
            world.overlap_shape(shape, self.position, Quat::IDENTITY, &self.settings.filter, &mut overlaps);
            if overlaps.is_empty() {
                break;
            }
            let mut moved = false;
            for &bid in &overlaps {
                let i = bid.index as usize;
                let si = world.bodies.shape[i];
                let Some(sb) = world.shape(si).cloned() else { continue };
                let is_dyn = world.bodies.kind[i] == BodyKind::Dynamic as u8;
                let bm = if is_dyn { world.mass(bid).unwrap_or(1.0).max(0.05) } else { f32::INFINITY };
                let bpos = world.bodies.pos(i);
                let brot = world.bodies.rot(i);
                manifolds.clear();
                crate::collide::collide_shapes(
                    shape, self.position, Quat::IDENTITY,
                    &sb, bpos, brot,
                    0.0, &mut manifolds,
                );
                for m in &manifolds {
                    for cp in &m.points[..m.count] {
                        if cp.separation < 0.0 {
                            let depth = (-cp.separation + 0.002).min(0.5);
                            if is_dyn && bm < cm * 0.8 {
                                // Push light loose debris away instead of shooting the walker off.
                                let frac = (cm / (cm + bm)).clamp(0.5, 0.95);
                                let push_b = m.normal * (depth * frac);
                                world.set_transform(bid, bpos + push_b, brot);
                                let imp_mag = (depth * 4.0 * bm)
                                    .min(self.settings.push_strength.max(0.0) * dt);
                                if imp_mag > 0.0 {
                                    world.apply_impulse_at(bid, m.normal * imp_mag, cp.point_b);
                                }
                                let rem_self = (depth * (1.0 - frac)).min(max_self_push - pushed_self);
                                if rem_self > 0.0 && m.normal.y.abs() < 0.8 {
                                    self.position -= m.normal * rem_self;
                                    pushed_self += rem_self;
                                }
                                moved = true;
                            } else if is_dyn {
                                let step = depth.min(max_self_push - pushed_self);
                                if step > 0.0 {
                                    self.position -= m.normal * step;
                                    pushed_self += step;
                                    moved = true;
                                }
                            } else {
                                // `m.normal` points from character A toward obstacle B, so push opposite.
                                self.position += m.normal * (cp.separation - 0.002);
                                moved = true;
                            }
                        }
                    }
                }
            }
            if !moved { break; }
        }
    }

    fn result(&self, stepped_up: bool, in_water: bool) -> CharacterMoveResult {
        CharacterMoveResult {
            position: self.position,
            velocity: self.velocity,
            grounded: self.grounded,
            ground_normal: self.ground_normal,
            ground_body: self.ground_body,
            crouching: self.crouching,
            stepped_up,
            in_water,
        }
    }
}

/// Metres that always stay between it and what it stands on or slides along.
const CLEAR: f32 = 0.003;

#[cfg(test)]
mod big_floor {
    use super::*;
    use crate::*;

    #[test]
    fn walks_when_it_starts_exactly_on_the_floor() {
        let mut world = World::new(WorldSettings::default());
        let floor = world.add_shape(Shape::Box { half: Vec3::new(30.0, 0.5, 30.0) });
        world.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let settings = CharacterSettings::default();
        let feet = settings.standing_half_height + settings.radius;
        let mut man = CharacterController::new(settings, Vec3::new(0.0, feet, 0.0));
        let mut heights = Vec::new();
        for _ in 0..60 {
            man.move_character(&mut world, Vec3::new(2.0, man.velocity.y - 9.81 / 60.0, 0.0), 1.0 / 60.0, None);
            heights.push(man.position.y - feet);
        }
        assert!((man.position.x - 2.0).abs() < 0.03, "went {}", man.position.x);
        let (low, high) = heights[5..].iter().fold((1.0f32, -1.0f32), |a, h| (a.0.min(*h), a.1.max(*h)));
        assert!(high - low < 0.002 && low > -0.001 && high < 0.01, "from {low} to {high}");
    }

    #[test]
    fn walks_on_floors_of_any_size() {
        for half in [0.6, 5.0, 20.0, 100.0, 800.0] {
            for thick in [0.05, 0.5, 5.0] {
                let mut world = World::new(WorldSettings::default());
                let floor = world.add_shape(Shape::Box { half: Vec3::new(half, thick, half) });
                let at = Vec3::new(0.0, -thick, 0.0);
                world.add_body(BodyDesc::static_body(floor, at)).unwrap();
                let start = Vec3::new(-half * 0.3, 1.2, half * 0.2);
                let mut man = CharacterController::new(CharacterSettings::default(), start);
                let way = Vec3::new(0.6, 0.0, -0.8) * (half * 0.4).min(3.0);
                for _ in 0..60 {
                    man.move_character(&mut world, Vec3::new(way.x, man.velocity.y - 9.81 / 60.0, way.z), 1.0 / 60.0, None);
                }
                let s = &man.settings;
                let feet = man.position.y - s.standing_half_height - s.radius;
                let went = Vec3::new(man.position.x - start.x, 0.0, man.position.z - start.z);
                assert!(man.grounded && feet.abs() < 0.03, "half {half}, thick {thick}: grounded {}, feet {feet}", man.grounded);
                assert!((went - way).length() < 0.06, "half {half}, thick {thick}: went {went:?} instead of {way:?}");
            }
        }
    }

    /// One wrong contact in a hundred thousand is a player who falls out of the world.
    #[test]
    fn never_falls_through_however_far_it_walks() {
        let mut rng = aero_math::Rng::new(5);
        for half in [8.0, 100.0, 1000.0, 4000.0] {
            let mut world = World::new(WorldSettings::default());
            let floor = world.add_shape(Shape::Box { half: Vec3::new(half, 0.5, half) });
            world.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
            for walk in 0..25 {
                let start = Vec3::new(rng.range(-0.5, 0.5) * half, 0.9 + rng.range(0.0, 1.0), rng.range(-0.5, 0.5) * half);
                let mut man = CharacterController::new(CharacterSettings::default(), start);
                let way = Vec3::new(rng.range(-1.0, 1.0), 0.0, rng.range(-1.0, 1.0)).normalize_or(Vec3::X) * rng.range(0.5, 9.0);
                for tick in 0..900 {
                    let is_out = man.position.x.abs().max(man.position.z.abs()) > half - 1.0;
                    if is_out {
                        break;
                    }
                    let before = man.position;
                    man.move_character(&mut world, Vec3::new(way.x, man.velocity.y - 9.81 / 60.0, way.z), 1.0 / 60.0, None);
                    let feet = man.position.y - 0.9;
                    assert!(feet > -0.02, "half {half}, walk {walk}, tick {tick}: {before:?} -> {:?}", man.position);
                }
            }
        }
    }

    #[test]
    fn pushes_by_mass_and_strength_and_is_not_shot_away() {
        let mut world = World::new(WorldSettings::default());
        let pool = aero_jobs::Pool::new(1);
        let floor = world.add_shape(Shape::Box { half: Vec3::new(30.0, 0.5, 30.0) });
        world.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let bx = world.add_shape(Shape::Box { half: Vec3::splat(0.4) });
        let mut light_d = BodyDesc::dynamic(bx, Vec3::new(1.0, 0.4, 0.0));
        light_d.mass_override = 8.0;
        let light = world.add_body(light_d).unwrap();
        let mut heavy_d = BodyDesc::dynamic(bx, Vec3::new(1.0, 0.4, 3.0));
        heavy_d.mass_override = 1000.0;
        let heavy = world.add_body(heavy_d).unwrap();
        let s = CharacterSettings { mass: 75.0, push_strength: 650.0, ..CharacterSettings::default() };
        let mut m_light = CharacterController::new(s, Vec3::new(0.0, 0.9, 0.0));
        let mut m_heavy = CharacterController::new(s, Vec3::new(0.0, 0.9, 3.0));
        for _ in 0..45 {
            m_light.move_character(&mut world, Vec3::new(3.0, -0.5, 0.0), 1.0 / 60.0, None);
            m_heavy.move_character(&mut world, Vec3::new(3.0, -0.5, 0.0), 1.0 / 60.0, None);
            world.step(&pool, 1.0 / 60.0);
        }
        let lx = world.position(light).unwrap().x;
        let hx = world.position(heavy).unwrap().x;
        assert!(lx > hx + 0.3, "light crate should move farther than boulder: light={lx} heavy={hx}");
        assert!(m_light.position.x > 0.5 && m_light.position.x < 5.0, "walker shot away: {:?}", m_light.position);
        // Overlapping a flying light pebble must not launch the walker away.
        let pebble_s = world.add_shape(Shape::Box { half: Vec3::splat(0.25) });
        let mut pd = BodyDesc::dynamic(pebble_s, m_light.position);
        pd.mass_override = 1.0;
        let _peb = world.add_body(pd).unwrap();
        let before = m_light.position;
        m_light.move_character(&mut world, Vec3::ZERO, 1.0 / 60.0, None);
        assert!((m_light.position - before).length() < 0.25, "pebble launched walker");
    }
}

#[cfg(test)]
mod speed {
    use super::*;
    use crate::*;

    /// Animations and sounds go by the speed that it says.
    #[test]
    fn says_the_speed_that_it_has() {
        let mut world = World::new(WorldSettings::default());
        let floor = world.add_shape(Shape::Box { half: Vec3::new(1000.0, 0.5, 1000.0) });
        world.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let mut man = CharacterController::new(CharacterSettings::default(), Vec3::new(0.0, 0.9, 12.0));
        for tick in 0..300 {
            let before = man.position;
            man.move_character(&mut world, Vec3::new(0.0, man.velocity.y - 9.81 / 60.0, -6.8), 1.0 / 60.0, None);
            let real = (man.position - before) * 60.0;
            assert!(tick < 5 || (real.z - man.velocity.z).abs() < 0.2, "tick {tick}: {real:?} but says {:?}, normal {:?}", man.velocity, man.ground_normal);
        }
    }
}
