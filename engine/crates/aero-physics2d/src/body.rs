//! Structure-of-arrays storage for 2D rigid bodies.

use crate::types::{clean_f32, clean_nonneg, clean_vec2, BodyId2D, BodyKind2D, Material2D, ShapeId2D};
use aero_math::{sin_cos, Vec2};

pub const FLAG_SENSOR: u8 = 1 << 0;
pub const FLAG_CCD: u8 = 1 << 1;
pub const FLAG_ASLEEP: u8 = 1 << 2;

#[derive(Clone, Copy, Debug)]
pub struct BodyDesc2D {
    pub kind: BodyKind2D,
    pub shape: ShapeId2D,
    pub position: Vec2,
    pub angle: f32,
    pub linear_velocity: Vec2,
    pub angular_velocity: f32,
    pub density: f32,
    pub mass_override: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub gravity_scale: f32,
    pub fixed_rotation: bool,
    pub material: Material2D,
    pub layer: u32,
    pub mask: u32,
    pub is_sensor: bool,
    pub is_ccd: bool,
    pub allow_sleep: bool,
    pub ignore_group: u32,
}

impl BodyDesc2D {
    pub fn dynamic(shape: ShapeId2D, position: Vec2) -> Self {
        Self {
            kind: BodyKind2D::Dynamic,
            shape,
            position,
            angle: 0.0,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.0,
            density: 1.0,
            mass_override: 0.0,
            linear_damping: 0.01,
            angular_damping: 0.02,
            gravity_scale: 1.0,
            fixed_rotation: false,
            material: Material2D::default(),
            layer: 1,
            mask: u32::MAX,
            is_sensor: false,
            is_ccd: false,
            allow_sleep: true,
            ignore_group: 0,
        }
    }
    pub fn static_body(shape: ShapeId2D, position: Vec2) -> Self {
        Self { kind: BodyKind2D::Static, density: 0.0, ..Self::dynamic(shape, position) }
    }
    pub fn kinematic(shape: ShapeId2D, position: Vec2) -> Self {
        Self {
            kind: BodyKind2D::Kinematic,
            density: 0.0,
            allow_sleep: false,
            ..Self::dynamic(shape, position)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct BodyStore2D {
    pub alive: Vec<bool>,
    pub gen: Vec<u32>,
    pub kind: Vec<u8>,
    pub flags: Vec<u8>,
    pub allow_sleep: Vec<bool>,
    pub free_list: Vec<u32>,

    pub px: Vec<f32>, pub py: Vec<f32>,
    pub angle: Vec<f32>, pub cos: Vec<f32>, pub sin: Vec<f32>,
    pub vx: Vec<f32>, pub vy: Vec<f32>, pub w: Vec<f32>,
    pub fx: Vec<f32>, pub fy: Vec<f32>, pub torque: Vec<f32>,
    pub dpx: Vec<f32>, pub dpy: Vec<f32>, pub da: Vec<f32>,
    pub inv_mass: Vec<f32>, pub inv_inertia: Vec<f32>,
    pub linear_damping: Vec<f32>, pub angular_damping: Vec<f32>, pub gravity_scale: Vec<f32>,
    pub friction: Vec<f32>, pub restitution: Vec<f32>,
    pub rolling_res: Vec<f32>, pub surface_speed: Vec<f32>,
    pub layer: Vec<u32>, pub mask: Vec<u32>, pub ignore_group: Vec<u32>,
    pub shape: Vec<ShapeId2D>, pub proxy: Vec<u32>,
    pub sleep_timer: Vec<f32>, pub island: Vec<u32>,
}

impl BodyStore2D {
    pub fn len(&self) -> usize { self.alive.len() }
    pub fn is_valid(&self, id: BodyId2D) -> bool {
        let i = id.index as usize;
        i < self.alive.len() && self.alive[i] && self.gen[i] == id.gen
    }
    #[inline] pub fn pos(&self, i: usize) -> Vec2 { Vec2::new(self.px[i], self.py[i]) }
    #[inline] pub fn vel(&self, i: usize) -> Vec2 { Vec2::new(self.vx[i], self.vy[i]) }
    #[inline] pub fn is_dynamic(&self, i: usize) -> bool {
        self.kind[i] == BodyKind2D::Dynamic as u8 && self.inv_mass[i] > 0.0
    }
    #[inline] pub fn is_asleep(&self, i: usize) -> bool { (self.flags[i] & FLAG_ASLEEP) != 0 }
    #[inline] pub fn is_sensor(&self, i: usize) -> bool { (self.flags[i] & FLAG_SENSOR) != 0 }
    #[inline] pub fn is_ccd(&self, i: usize) -> bool { (self.flags[i] & FLAG_CCD) != 0 }

    pub fn wake(&mut self, i: usize) { self.flags[i] &= !FLAG_ASLEEP; self.sleep_timer[i] = 0.0; }
    pub fn sleep(&mut self, i: usize) {
        self.flags[i] |= FLAG_ASLEEP;
        self.vx[i] = 0.0; self.vy[i] = 0.0; self.w[i] = 0.0;
        self.dpx[i] = 0.0; self.dpy[i] = 0.0; self.da[i] = 0.0;
        self.fx[i] = 0.0; self.fy[i] = 0.0; self.torque[i] = 0.0;
    }

    pub fn alloc(&mut self, d: &BodyDesc2D, inv_m: f32, inv_i: f32, proxy: u32) -> BodyId2D {
        let p = clean_vec2(d.position);
        let a = clean_f32(d.angle, 0.0);
        let (s, c) = sin_cos(a);
        let v = clean_vec2(d.linear_velocity);
        let w = clean_f32(d.angular_velocity, 0.0);
        let mat = d.material.sanitize();
        let mut fl = 0u8;
        if d.is_sensor { fl |= FLAG_SENSOR; }
        if d.is_ccd { fl |= FLAG_CCD; }
        let idx = if let Some(slot) = self.free_list.pop() {
            let i = slot as usize;
            self.alive[i] = true; self.gen[i] = self.gen[i].wrapping_add(1);
            self.kind[i] = d.kind as u8; self.flags[i] = fl; self.allow_sleep[i] = d.allow_sleep;
            self.px[i] = p.x; self.py[i] = p.y; self.angle[i] = a; self.cos[i] = c; self.sin[i] = s;
            self.vx[i] = v.x; self.vy[i] = v.y; self.w[i] = w;
            self.fx[i] = 0.0; self.fy[i] = 0.0; self.torque[i] = 0.0;
            self.dpx[i] = 0.0; self.dpy[i] = 0.0; self.da[i] = 0.0;
            self.inv_mass[i] = inv_m; self.inv_inertia[i] = inv_i;
            self.linear_damping[i] = clean_nonneg(d.linear_damping, 0.01);
            self.angular_damping[i] = clean_nonneg(d.angular_damping, 0.02);
            self.gravity_scale[i] = clean_f32(d.gravity_scale, 1.0);
            self.friction[i] = mat.friction; self.restitution[i] = mat.restitution;
            self.rolling_res[i] = mat.rolling_resistance; self.surface_speed[i] = mat.surface_speed;
            self.layer[i] = d.layer; self.mask[i] = d.mask; self.ignore_group[i] = d.ignore_group;
            self.shape[i] = d.shape; self.proxy[i] = proxy;
            self.sleep_timer[i] = 0.0; self.island[i] = u32::MAX;
            slot
        } else {
            let slot = self.alive.len() as u32;
            self.alive.push(true); self.gen.push(1);
            self.kind.push(d.kind as u8); self.flags.push(fl); self.allow_sleep.push(d.allow_sleep);
            self.px.push(p.x); self.py.push(p.y); self.angle.push(a); self.cos.push(c); self.sin.push(s);
            self.vx.push(v.x); self.vy.push(v.y); self.w.push(w);
            self.fx.push(0.0); self.fy.push(0.0); self.torque.push(0.0);
            self.dpx.push(0.0); self.dpy.push(0.0); self.da.push(0.0);
            self.inv_mass.push(inv_m); self.inv_inertia.push(inv_i);
            self.linear_damping.push(clean_nonneg(d.linear_damping, 0.01));
            self.angular_damping.push(clean_nonneg(d.angular_damping, 0.02));
            self.gravity_scale.push(clean_f32(d.gravity_scale, 1.0));
            self.friction.push(mat.friction); self.restitution.push(mat.restitution);
            self.rolling_res.push(mat.rolling_resistance); self.surface_speed.push(mat.surface_speed);
            self.layer.push(d.layer); self.mask.push(d.mask); self.ignore_group.push(d.ignore_group);
            self.shape.push(d.shape); self.proxy.push(proxy);
            self.sleep_timer.push(0.0); self.island.push(u32::MAX);
            slot
        };
        BodyId2D { index: idx, gen: self.gen[idx as usize] }
    }
}
