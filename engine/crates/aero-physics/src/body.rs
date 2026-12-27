//! Structure-of-arrays storage for rigid bodies and descriptors.

use crate::types::{
    clean_f32, clean_nonneg, clean_quat, clean_vec3, BodyId, BodyKind, Material, ShapeId,
};
use aero_math::{Quat, Vec3};

pub const FLAG_SENSOR: u8 = 1 << 0;
pub const FLAG_CCD: u8 = 1 << 1;
pub const FLAG_ASLEEP: u8 = 1 << 2;

/// Parameters used when inserting a new rigid body into a `World`.
#[derive(Clone, Copy, Debug)]
pub struct BodyDesc {
    pub kind: BodyKind,
    pub shape: ShapeId,
    pub position: Vec3,
    pub rotation: Quat,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
    /// Material density in kg/m^3 for dynamic bodies.
    pub density: f32,
    /// Optional explicit mass override (if > 0). Scales shape inertia proportionally.
    pub mass_override: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub gravity_scale: f32,
    pub material: Material,
    pub layer: u32,
    pub mask: u32,
    pub is_sensor: bool,
    pub is_ccd: bool,
    /// Non-zero matching values suppress collisions between bodies (e.g. ragdoll bones).
    pub ignore_group: u32,
    /// Bitmask locking translation/rotation (unused in general 3D; kept at 0).
    pub allow_sleep: bool,
}

impl BodyDesc {
    pub fn dynamic(shape: ShapeId, position: Vec3) -> Self {
        Self {
            kind: BodyKind::Dynamic,
            shape,
            position,
            rotation: Quat::IDENTITY,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            density: 1000.0,
            mass_override: 0.0,
            linear_damping: 0.02,
            angular_damping: 0.05,
            gravity_scale: 1.0,
            material: Material::default(),
            layer: 1,
            mask: u32::MAX,
            is_sensor: false,
            is_ccd: false,
            ignore_group: 0,
            allow_sleep: true,
        }
    }

    pub fn static_body(shape: ShapeId, position: Vec3) -> Self {
        Self {
            kind: BodyKind::Static,
            density: 0.0,
            allow_sleep: true,
            ..Self::dynamic(shape, position)
        }
    }

    pub fn kinematic(shape: ShapeId, position: Vec3) -> Self {
        Self {
            kind: BodyKind::Kinematic,
            density: 0.0,
            allow_sleep: false,
            ..Self::dynamic(shape, position)
        }
    }
}

/// Structure-of-arrays container holding every body's hot simulation state.
#[derive(Clone, Debug, Default)]
pub struct BodyStore {
    pub alive: Vec<bool>,
    pub gen: Vec<u32>,
    pub kind: Vec<u8>,
    pub flags: Vec<u8>,
    pub allow_sleep: Vec<bool>,
    pub free_list: Vec<u32>,

    pub px: Vec<f32>, pub py: Vec<f32>, pub pz: Vec<f32>,
    pub qx: Vec<f32>, pub qy: Vec<f32>, pub qz: Vec<f32>, pub qw: Vec<f32>,
    pub vx: Vec<f32>, pub vy: Vec<f32>, pub vz: Vec<f32>,
    pub wx: Vec<f32>, pub wy: Vec<f32>, pub wz: Vec<f32>,
    pub fx: Vec<f32>, pub fy: Vec<f32>, pub fz: Vec<f32>,
    pub tx: Vec<f32>, pub ty: Vec<f32>, pub tz: Vec<f32>,

    /// Per-step displacement scratch arrays used by TGS soft constraint updates.
    pub dpx: Vec<f32>, pub dpy: Vec<f32>, pub dpz: Vec<f32>,
    pub dqx: Vec<f32>, pub dqy: Vec<f32>, pub dqz: Vec<f32>,

