//! Crowd simulation joining path queries, corridor following, links, obstacles, and ORCA.
use crate::navmesh::NavMesh;
use crate::orca::{OrcaAgent, OrcaObstacle, OrcaSim};
use crate::query::{find_path, QueryFilter};
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};

/// Movement state of one crowd agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    Idle,
    Moving,
    TraversingLink,
    Arrived,
    Blocked,
}

/// One steered agent managed by `Crowd`.
#[derive(Clone, Debug)]
pub struct CrowdAgent {
    pub id: u32,
    pub pos: Vec3,
    pub vel: Vec3,
    pub radius: f32,
    pub max_speed: f32,
    pub state: AgentState,
    pub target: Vec3,
    pub waypoints: Vec<Vec3>,
    pub wp_index: usize,
    pub used_links: Vec<u32>,
    link_start: Vec3,
    link_end: Vec3,
    link_progress: f32,
    stuck_timer: f32,
    last_pos: Vec3,
}

/// Coordinates up to 1,000+ agents across a `NavMesh` with deterministic parallel ORCA avoidance.
pub struct Crowd {
    pub agents: Vec<CrowdAgent>,
    pub orca: OrcaSim,
    pub filter: QueryFilter,
    orca_buf: Vec<OrcaAgent>,
    obs_buf: Vec<OrcaObstacle>,
}

impl Crowd {
    pub fn new(neighbor_dist: f32, time_horizon: f32) -> Self {
        Self {
            agents: Vec::new(),
            orca: OrcaSim::new(neighbor_dist, time_horizon),
            filter: QueryFilter::default(),
            orca_buf: Vec::new(),
            obs_buf: Vec::new(),
        }
    }

    pub fn add_agent(&mut self, pos: Vec3, radius: f32, max_speed: f32) -> usize {
        let idx = self.agents.len();
        self.agents.push(CrowdAgent {
            id: idx as u32, pos, vel: Vec3::ZERO,
            radius: radius.max(0.1), max_speed: max_speed.max(0.1),
            state: AgentState::Idle, target: pos,
            waypoints: Vec::new(), wp_index: 0, used_links: Vec::new(),
            link_start: pos, link_end: pos, link_progress: 0.0,
            stuck_timer: 0.0, last_pos: pos,
        });
        idx
    }

    /// Assigns a goal to agent `idx` and plans its initial path + string-pulled corridor.
    pub fn set_target(&mut self, mesh: &NavMesh, idx: usize, goal: Vec3) -> bool {
        let Some(a) = self.agents.get_mut(idx) else { return false };
        a.target = goal;
        a.stuck_timer = 0.0;
        if let Some(res) = find_path(mesh, a.pos, goal, &self.filter) {
            a.waypoints = res.waypoints;
            a.used_links = res.used_links;
            a.wp_index = if a.waypoints.len() > 1 { 1 } else { 0 };
            a.state = if a.waypoints.len() <= 1 { AgentState::Arrived } else { AgentState::Moving };
            true
        } else {
            a.waypoints.clear();
            a.state = AgentState::Blocked;
            false
        }
    }

