//! Writeback of active physics bodies to `aero_world` and stopping idle kinematic bodies.

use crate::schema_map::{quat_words, vec3_words, write_quat_w, write_vec3_w, BodyOffsets, PlaceOffsets};
use crate::sync::{clean_q, quat_from_words, upright_quat, vec3_from_words};
use crate::Mechanics;
use aero_math::Vec3;
use aero_world::World;

impl Mechanics {
    pub(crate) fn stop_idle_kinematics(&mut self) {
        let moving = std::mem::take(&mut self.kin_moving_indices);
        for &ei in &moving {
            if let Some(s) = self.body_slots.get_mut(ei as usize) {
                if s.active && s.last_kind == 1 && s.kin_moved_by_place {
                    let wp = vec3_from_words(s.last_world_pos_w);
                    let wq = clean_q(quat_from_words(s.last_world_rot_w));
                    self.phys.set_velocity(s.body_id, Vec3::ZERO, Vec3::ZERO);
                    self.phys.set_transform(s.body_id, wp, wq);
                    s.kin_moved_by_place = false;
                }
            }
        }
        self.kin_moving_indices = moving;
        self.kin_moving_indices.clear();
    }

    pub(crate) fn write_bodies_to_world(&mut self, world: &mut World, po: PlaceOffsets, bo: BodyOffsets) {
        let mut any_dirty = false;
        for s in &self.body_slots {
            if !s.active { continue; }
            let need_dyn = s.last_kind == 2 && self.phys.is_asleep(s.body_id) == Some(false);
            let need_kin = s.last_kind == 1 && !s.kin_moved_by_place;
            if need_dyn || need_kin {
                any_dirty = true;
                break;
            }
        }
        if !any_dirty {
            return;
        }
        let tables = world.tables_mut();
        let (pt, bt) = if po.table < bo.table {
            let (l, r) = tables.split_at_mut(bo.table);
            (&mut l[po.table], &mut r[0])
        } else {
            let (l, r) = tables.split_at_mut(po.table);
            (&mut r[0], &mut l[bo.table])
        };
        let p_stride = pt.stride();
        let b_stride = bt.stride();
        for (ei, s) in self.body_slots.iter_mut().enumerate() {
            if !s.active { continue; }
            let need_dyn = s.last_kind == 2 && self.phys.is_asleep(s.body_id) == Some(false);
            let need_kin = s.last_kind == 1 && !s.kin_moved_by_place;
            if !need_dyn && !need_kin { continue; }
            let (Some(mut p), Some(mut q), Some(v), Some(mut w)) = (
                self.phys.position(s.body_id),
                self.phys.rotation(s.body_id),
                self.phys.linear_velocity(s.body_id),
                self.phys.angular_velocity(s.body_id),
            ) else { continue };
            if !p.is_finite() { p = Vec3::ZERO; }
            if s.last_upright != 0 && s.last_kind == 2 {
                let uq = upright_quat(q);
                // Keep thresholds just below sleep speeds so resting upright bodies fall asleep.
                let tilted = q.dot(uq).abs() < 0.999_5;
                let bad_w = w.x.abs() > 0.04 || w.z.abs() > 0.04;
                if tilted {
                    q = uq;
                    self.phys.set_transform(s.body_id, p, q);
                }
                if bad_w {
                    w = Vec3::new(0.0, w.y, 0.0);
                    self.phys.set_velocity(s.body_id, v, w);
                }
            }
            let (pw, qw, vw, ww) = (vec3_words(p), quat_words(q), vec3_words(v), vec3_words(w));
            if pw != s.last_pos_w || qw != s.last_rot_w {
                if let Some(prow) = pt.row_of(ei as u32) {
                    let base = prow * p_stride;
                    let words = pt.words_mut();
                    write_vec3_w(words, base, po.position, p);
                    write_quat_w(words, base, po.rotation, q);
                    s.last_pos_w = pw;
                    s.last_rot_w = qw;
                    s.last_world_pos_w = pw;
                    s.last_world_rot_w = qw;
                }
            }
            if vw != s.last_vel_w || ww != s.last_spin_w {
                if let Some(brow) = bt.row_of(ei as u32) {
                    let base = brow * b_stride;
                    let words = bt.words_mut();
                    write_vec3_w(words, base, bo.velocity, v);
                    write_vec3_w(words, base, bo.spin, w);
                    s.last_vel_w = vw;
                    s.last_spin_w = ww;
                }
            }
        }
    }
}
