//! Contiguous `Place` row snapshot cache for O(N) linear dirty detection without random lookups.

use crate::schema_map::{
    quat_words, read_quat_bits, read_vec3_bits, vec3_words, PlaceOffsets,
};
use crate::sync::{clean_q, quat_delta_ang_vel, quat_from_words, vec3_from_words, is_valid_quat};
use crate::Mechanics;
use aero_math::Vec3;
use aero_world::{Entity, World};

const MAX_KIN_SPEED: f32 = 100.0;

impl Mechanics {
    /// Linearly diffs `Place` table words against `place_cache` so 100 edits in 10,000
    /// bodies skip touching `body_slots` or `Body` table for unchanged rows.
    /// Returns `false` if structure changed and a full sync is needed.
    pub(crate) fn sync_places_only_fast(
        &mut self,
        world: &mut World,
        po: PlaceOffsets,
        dt: f32,
    ) -> bool {
        if self.has_any_parent {
            return false;
        }
        let place_t = &world.tables()[po.table];
        let p_len = place_t.len();
        if self.place_cache.len() != p_len {
            return false;
        }
        let ents = place_t.entities();
        let words = place_t.words();
        let stride = place_t.stride();
        self.dirty_place_rows.clear();
        for row in 0..p_len {
            let ei = ents[row];
            let base = row * stride;
            let snap = &mut self.place_cache[row];
            if snap[0] != ei {
                return false;
            }
            let pos = read_vec3_bits(words, base, po.position);
            let rot = read_quat_bits(words, base, po.rotation);
            let sc = read_vec3_bits(words, base, po.scale);
            let par0 = words[base + po.parent];
            let par1 = words[base + po.parent + 1];
            if snap[1] == pos[0] && snap[2] == pos[1] && snap[3] == pos[2]
                && snap[4] == rot[0] && snap[5] == rot[1] && snap[6] == rot[2] && snap[7] == rot[3]
                && snap[8] == sc[0] && snap[9] == sc[1] && snap[10] == sc[2]
                && snap[11] == par0 && snap[12] == par1
            {
                continue;
            }
            *snap = [
                ei, pos[0], pos[1], pos[2], rot[0], rot[1], rot[2], rot[3],
                sc[0], sc[1], sc[2], par0, par1,
            ];
            self.dirty_place_rows.push(row as u32);
        }
        for &r in &self.dirty_place_rows {
            let snap = self.place_cache[r as usize];
            let ei = snap[0] as usize;
            let Some(slot) = self.body_slots.get_mut(ei) else { continue };
            if !slot.active { continue; }
            let parent = Entity { index: snap[11], generation: snap[12] };
            let sc_bits = [snap[8], snap[9], snap[10]];
            if !parent.is_none() || !slot.last_parent.is_none() || sc_bits != slot.last_scale_w {
                return false;
            }
            let pos_bits = [snap[1], snap[2], snap[3]];
            let rot_bits = [snap[4], snap[5], snap[6], snap[7]];
            if pos_bits == slot.last_pos_w && rot_bits == slot.last_rot_w {
                continue;
            }
            let raw_p = vec3_from_words(pos_bits);
            let raw_q = quat_from_words(rot_bits);
            if !raw_p.is_finite() || !is_valid_quat(raw_q) {
                continue;
            }
            let wq = clean_q(raw_q);
            let bid = slot.body_id;
            if slot.last_kind == 1 && dt > 1e-6 {
                let old_p = self.phys.position(bid).unwrap_or(raw_p);
                let old_q = self.phys.rotation(bid).unwrap_or(wq);
                let delta_p = raw_p - old_p;
                if delta_p.length_squared() <= (MAX_KIN_SPEED * dt) * (MAX_KIN_SPEED * dt) {
                    let kv = delta_p / dt;
                    let kw = quat_delta_ang_vel(old_q, wq, dt);
                    if kv.is_finite() && kw.is_finite() {
                        self.phys.set_velocity(bid, kv, kw);
                        slot.kin_moved_by_place = true;
                        self.kin_moving_indices.push(ei as u32);
                    }
                } else {
                    self.phys.set_velocity(bid, Vec3::ZERO, Vec3::ZERO);
                    self.phys.set_transform(bid, raw_p, wq);
                    slot.kin_moved_by_place = false;
                }
            } else {
                self.phys.set_transform(bid, raw_p, wq);
            }
            slot.last_pos_w = pos_bits;
            slot.last_rot_w = rot_bits;
            slot.last_world_pos_w = vec3_words(raw_p);
            slot.last_world_rot_w = quat_words(wq);
        }
        true
    }

    pub(crate) fn refresh_place_cache(&mut self, world: &World, po: PlaceOffsets) {
        let pt = &world.tables()[po.table];
        let p_len = pt.len();
        self.place_cache.clear();
        self.place_cache.reserve(p_len);
        let ents = pt.entities();
        let words = pt.words();
        let stride = pt.stride();
        for row in 0..p_len {
            let base = row * stride;
            let pos = read_vec3_bits(words, base, po.position);
            let rot = read_quat_bits(words, base, po.rotation);
            let sc = read_vec3_bits(words, base, po.scale);
            self.place_cache.push([
                ents[row], pos[0], pos[1], pos[2], rot[0], rot[1], rot[2], rot[3],
                sc[0], sc[1], sc[2], words[base + po.parent], words[base + po.parent + 1],
            ]);
        }
    }
}
