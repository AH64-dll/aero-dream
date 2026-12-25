//! Spheres and capsules against triangles, exactly: a line with a radius has a closest point that can be worked out, so
//! nothing has to be searched for. Walkers ask this many times in every tick.
use crate::collide::{closest_points_segments, ContactPoint, Manifold};
use crate::collide_extra::closest_point_triangle;
use aero_math::Vec3;

pub(crate) struct Triangle {
    pub corners: [Vec3; 3],
    pub normal: Vec3,
}

/// Where a line and a triangle are closest: a point on each, or how deep the line's lower end is if it goes through.
enum Near {
    Apart(Vec3, Vec3, f32),
    Through(Vec3, f32),
}

fn near(p: Vec3, q: Vec3, tri: &Triangle) -> Near {
    let [a, b, c] = tri.corners;
    let (high_p, high_q) = (tri.normal.dot(p - a), tri.normal.dot(q - a));
    if high_p * high_q < 0.0 {
        let at = p + (q - p) * (high_p / (high_p - high_q));
        if (closest_point_triangle(at, a, b, c) - at).length_squared() < 1e-9 {
            let (low, high) = if high_p < high_q { (p, high_p) } else { (q, high_q) };
            return Near::Through(low, -high);
        }
    }
    let (mut best, mut far) = ((p, a), f32::MAX);
    let mut look = |on_line: Vec3, on_triangle: Vec3| {
        let d = (on_line - on_triangle).length_squared();
        if d < far {
            (best, far) = ((on_line, on_triangle), d);
        }
    };
    look(p, closest_point_triangle(p, a, b, c));
    if p != q {
        look(q, closest_point_triangle(q, a, b, c));
        for (from, to) in [(a, b), (b, c), (c, a)] {
            let (x, y) = closest_points_segments(p, q, from, to);
            look(x, y);
        }
    }
    Near::Apart(best.0, best.1, far.sqrt())
}

/// The line from `p` to `q` with a radius. Its normal points to the triangle.
pub(crate) fn round_triangle(p: Vec3, q: Vec3, radius: f32, tri: &Triangle, spec: f32, id: u32) -> Option<Manifold> {
    let mut m = Manifold::empty();
    let id = id.wrapping_mul(4) | 0x4000_0000;
    match near(p, q, tri) {
        Near::Through(low, deep) => {
            m.normal = -tri.normal;
            m.push(ContactPoint { point_a: low - tri.normal * radius, point_b: low + tri.normal * deep, separation: -deep - radius, id });
        }
        Near::Apart(on_line, on_triangle, far) => {
            if far > radius + spec {
                return None;
            }
            m.normal = if far > 1e-6 { (on_triangle - on_line) / far } else { -tri.normal };
            m.push(ContactPoint { point_a: on_line + m.normal * radius, point_b: on_triangle, separation: far - radius, id });
            // One that lies rests on both ends.
            for (i, end) in [p, q].into_iter().enumerate() {
                let to = closest_point_triangle(end, tri.corners[0], tri.corners[1], tri.corners[2]) - end;
                let far = to.length();
                if (end - on_line).length_squared() > radius * radius * 0.01 && far < radius + spec && to.dot(m.normal) > far * 0.995 {
                    m.push(ContactPoint { point_a: end + m.normal * radius, point_b: end + to, separation: far - radius, id: id | (i as u32 + 1) });
                }
            }
        }
    }
    Some(m)
}

/// How much of `way` it can go, from 0 to `most`, before it meets the triangle; where, and the direction away from it.
pub(crate) fn round_cast(p: Vec3, q: Vec3, radius: f32, way: Vec3, tri: &Triangle, most: f32) -> Option<(f32, Vec3, Vec3)> {
    let mut t = 0.0;
    for _ in 0..24 {
        let on = way * t;
        let (at, away, gap) = match near(p + on, q + on, tri) {
            Near::Through(low, deep) => (low + tri.normal * deep, tri.normal, -deep - radius),
            Near::Apart(on_line, on_triangle, far) => (on_triangle, if far > 1e-6 { (on_line - on_triangle) / far } else { tri.normal }, far - radius),
        };
        // What moves away from a flat thing never meets it.
        let speed = -way.dot(away);
        if speed <= 1e-9 {
            return None;
        }
        if gap < 1e-4 {
            return Some((t, at, away));
        }
        t += gap / speed;
        if t > most {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;
    use aero_math::Quat;

    fn hills(cols: usize) -> HeightField {
        let heights = (0..cols * cols).map(|i| aero_math::sin((i % cols) as f32 * 0.7) * 1.5 + aero_math::cos((i / cols) as f32 * 0.5) * 2.0).collect();
        HeightField::new(cols, cols, 1.0, 1.0, heights).unwrap()
    }

    #[test]
    fn a_cast_stops_where_it_touches() {
        let field = hills(17);
        let shape = Shape::Capsule { half_height: 0.5, radius: 0.3 };
        let (mut world, turn) = (World::new(WorldSettings::default()), Quat::from_axis_angle(Vec3::Z, 0.4));
        let ground = world.add_shape(Shape::HeightField(field));
        world.add_body(BodyDesc::static_body(ground, Vec3::ZERO)).unwrap();
        for i in 0..100 {
            let from = Vec3::new((i % 10) as f32 - 4.6, 9.0, (i / 10) as f32 - 4.3);
            let way = Vec3::new((i % 7) as f32 - 3.0, -14.0, (i % 5) as f32 - 2.0);
            let hit = world.shape_cast(&shape, from, turn, way, &QueryFilter::default()).expect("nothing below");
            let mut found = Vec::new();
            world.overlap_shape(&shape, from + way * (hit.t - 0.001), turn, &QueryFilter::default(), &mut found);
            assert!(found.is_empty(), "{i}: it is inside before it stops");
            world.overlap_shape(&shape, from + way * (hit.t + 0.002), turn, &QueryFilter::default(), &mut found);
            assert!(!found.is_empty(), "{i}: it stops too early");
        }
    }

    #[test]
    fn what_is_under_the_ground_comes_up() {
        let pool = aero_jobs::Pool::new(2);
        for shape in [Shape::Sphere { radius: 0.3 }, Shape::Box { half: Vec3::splat(0.3) }, Shape::Capsule { half_height: 0.4, radius: 0.2 }] {
            let mut world = World::new(WorldSettings::default());
            let field = hills(17);
            let ground = world.add_shape(Shape::HeightField(field.clone()));
            world.add_body(BodyDesc::static_body(ground, Vec3::ZERO)).unwrap();
            let thing = world.add_shape(shape);
            let id = world.add_body(BodyDesc::dynamic(thing, Vec3::new(1.3, -5.0, 0.4))).unwrap();
            let mut fastest = 0.0f32;
            for _ in 0..240 {
                world.step(&pool, 1.0 / 60.0);
                fastest = fastest.max(world.linear_velocity(id).unwrap().length());
            }
            let at = world.position(id).unwrap();
            let (y, _) = field.sample(at.x, at.z).expect("it left the ground");
            assert!(at.y > y, "{:?} still {} under the ground", world.shape(thing), y - at.y);
            assert!(fastest < 20.0, "shot out at {fastest} m/s");
        }
    }
}
