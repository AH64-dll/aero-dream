//! Behaviour tree hot-reloading and execution for `Mind` components.

use crate::bt_text::{parse_bt_text, CompiledBt};
use crate::components::{Ears, Eyes, Goal, Mind};
use crate::crowd::{STATE_ARRIVED, STATE_STUCK};
use crate::Minds;
use aero_math::Vec3;
use aero_nav::{Blackboard, BtInstance, BtStatus, BtValue};
use aero_script::{row_of, rows, Component, Place};
use aero_world::{Entity, Value, World};

#[derive(Clone, Debug)]
pub(crate) struct MindSlot {
    pub entity: Entity,
    pub tree_text: u32,
    pub tree_version: u32,
    pub compiled: Option<CompiledBt>,
    pub inst: Option<BtInstance>,
    pub bb: Blackboard,
    pub last_status: u32,
    pub last_action: u32,
    pub seen: u32,
}

impl Minds {
    pub(crate) fn step_minds(&mut self, world: &mut World, dt: f32, stamp: u32) {
        if world.table(Mind::NAME).map(|t| t.is_empty()).unwrap_or(true) {
            self.mind_slots.clear();
            return;
        }
        enum ActionCmd {
            Chase(Entity, Entity),
            Investigate(Entity, Vec3),
            Stop(Entity),
        }
        let mut status_out: Vec<(Entity, u32, u32)> = Vec::new();
        let mut cmds: Vec<ActionCmd> = Vec::new();
        let mut intern_names: Vec<(Entity, String)> = Vec::new();

        {
            let (ents, minds) = rows::<Mind>(world);
            for (r, md) in minds.iter().enumerate() {
                let ei = ents[r];
                let Some(ea) = world.entity(ei) else { continue };
                let idx = if let Some(p) = self.mind_slots.iter().position(|s| s.entity == ea) {
                    self.mind_slots[p].seen = stamp;
                    p
                } else {
                    self.mind_slots.push(MindSlot {
                        entity: ea, tree_text: u32::MAX, tree_version: u32::MAX,
                        compiled: None, inst: None, bb: Blackboard::default(),
                        last_status: 0, last_action: 0, seen: stamp,
                    });
                    self.mind_slots.len() - 1
                };
                if md.active == 0 { continue; }
                let slot = &mut self.mind_slots[idx];
                if slot.tree_text != md.tree.0 || slot.tree_version != md.version {
                    slot.tree_text = md.tree.0;
                    slot.tree_version = md.version;
                    let src = world.texts.get(md.tree);
                    if src.trim().is_empty() {
                        slot.compiled = None;
                        slot.inst = None;
                    } else {
                        match parse_bt_text(src) {
                            Ok(comp) => {
                                slot.inst = Some(BtInstance::new(&comp.tree));
                                slot.compiled = Some(comp);
                            }
                            Err(_) => {
                                slot.compiled = None;
                                slot.inst = None;
                            }
                        }
                    }
                }
                let (Some(ref comp), Some(ref mut inst)) = (&slot.compiled, &mut slot.inst) else {
                    status_out.push((ea, 1, 0));
                    continue;
                };
                // Sync perception and navigation facts into the entity's blackboard.
                let eyes = row_of::<Eyes>(world, ei).copied();
                let ears = row_of::<Ears>(world, ei).copied();
                let goal = row_of::<Goal>(world, ei).copied();
                let my_pos = row_of::<Place>(world, ei).map(|p| p.position).unwrap_or(Vec3::ZERO);
                let sees = eyes.map(|e| e.seeing != 0).unwrap_or(false);
                let heard = ears.map(|e| e.heard_loudness > 0.0).unwrap_or(false);
                let has_goal = goal.map(|g| g.active != 0).unwrap_or(false);
                let arrived = goal.map(|g| g.state == STATE_ARRIVED).unwrap_or(false);
                let stuck = goal.map(|g| g.state == STATE_STUCK).unwrap_or(false);
                slot.bb.set("sees_target", BtValue::Bool(sees));
                slot.bb.set("heard_sound", BtValue::Bool(heard));
                slot.bb.set("has_goal", BtValue::Bool(has_goal));
                slot.bb.set("arrived", BtValue::Bool(arrived));
                slot.bb.set("stuck", BtValue::Bool(stuck));
                if let Some(e) = eyes {
                    if !e.best_target.is_none() {
                        slot.bb.set("target_dist", BtValue::Float((e.best_pos - my_pos).length()));
                    }
                }
                let mut picked_action: Option<String> = None;
                let st = inst.tick(&comp.tree, &mut slot.bb, dt, &mut |aid, _bb| {
                    let Some(name) = comp.actions.get(aid as usize) else {
                        return BtStatus::Failure;
                    };
                    picked_action = Some(name.clone());
                    match name.as_str() {
                        "chase" | "goto_target" => {
                            if let Some(e) = eyes {
                                if !e.best_target.is_none() {
                                    cmds.push(ActionCmd::Chase(ea, e.best_target));
                                    return BtStatus::Success;
                                }
                            }
                            BtStatus::Failure
                        }
                        "investigate" => {
                            let target_p = eyes
                                .filter(|e| !e.best_target.is_none())
                                .map(|e| e.best_pos)
                                .or_else(|| ears.filter(|e| e.heard_loudness > 0.0).map(|e| e.last_pos));
                            if let Some(p) = target_p {
                                cmds.push(ActionCmd::Investigate(ea, p));
                                BtStatus::Success
                            } else {
                                BtStatus::Failure
                            }
                        }
                        "stop" | "idle" => {
                            cmds.push(ActionCmd::Stop(ea));
                            BtStatus::Success
                        }
                        "wait" => BtStatus::Success,
                        "fail" => BtStatus::Failure,
                        _ => BtStatus::Running,
                    }
                });
                let code = match st {
                    BtStatus::Success => 0,
                    BtStatus::Failure => 1,
                    BtStatus::Running => 2,
                };
                if let Some(aname) = picked_action {
                    intern_names.push((ea, aname));
                }
                status_out.push((ea, code, 0));
            }
        }
        self.mind_slots.retain(|s| s.seen == stamp);
        for cmd in cmds {
            match cmd {
                ActionCmd::Chase(e, target) => {
                    let _ = world.set(e, Goal::NAME, "target", &Value::Entity(target));
                    let _ = world.set(e, Goal::NAME, "active", &Value::U32(1));
                }
                ActionCmd::Investigate(e, pos) => {
                    let _ = world.set(e, Goal::NAME, "target", &Value::Entity(Entity::NONE));
                    let _ = world.set(e, Goal::NAME, "position", &Value::Vec3(pos));
                    let _ = world.set(e, Goal::NAME, "active", &Value::U32(1));
                }
                ActionCmd::Stop(e) => {
                    let _ = world.set(e, Goal::NAME, "active", &Value::U32(0));
                }
            }
        }
        for (e, name) in intern_names {
            let tid = world.texts.put(&name);
            let _ = world.set(e, Mind::NAME, "action", &Value::Text(tid));
        }
        for (e, st, _) in status_out {
            let _ = world.set(e, Mind::NAME, "status", &Value::U32(st));
        }
    }

    /// Reads an entity's blackboard value (useful for scripts and tests).
    pub fn blackboard_get(&self, entity: Entity, key: &str) -> Option<BtValue> {
        self.mind_slots.iter().find(|s| s.entity == entity)?.bb.get(key)
    }

    /// Sets an entity's blackboard value from game code before `step`.
    pub fn blackboard_set(&mut self, entity: Entity, key: &str, value: BtValue) {
        if let Some(s) = self.mind_slots.iter_mut().find(|s| s.entity == entity) {
            s.bb.set(key, value);
        }
    }
}