    /// Pseudo-velocity buffers for split-impulse positional correction (discarded each step).
    pub pvx: Vec<f32>, pub pvy: Vec<f32>, pub pvz: Vec<f32>,
    pub pwx: Vec<f32>, pub pwy: Vec<f32>, pub pwz: Vec<f32>,

    /// Center of mass offset in local shape space.
    pub lcx: Vec<f32>, pub lcy: Vec<f32>, pub lcz: Vec<f32>,

    pub inv_mass: Vec<f32>,
    pub inv_ix: Vec<f32>, pub inv_iy: Vec<f32>, pub inv_iz: Vec<f32>,
    /// Symmetric world-space inverse inertia tensor for the current step.
    pub ixx: Vec<f32>, pub iyy: Vec<f32>, pub izz: Vec<f32>,
    pub ixy: Vec<f32>, pub ixz: Vec<f32>, pub iyz: Vec<f32>,

    pub linear_damping: Vec<f32>,
    pub angular_damping: Vec<f32>,
    pub gravity_scale: Vec<f32>,
    pub friction: Vec<f32>,
    pub restitution: Vec<f32>,
    pub rolling_res: Vec<f32>,
    pub mat_kind: Vec<u8>,
    pub svx: Vec<f32>, pub svy: Vec<f32>, pub svz: Vec<f32>,

    pub layer: Vec<u32>,
    pub mask: Vec<u32>,
    pub ignore_group: Vec<u32>,
    pub shape: Vec<ShapeId>,
    pub proxy: Vec<u32>,
    pub sleep_timer: Vec<f32>,
    /// Where the body was when it last got away from its place, how it was turned, and the seconds since.
    pub still: Vec<[f32; 8]>,
    pub island: Vec<u32>,
    pub user_data: Vec<u64>,
    /// Awake dynamic and kinematic body indices maintained in O(1) (rebuilt on load).
    pub(crate) awake_list: Vec<u32>,
    pub(crate) awake_pos: Vec<u32>,
    /// What came, went, fell asleep, woke up or was put elsewhere since the last search for pairs.
    pub(crate) changed: Vec<u32>,
    pub(crate) is_all_changed: bool,
}

impl BodyStore {
    pub fn len(&self) -> usize {
        self.alive.len()
    }

    pub fn is_valid(&self, id: BodyId) -> bool {
        let i = id.index as usize;
        i < self.alive.len() && self.alive[i] && self.gen[i] == id.gen
    }

    #[inline]
    pub fn pos(&self, i: usize) -> Vec3 {
        Vec3::new(self.px[i], self.py[i], self.pz[i])
    }

    #[inline]
    pub fn rot(&self, i: usize) -> Quat {
        Quat::new(self.qx[i], self.qy[i], self.qz[i], self.qw[i])
    }

    #[inline]
    pub fn vel(&self, i: usize) -> Vec3 {
        Vec3::new(self.vx[i], self.vy[i], self.vz[i])
    }

    #[inline]
    pub fn ang_vel(&self, i: usize) -> Vec3 {
        Vec3::new(self.wx[i], self.vy_zero(i), self.wz[i])
    }

    #[inline]
    fn vy_zero(&self, i: usize) -> f32 {
        self.wy[i]
    }

    #[inline]
    pub fn is_dynamic(&self, i: usize) -> bool {
        self.kind[i] == BodyKind::Dynamic as u8 && self.inv_mass[i] > 0.0
    }

    #[inline]
    pub fn is_asleep(&self, i: usize) -> bool {
        (self.flags[i] & FLAG_ASLEEP) != 0
    }

    #[inline]
    pub fn is_sensor(&self, i: usize) -> bool {
        (self.flags[i] & FLAG_SENSOR) != 0
    }

    #[inline]
    pub fn is_ccd(&self, i: usize) -> bool {
        (self.flags[i] & FLAG_CCD) != 0
    }

