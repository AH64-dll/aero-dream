//! Metadata, views, tearing, burning, and XPBD soft bodies (cushion, jelly, tyre, balloon).

use crate::Mechanics;
use aero_math::Vec3;
use aero_physics::{PbdSystem, SoftBody, SoftKind};
use aero_world::Entity;

/// Visual & burn state attached to a simulated cloth entity.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClothStyle {
    pub hem: f32,
    pub burning: bool,
    pub burn_progress: f32,
    /// `0=none, 1=all 4 corners (net), 2=bottom 2 corners (sail)`.
    pub pin_mode: u8,
}

impl Default for ClothStyle {
    fn default() -> Self {
        Self { hem: 0.012, burning: false, burn_progress: 0.0, pin_mode: 0 }
    }
}

/// Visual style attached to a simulated rope entity (`0=rope, 1=chain, 2=cable`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct RopeStyle {
    pub kind: u8,
    pub radius: f32,
    pub twist: f32,
}

impl Default for RopeStyle {
    fn default() -> Self {
        Self { kind: 0, radius: 0.032, twist: 8.0 }
    }
}

/// One active deformable soft body synced to a world entity.
#[derive(Clone, Debug)]
pub(crate) struct SoftSlot {
    pub entity: Entity,
    pub sys: SoftBody,
    pub half: Vec3,
    pub radius: f32,
    pub minor: f32,
    pub seen: u32,
}

/// Read-only snapshot of one cloth entity for rendering.
pub struct ClothView<'a> {
    pub entity: Entity,
    pub cols: u16,
    pub rows: u16,
    pub hem: f32,
    pub burning: bool,
    pub burn_progress: f32,
    pub positions: &'a [Vec3],
    pub torn_quads: Vec<u8>,
}

/// Read-only snapshot of one rope/chain/cable entity for rendering.
pub struct RopeView<'a> {
    pub entity: Entity,
    pub kind: u8,
    pub radius: f32,
    pub twist: f32,
    pub positions: &'a [Vec3],
    pub torn_segs: Vec<u8>,
}

/// Read-only snapshot of one deformable soft body for rendering.
pub struct SoftView<'a> {
    pub entity: Entity,
    pub kind: SoftKind,
    pub half: Vec3,
    pub radius: f32,
    pub minor: f32,
    pub positions: &'a [Vec3],
}

/// Computes `(cols-1)*(rows-1)` flags marking quads that have any torn structural/shear link.
pub(crate) fn cloth_torn_quads(sys: &PbdSystem) -> Vec<u8> {
    let cols = sys.cols as usize;
    let rows = sys.rows as usize;
    if cols < 2 || rows < 2 {
        return Vec::new();
    }
    let mut quads = vec![0u8; (cols - 1) * (rows - 1)];
    for l in &sys.links {
        if !l.torn { continue; }
        let (a, b) = if l.a < l.b { (l.a, l.b) } else { (l.b, l.a) };
        let (ca, ra) = (a % cols, a / cols);
        let (cb, rb) = (b % cols, b / cols);
        if rb == ra && cb == ca + 1 {
            // Horizontal edge: affects quad above and below.
            if ra > 0 { quads[(ra - 1) * (cols - 1) + ca] = 1; }
            if ra + 1 < rows { quads[ra * (cols - 1) + ca] = 1; }
        } else if cb == ca && rb == ra + 1 {
            // Vertical edge: affects quad left and right.
            if ca > 0 { quads[ra * (cols - 1) + (ca - 1)] = 1; }
            if ca + 1 < cols { quads[ra * (cols - 1) + ca] = 1; }
        } else if rb == ra + 1 && cb == ca + 1 {
            quads[ra * (cols - 1) + ca] = 1;
        } else if rb == ra + 1 && cb + 1 == ca {
            quads[ra * (cols - 1) + cb] = 1;
        }
    }
    quads
}

/// Computes `segments` flags marking torn sequential rope links.
pub(crate) fn rope_torn_segs(sys: &PbdSystem) -> Vec<u8> {
    let segs = sys.positions.len().saturating_sub(1);
    let mut out = vec![0u8; segs];
    for l in &sys.links {
        if l.torn && l.b == l.a + 1 && l.a < segs {
            out[l.a] = 1;
        }
    }
    out
}

impl Mechanics {
    /// Overrides the rendered hem thickness for a cloth entity.
    pub fn set_cloth_style(&mut self, entity: Entity, hem: f32) {
        let st = self.cloth_styles.entry(entity.index).or_default();
        st.hem = hem.clamp(0.0, 0.08);
    }

    /// Pins corners of a cloth entity (`1=all 4 corners for nets, 2=bottom 2 corners for sails`).
    pub fn set_cloth_pin_mode(&mut self, entity: Entity, mode: u8) {
        let st = self.cloth_styles.entry(entity.index).or_default();
        st.pin_mode = mode;
    }

    /// Sets the visual style (`0=rope, 1=chain, 2=cable`), radius, and twist turns for a rope entity.
    pub fn set_rope_style(&mut self, entity: Entity, kind: u8, radius: f32, twist: f32) {
        self.rope_styles.insert(entity.index, RopeStyle {
            kind: kind.min(2),
            radius: radius.clamp(0.005, 0.5),
            twist: twist.clamp(0.0, 40.0),
        });
    }

