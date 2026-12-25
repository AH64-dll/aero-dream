//! Dynamic moving obstacles (boxes and cylinders) that carve navmesh polygons and emit ORCA walls.
use crate::navmesh::PolyRef;
use crate::orca::OrcaObstacle;
use aero_math::{cos, sin, Aabb, Vec2, Vec3, TAU};

/// Identifier for a dynamic carved obstacle inside `NavMesh`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObstacleId(pub u32);

/// Shape of a moving obstacle that carves navmesh polygons and adds ORCA walls.
#[derive(Clone, Copy, Debug)]
pub enum ObstacleShape {
    Box { center: Vec3, half: Vec3, yaw: f32 },
    Cylinder { center: Vec3, radius: f32, height: f32 },
}

impl ObstacleShape {
    pub fn aabb(self) -> Aabb {
        match self {
            Self::Box { center, half, yaw } => {
                let (s, c) = (sin(yaw).abs(), cos(yaw).abs());
                let hx = half.x * c + half.z * s;
                let hz = half.x * s + half.z * c;
                Aabb::around(center, Vec3::new(hx, half.y.max(0.1), hz))
            }
            Self::Cylinder { center, radius, height } => {
                let r = radius.max(0.05);
                Aabb::around(center + Vec3::Y * (height * 0.5), Vec3::new(r, height * 0.5, r))
            }
        }
    }

    pub fn contains_xz_height(self, p: Vec3) -> bool {
        match self {
            Self::Box { center, half, yaw } => {
                if (p.y - center.y).abs() > half.y + 0.5 { return false; }
                let d = p - center;
                let (s, c) = (sin(-yaw), cos(-yaw));
                let lx = d.x * c - d.z * s;
                let lz = d.x * s + d.z * c;
                lx.abs() <= half.x && lz.abs() <= half.z
            }
            Self::Cylinder { center, radius, height } => {
                if p.y < center.y - 0.5 || p.y > center.y + height + 0.5 { return false; }
                (p.xz() - center.xz()).length_squared() <= radius * radius
            }
        }
    }

    /// Exports CCW boundary segments for local ORCA avoidance.
    pub fn push_orca_segments(self, out: &mut Vec<OrcaObstacle>) {
        match self {
            Self::Box { center, half, yaw } => {
                let (s, c) = (sin(yaw), cos(yaw));
                let corners = [
                    Vec2::new(-half.x, -half.z),
                    Vec2::new(half.x, -half.z),
                    Vec2::new(half.x, half.z),
                    Vec2::new(-half.x, half.z),
                ]
                .map(|p| Vec2::new(center.x + p.x * c - p.y * s, center.z + p.x * s + p.y * c));
                for i in 0..4 {
                    out.push(OrcaObstacle { a: corners[i], b: corners[(i + 1) % 4] });
                }
            }
            Self::Cylinder { center, radius, .. } => {
                let sides = 8usize;
                let mut prev = Vec2::new(center.x + radius, center.z);
                for i in 1..=sides {
                    let ang = TAU * i as f32 / sides as f32;
                    let cur = Vec2::new(center.x + cos(ang) * radius, center.z + sin(ang) * radius);
                    out.push(OrcaObstacle { a: prev, b: cur });
                    prev = cur;
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DynamicObstacle {
    pub id: ObstacleId,
    pub shape: ObstacleShape,
    pub carved: Vec<PolyRef>,
}