    pub fn alloc_slot(
        &mut self,
        desc: &BodyDesc,
        inv_m: f32,
        inv_i: Vec3,
        local_com: Vec3,
        proxy: u32,
    ) -> BodyId {
        let p = clean_vec3(desc.position);
        let q = clean_quat(desc.rotation);
        let v = clean_vec3(desc.linear_velocity);
        let w = clean_vec3(desc.angular_velocity);
        let mat = desc.material.sanitize();
        let mut fl = 0u8;
        if desc.is_sensor { fl |= FLAG_SENSOR; }
        if desc.is_ccd { fl |= FLAG_CCD; }
        let idx = if let Some(slot) = self.free_list.pop() {
            let i = slot as usize;
            self.alive[i] = true;
            self.gen[i] = self.gen[i].wrapping_add(1);
            self.kind[i] = desc.kind as u8;
            self.flags[i] = fl;
            self.allow_sleep[i] = desc.allow_sleep;
            self.px[i] = p.x; self.py[i] = p.y; self.pz[i] = p.z;
            self.qx[i] = q.x; self.qy[i] = q.y; self.qz[i] = q.z; self.qw[i] = q.w;
            self.vx[i] = v.x; self.vy[i] = v.y; self.vz[i] = v.z;
            self.wx[i] = w.x; self.wy[i] = w.y; self.wz[i] = w.z;
            self.fx[i] = 0.0; self.fy[i] = 0.0; self.fz[i] = 0.0;
            self.tx[i] = 0.0; self.ty[i] = 0.0; self.tz[i] = 0.0;
            self.dpx[i] = 0.0; self.dpy[i] = 0.0; self.dpz[i] = 0.0;
            self.dqx[i] = 0.0; self.dqy[i] = 0.0; self.dqz[i] = 0.0;
            self.pvx[i] = 0.0; self.pvy[i] = 0.0; self.pvz[i] = 0.0;
            self.pwx[i] = 0.0; self.pwy[i] = 0.0; self.pwz[i] = 0.0;
            self.lcx[i] = local_com.x; self.lcy[i] = local_com.y; self.lcz[i] = local_com.z;
            self.inv_mass[i] = inv_m;
            self.inv_ix[i] = inv_i.x; self.inv_iy[i] = inv_i.y; self.inv_iz[i] = inv_i.z;
            self.ixx[i] = 0.0; self.iyy[i] = 0.0; self.izz[i] = 0.0;
            self.ixy[i] = 0.0; self.ixz[i] = 0.0; self.iyz[i] = 0.0;
            self.linear_damping[i] = clean_nonneg(desc.linear_damping, 0.02);
            self.angular_damping[i] = clean_nonneg(desc.angular_damping, 0.05);
            self.gravity_scale[i] = clean_f32(desc.gravity_scale, 1.0);
            self.friction[i] = mat.friction;
            self.restitution[i] = mat.restitution;
            self.rolling_res[i] = mat.rolling_resistance;
            self.mat_kind[i] = mat.kind;
            self.svx[i] = mat.surface_velocity.x;
            self.svy[i] = mat.surface_velocity.y;
            self.svz[i] = mat.surface_velocity.z;
            self.layer[i] = desc.layer;
            self.mask[i] = desc.mask;
            self.ignore_group[i] = desc.ignore_group;
            self.shape[i] = desc.shape;
            self.proxy[i] = proxy;
            self.sleep_timer[i] = 0.0;
            self.still[i] = [f32::MAX; 8];
            self.island[i] = u32::MAX;
            self.user_data[i] = 0;
            self.awake_pos[i] = u32::MAX;
            slot
        } else {
            let slot = self.alive.len() as u32;
            self.alive.push(true);
            self.gen.push(1);
            self.kind.push(desc.kind as u8);
            self.flags.push(fl);
            self.allow_sleep.push(desc.allow_sleep);
            self.px.push(p.x); self.py.push(p.y); self.pz.push(p.z);
            self.qx.push(q.x); self.qy.push(q.y); self.qz.push(q.z); self.qw.push(q.w);
            self.vx.push(v.x); self.vy.push(v.y); self.vz.push(v.z);
            self.wx.push(w.x); self.wy.push(w.y); self.wz.push(w.z);
            self.fx.push(0.0); self.fy.push(0.0); self.fz.push(0.0);
            self.tx.push(0.0); self.ty.push(0.0); self.tz.push(0.0);
            self.dpx.push(0.0); self.dpy.push(0.0); self.dpz.push(0.0);
            self.dqx.push(0.0); self.dqy.push(0.0); self.dqz.push(0.0);
            self.pvx.push(0.0); self.pvy.push(0.0); self.pvz.push(0.0);
            self.pwx.push(0.0); self.pwy.push(0.0); self.pwz.push(0.0);
            self.lcx.push(local_com.x); self.lcy.push(local_com.y); self.lcz.push(local_com.z);
            self.inv_mass.push(inv_m);
            self.inv_ix.push(inv_i.x); self.inv_iy.push(inv_i.y); self.inv_iz.push(inv_i.z);
            self.ixx.push(0.0); self.iyy.push(0.0); self.izz.push(0.0);
            self.ixy.push(0.0); self.ixz.push(0.0); self.iyz.push(0.0);
            self.linear_damping.push(clean_nonneg(desc.linear_damping, 0.02));
            self.angular_damping.push(clean_nonneg(desc.angular_damping, 0.05));
            self.gravity_scale.push(clean_f32(desc.gravity_scale, 1.0));
            self.friction.push(mat.friction);
            self.restitution.push(mat.restitution);
            self.rolling_res.push(mat.rolling_resistance);
            self.mat_kind.push(mat.kind);
            self.svx.push(mat.surface_velocity.x);
            self.svy.push(mat.surface_velocity.y);
            self.svz.push(mat.surface_velocity.z);
            self.layer.push(desc.layer);
            self.mask.push(desc.mask);
            self.ignore_group.push(desc.ignore_group);
            self.shape.push(desc.shape);
            self.proxy.push(proxy);
            self.sleep_timer.push(0.0);
            self.still.push([f32::MAX; 8]);
            self.island.push(u32::MAX);
            self.user_data.push(0);
            self.awake_pos.push(u32::MAX);
            slot
        };
        let i = idx as usize;
        if self.is_dynamic(i) || self.kind[i] == BodyKind::Kinematic as u8 {
            self.add_awake(i);
        } else {
            self.note(i);
        }
        BodyId { index: idx, gen: self.gen[i] }
    }