    /// Steps all agents over `dt`: path/corridor advance, links, dynamic obstacles, parallel ORCA.
    pub fn step(&mut self, pool: &Pool, mesh: &NavMesh, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 { return; }
        mesh.export_obstacle_segments(&mut self.obs_buf);
        self.orca_buf.clear();

        // Advance active link traversals and compute preferred velocities toward corridor corners.
        for i in 0..self.agents.len() {
            let mut need_repath = false;
            {
                let a = &mut self.agents[i];
                if a.state == AgentState::TraversingLink {
                    let dist = (a.link_end - a.link_start).length().max(0.1);
                    a.link_progress += (a.max_speed * dt) / dist;
                    if a.link_progress >= 1.0 {
                        a.pos = a.link_end;
                        a.state = AgentState::Moving;
                        need_repath = true;
                    } else {
                        a.pos = a.link_start.lerp(a.link_end, a.link_progress);
                    }
                    a.vel = Vec3::ZERO;
                }
            }
            if need_repath {
                let tgt = self.agents[i].target;
                let _ = self.set_target(mesh, i, tgt);
            }
            let mut pref = Vec2::ZERO;
            let mut repath_door = false;
            if self.agents[i].state == AgentState::Moving {
                if let Some(&lid) = self.agents[i].used_links.first() {
                    if let Some(link) = mesh.links.get(lid as usize) {
                        if !link.enabled { repath_door = true; }
                    }
                }
            }
            if repath_door {
                let tgt = self.agents[i].target;
                let _ = self.set_target(mesh, i, tgt);
            }
            let mut repath_stuck = false;
            {
                let a = &mut self.agents[i];
                if a.state == AgentState::Moving {
                    while a.wp_index < a.waypoints.len() {
                        let wp = a.waypoints[a.wp_index];
                        let reach = (a.radius * 1.1).max(0.35);
                        if (wp.xz() - a.pos.xz()).length() <= reach {
                            a.wp_index += 1;
                        } else {
                            break;
                        }
                    }
                    if a.wp_index >= a.waypoints.len() {
                        a.state = AgentState::Arrived;
                    } else {
                        let wp = a.waypoints[a.wp_index];
                        let mut enter_link = None;
                        for &lid in &a.used_links {
                            if let Some(l) = mesh.links.get(lid as usize) {
                                if !l.enabled { continue; }
                                if (l.start.xz() - a.pos.xz()).length() < a.radius + 0.5
                                    && (l.start.y - a.pos.y).abs() < 1.5
                                {
                                    enter_link = Some((lid, l.start, l.end));
                                    break;
                                } else if l.bidirectional
                                    && (l.end.xz() - a.pos.xz()).length() < a.radius + 0.5
                                    && (l.end.y - a.pos.y).abs() < 1.5
                                {
                                    enter_link = Some((lid, l.end, l.start));
                                    break;
                                }
                            }
                        }
                        if let Some((lid, ls, le)) = enter_link {
                            a.used_links.retain(|&x| x != lid);
                            a.state = AgentState::TraversingLink;
                            a.link_start = ls;
                            a.link_end = le;
                            a.link_progress = 0.0;
                        } else {
                            let d = wp.xz() - a.pos.xz();
                            let dist = d.length();
                            if dist > 1e-4 {
                                let speed = a.max_speed.min(dist / dt.max(0.01));
                                pref = (d / dist) * speed;
                            }
                        }
                    }
                    if (a.pos.xz() - a.last_pos.xz()).length() < 0.01 * dt {
                        a.stuck_timer += dt;
                        if a.stuck_timer > 0.75 {
                            a.stuck_timer = 0.0;
                            repath_stuck = true;
                        }
                    } else {
                        a.stuck_timer = 0.0;
                        a.last_pos = a.pos;
                    }
                }
            }
            if repath_stuck {
                let tgt = self.agents[i].target;
                let _ = self.set_target(mesh, i, tgt);
            }
            let a = &self.agents[i];
            self.orca_buf.push(OrcaAgent {
                id: a.id,
                pos: a.pos.xz(),
                vel: a.vel.xz(),
                pref_vel: pref,
                radius: a.radius,
                // Let moving agents keep slight separation; skip repath when already arrived.
                max_speed: if a.state == AgentState::TraversingLink { 0.0 } else { a.max_speed },
            });
        }

        self.orca.step(pool, &mut self.orca_buf, &self.obs_buf, dt);

        for i in 0..self.agents.len() {
            let a = &mut self.agents[i];
            if a.state == AgentState::TraversingLink { continue; }
            let oa = self.orca_buf[i];
            a.vel = Vec3::new(oa.vel.x, 0.0, oa.vel.y);
            let next = Vec3::new(oa.pos.x, a.pos.y, oa.pos.y);
            // Snap gently to the nearest walkable height on the same floor.
            if let Some((_, snapped)) = mesh.nearest_point(next, 2.0) {
                a.pos = Vec3::new(next.x, snapped.y, next.z);
            } else {
                a.pos = next;
            }
        }
    }
}