    /// Starts progressive upward burning on a cloth banner/curtain.
    pub fn burn_banner(&mut self, entity: Entity) -> bool {
        if !self.cloth_slots.iter().any(|s| s.entity == entity) {
            return false;
        }
        let st = self.cloth_styles.entry(entity.index).or_default();
        st.burning = true;
        true
    }

    /// Tears links of a cloth or rope entity passing within `radius` of `at`.
    pub fn tear_at(&mut self, entity: Entity, at: Vec3, radius: f32) -> usize {
        if let Some(s) = self.cloth_slots.iter_mut().find(|s| s.entity == entity) {
            return s.sys.cut_sphere(at, radius);
        }
        if let Some(s) = self.rope_slots.iter_mut().find(|s| s.entity == entity) {
            return s.sys.cut_sphere(at, radius);
        }
        0
    }

    /// Spawns or replaces a deformable XPBD soft body attached to `entity`.
    pub fn spawn_soft(
        &mut self,
        entity: Entity,
        kind: SoftKind,
        center: Vec3,
        half: Vec3,
        radius: f32,
        minor: f32,
        mass: f32,
    ) {
        let sys = match kind {
            SoftKind::Cushion => SoftBody::cushion(center, half, mass),
            SoftKind::Jelly => SoftBody::jelly(center, radius, mass),
            SoftKind::Tyre => SoftBody::tyre(center, radius, minor, mass),
            SoftKind::Balloon => SoftBody::balloon(center, radius, mass),
        };
        self.soft_slots.retain(|s| s.entity != entity);
        self.soft_slots.push(SoftSlot { entity, sys, half, radius, minor, seen: self.scan_stamp });
    }

    /// Removes any soft body bound to `entity`.
    pub fn remove_soft(&mut self, entity: Entity) {
        self.soft_slots.retain(|s| s.entity != entity);
    }

    /// Returns render views for every active cloth entity.
    pub fn cloth_views(&self) -> Vec<ClothView<'_>> {
        self.cloth_slots.iter().map(|s| {
            let st = self.cloth_styles.get(&s.entity.index).copied().unwrap_or_default();
            ClothView {
                entity: s.entity,
                cols: s.sys.cols,
                rows: s.sys.rows,
                hem: st.hem,
                burning: st.burning,
                burn_progress: st.burn_progress,
                positions: s.sys.positions.as_slice(),
                torn_quads: cloth_torn_quads(&s.sys),
            }
        }).collect()
    }

    /// Returns render views for every active rope/chain/cable entity.
    pub fn rope_views(&self) -> Vec<RopeView<'_>> {
        self.rope_slots.iter().map(|s| {
            let st = self.rope_styles.get(&s.entity.index).copied().unwrap_or_default();
            RopeView {
                entity: s.entity,
                kind: st.kind,
                radius: st.radius,
                twist: st.twist,
                positions: s.sys.positions.as_slice(),
                torn_segs: rope_torn_segs(&s.sys),
            }
        }).collect()
    }

    /// Returns render views for every active soft body.
    pub fn soft_views(&self) -> Vec<SoftView<'_>> {
        self.soft_slots.iter().map(|s| SoftView {
            entity: s.entity,
            kind: s.sys.kind,
            half: s.half,
            radius: s.radius,
            minor: s.minor,
            positions: s.sys.positions.as_slice(),
        }).collect()
    }

    /// Returns the centroid of a soft body entity, if present.
    pub fn soft_center(&self, entity: Entity) -> Option<Vec3> {
        self.soft_slots.iter().find(|s| s.entity == entity).map(|s| s.sys.center())
    }

    /// Advances all soft bodies and updates their `Place.position` in `world`.
    pub(crate) fn step_soft_bodies(
        &mut self,
        world: &mut aero_world::World,
        dt: f32,
        gravity: f32,
        wind: Vec3,
        capsules: &[(Vec3, Vec3, f32)],
    ) {
        if self.soft_slots.is_empty() {
            return;
        }
        let mut updates = Vec::with_capacity(self.soft_slots.len());
        let time = self.sim_time;
        for s in &mut self.soft_slots {
            if !world.is_alive(s.entity) { continue; }
            s.seen = self.scan_stamp;
            s.sys.gravity = Vec3::new(0.0, -gravity, 0.0);
            s.sys.wind = wind;
            s.sys.step_with_wind(&self.phys, dt, time, capsules);
            updates.push((s.entity, s.sys.center()));
        }
        self.soft_slots.retain(|s| s.seen == self.scan_stamp);
        for (e, c) in updates {
            let _ = world.set(e, "place", "position", &aero_world::Value::Vec3(c));
        }
    }

    /// Advances banner burning by tearing links bottom-to-top over ~3.5 s.
    pub(crate) fn advance_burning(&mut self, dt: f32) {
        for s in &mut self.cloth_slots {
            let Some(st) = self.cloth_styles.get_mut(&s.entity.index) else { continue };
            if !st.burning || st.burn_progress >= 1.0 { continue; }
            st.burn_progress = (st.burn_progress + dt * 0.30).min(1.0);
            let cols = s.sys.cols as usize;
            let rows = s.sys.rows as usize;
            if cols < 2 || rows < 2 { continue; }
            let cut_rows = ((st.burn_progress * rows as f32).floor() as usize).min(rows);
            let first_row = rows.saturating_sub(cut_rows);
            for l in &mut s.sys.links {
                if l.torn { continue; }
                let ra = l.a / cols;
                let rb = l.b / cols;
                if ra >= first_row || rb >= first_row {
                    l.torn = true;
                }
            }
        }
    }
}