    pub fn update_world_inertia(&mut self, i: usize) {
        [self.ixx[i], self.iyy[i], self.izz[i], self.ixy[i], self.ixz[i], self.iyz[i]] = self.world_inertia(i);
    }

    /// XX, YY, ZZ, XY, XZ and YZ of the inverse.
    pub(crate) fn world_inertia(&self, i: usize) -> [f32; 6] {
        if self.inv_mass[i] <= 0.0 || self.kind[i] != BodyKind::Dynamic as u8 {
            return [0.0; 6];
        }
        let m = crate::types::rotate_inertia_inv(self.rot(i), Vec3::new(self.inv_ix[i], self.inv_iy[i], self.inv_iz[i]));
        [m.x.x, m.y.y, m.z.z, m.x.y, m.x.z, m.y.z]
    }

    #[inline]
    pub fn apply_world_inv_inertia(&self, i: usize, t: Vec3) -> Vec3 {
        Vec3::new(
            self.ixx[i] * t.x + self.ixy[i] * t.y + self.ixz[i] * t.z,
            self.ixy[i] * t.x + self.iyy[i] * t.y + self.iyz[i] * t.z,
            self.ixz[i] * t.x + self.iyz[i] * t.y + self.izz[i] * t.z,
        )
    }

    /// Tells the search for pairs that this body isn't where or how it was.
    pub(crate) fn note(&mut self, i: usize) {
        if self.changed.len() > self.alive.len() + 1024 {
            self.is_all_changed = true;
            self.changed.clear();
        }
        self.changed.push(i as u32);
    }

