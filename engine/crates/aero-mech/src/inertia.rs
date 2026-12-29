//! Walkers with `momentum`: speed that hills, wind, water, blasts and slippery ground give and take.
use crate::Mechanics;
use aero_math::{Ray, Vec3};
use aero_physics::{CharacterController, QueryFilter, SwimState};
use aero_script::Momentum;

/// From this speed on, feet lose the ground where it falls away.
const FLIES_OFF: f32 = 7.5;
/// How fast legs change a speed, in metres per second each second.
const LEGS: f32 = 34.0;
const STOPS: f32 = 15.0;

/// What is around a walker in this tick.
#[derive(Clone, Copy)]
pub(crate) struct Around {
    pub own: Momentum,
    pub wind: Vec3,
    /// Of what it stands on: 1 is dry floor, 0.05 ice.
    pub holds: f32,
    /// What moves it along when it jumps off.
    pub carrier: Vec3,
}

pub(crate) type Swims = Option<(u32, SwimState, Vec3, f32)>;

impl Mechanics {
    pub(crate) fn around_walker(&self, own: Momentum, one: &CharacterController) -> Around {
        let level = Vec3::new(self.last_wind.x, 0.0, self.last_wind.z);
        let mut wind = self.last_wind;
        if level.length() > 3.0 && own.wind > 0.0 {
            // Gusts, and the quiet behind walls.
            let t = self.sim_time;
            wind *= 1.0 + 0.35 * aero_math::sin(t * 0.9) * aero_math::sin(t * 2.3 + 1.0);
            let filter = QueryFilter { include_dynamic: false, ..QueryFilter::default() };
            let ray = Ray { origin: one.position, direction: -level.normalize_or(Vec3::X) };
            if self.phys.raycast(&ray, 5.0, &filter).is_some() {
                wind *= 0.2;
            }
        }
        let ground = one.ground_body;
        let (mut holds, mut carrier) = (1.0, Vec3::ZERO);
        if one.grounded && ground.is_valid() && self.phys.is_valid(ground) {
            let i = ground.index as usize;
            holds = (self.phys.bodies.friction[i] / 0.6).clamp(0.04, 1.3);
            carrier = self.phys.bodies.vel(i);
        }
        Around { own, wind, holds, carrier }
    }
}

fn level(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// The next speed of a walker with momentum, and whether it jumps. `pulls` is what forces add each second.
pub(crate) fn carried(one: &mut CharacterController, a: &Around, wish: Vec3, jump: f32, flies: bool, swims: Swims, pulls: Vec3, gravity: f32, dt: f32) -> (Vec3, bool) {
    let (m, v) = (&a.own, one.velocity);
    let in_water = swims.is_some_and(|s| s.1.in_water);
    let jumps = jump > 0.0 && (one.grounded || flies || in_water);
    if flies {
        let mut out = v + (wish + a.wind * (0.3 * m.wind) - v) * (4.0 * dt).min(1.0) + pulls * dt;
        if jumps {
            out.y = jump;
        }
        return (out, jumps);
    }
    let (flow, part) = swims.map_or((Vec3::ZERO, 0.0), |s| (s.2, s.3));
    let blows = a.wind - v;
    let blown = blows * (blows.length().min(80.0) * 0.005 * m.wind * (1.0 - part));
    // Already at the knees a stream pulls.
    let mut to = level(wish) * (1.0 - 0.45 * part) + level(flow) * (part.max(0.0).sqrt() * m.water);
    let mut h = level(v);
    let mut out_y = v.y - gravity * dt + pulls.y * dt;
    let speed = h.length();
    one.settings.ground_snap = if speed > FLIES_OFF { 0.0 } else { 0.25 };
    if in_water {
        h += (to - h) * (3.0 * dt).min(1.0) + level(pulls) * dt;
        if let Some((_, SwimState { buoyancy, drag, .. }, ..)) = swims {
            // As fast as it wants: the drag is still to come.
            h *= 1.0 + drag * dt;
            if buoyancy == 0.0 {
                out_y = wish.y * (1.0 + drag * dt);
            }
        }
    } else if one.grounded {
        // Which way is down, by how much it pulls.
        let n = one.ground_normal;
        let down = level(n) * n.y.max(0.0);
        let grip = m.grip * a.holds * (gravity / 9.81).clamp(0.1, 1.5);
        let wished = to.length();
        if wished > 0.1 {
            let up = -to.dot(down) / wished;
            to = to * (1.0 - (up * 0.9 * m.slope).clamp(0.0, 0.6)) + level(blown) * 0.25;
        }
        let wished = to.length();
        let slides = m.slide != 0 && speed > 1.5;
        let pushed = down * (gravity * m.slope) + level(blown) + level(pulls);
        // Shoes hold whoever stands, up to a point. Wind takes hold high up, so a storm needs less than a slope does.
        let push = pushed + level(blown) * 0.6;
        let over = push.length() - 5.2 * grip;
        let stays = wished < 0.1 && speed < 0.6 && !slides && over < 0.0;
        if wished < 0.1 && over > 0.0 {
            // More than they hold makes it stagger along, as legs that only brake would always win.
            to = push.normalize_or(Vec3::ZERO) * (over * 0.5);
        }
        if !stays {
            h += pushed * dt;
        }
        let along = if wished > 0.1 { h.dot(to) / wished } else { 0.0 };
        if slides {
            let now = h.length().max(1e-3);
            let way = if wished > 0.1 { (h / now + to / wished * (1.6 * dt)).normalize_or(h / now) } else { h / now };
            h = way * (now - (0.7 * grip + 0.04 * now) * dt).max(0.0);
        } else if wished > 0.1 && along > wished {
            // Faster than its legs, and going there anyway: that wears off slowly.
            let way = to / wished;
            let (side, more) = (h - way * along, along - wished);
            h = way * (wished + (more - (0.6 * more + 0.8) * grip * dt).max(0.0)) + side * (1.0 - (10.0 * grip * dt).min(1.0));
        } else {
            let missing = to - h;
            let most = if wished > 0.1 { LEGS } else { STOPS } * grip * dt;
            h += if missing.length() > most { missing.normalize_or(Vec3::ZERO) * most } else { missing };
        }
    } else {
        // In the air it only leans, and never gets faster by that than it could run.
        h += (level(blown) + level(pulls)) * dt;
        out_y += blown.y * dt;
        let wished = to.length();
        if wished > 0.1 {
            let way = to / wished;
            let most = h.length().max(wished);
            h += way * (wished - h.dot(way)).clamp(0.0, 34.0 * m.air * dt);
            let now = h.length();
            if now > most {
                h *= most / now;
            }
        }
    }
    let now = h.length();
    if now > m.most {
        h *= m.most / now;
    }
    if jumps {
        // A ramp throws whoever runs up it, and a lift whoever jumps in it.
        out_y = jump + (v.y * 0.5).max(0.0) + a.carrier.y.max(0.0);
        h += level(a.carrier);
    }
    (Vec3::new(h.x, out_y, h.z), jumps)
}