    #[inline]
    pub(crate) fn add_awake(&mut self, i: usize) {
        if i >= self.awake_pos.len() {
            self.awake_pos.resize(self.alive.len(), u32::MAX);
        }
        if self.awake_pos[i] == u32::MAX {
            self.awake_pos[i] = self.awake_list.len() as u32;
            self.awake_list.push(i as u32);
            self.note(i);
        }
    }

    #[inline]
    pub(crate) fn remove_awake(&mut self, i: usize) {
        if i >= self.awake_pos.len() {
            return;
        }
        let pos = self.awake_pos[i];
        if pos != u32::MAX {
            let p = pos as usize;
            let last = self.awake_list.pop().unwrap();
            if p < self.awake_list.len() {
                self.awake_list[p] = last;
                self.awake_pos[last as usize] = pos;
            }
            self.awake_pos[i] = u32::MAX;
            self.note(i);
        }
    }

    pub(crate) fn rebuild_awake(&mut self) {
        self.awake_list.clear();
        self.awake_pos.clear();
        self.awake_pos.resize(self.alive.len(), u32::MAX);
        for i in 0..self.alive.len() {
            if self.alive[i]
                && ((self.is_dynamic(i) && !self.is_asleep(i))
                    || self.kind[i] == BodyKind::Kinematic as u8)
            {
                self.awake_pos[i] = self.awake_list.len() as u32;
                self.awake_list.push(i as u32);
            }
        }
        self.is_all_changed = true;
    }

    pub fn wake(&mut self, i: usize) {
        let was_asleep = (self.flags[i] & FLAG_ASLEEP) != 0;
        self.flags[i] &= !FLAG_ASLEEP;
        self.sleep_timer[i] = 0.0;
        self.still[i][7] = 0.0;
        if was_asleep && self.alive[i] && self.is_dynamic(i) {
            self.add_awake(i);
        }
    }

    /// Counts how long the body has kept to one place, whatever its speed: trembling is no way to go anywhere.
    pub(crate) fn stays(&mut self, i: usize, dt: f32) -> bool {
        const LONG: f32 = 0.35;
        let [x, y, z, qx, qy, qz, qw, _] = self.still[i];
        let (dx, dy, dz) = (self.px[i] - x, self.py[i] - y, self.pz[i] - z);
        let turn = qx * self.qx[i] + qy * self.qy[i] + qz * self.qz[i] + qw * self.qw[i];
        // One centimetre, and two degrees.
        if dx * dx + dy * dy + dz * dz < 1e-4 && turn.abs() > 0.99985 {
            self.still[i][7] += dt;
            return self.still[i][7] > LONG;
        }
        self.still[i] = [self.px[i], self.py[i], self.pz[i], self.qx[i], self.qy[i], self.qz[i], self.qw[i], 0.0];
        false
    }

    pub fn sleep(&mut self, i: usize) {
        self.flags[i] |= FLAG_ASLEEP;
        self.vx[i] = 0.0; self.vy[i] = 0.0; self.vz[i] = 0.0;
        self.wx[i] = 0.0; self.wy[i] = 0.0; self.wz[i] = 0.0;
        self.dpx[i] = 0.0; self.dpy[i] = 0.0; self.dpz[i] = 0.0;
        self.dqx[i] = 0.0; self.dqy[i] = 0.0; self.dqz[i] = 0.0;
        self.pvx[i] = 0.0; self.pvy[i] = 0.0; self.pvz[i] = 0.0;
        self.pwx[i] = 0.0; self.pwy[i] = 0.0; self.pwz[i] = 0.0;
        self.fx[i] = 0.0; self.fy[i] = 0.0; self.fz[i] = 0.0;
        self.tx[i] = 0.0; self.ty[i] = 0.0; self.tz[i] = 0.0;
        self.remove_awake(i);
    }
}
