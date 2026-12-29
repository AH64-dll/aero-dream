//! Ordered, read-only vertical placement queries for tools and the live player.
use crate::{Game, Result};
use aero_codec::{JsonValue as J, write_json};
use aero_math::{Vec2, Vec3};
use aero_script::abi::RayAsk;

pub fn pair(word: &str) -> Result<Vec2> {
    let (x, z) = word
        .split_once(',')
        .ok_or("expected two coordinates separated by a comma")?;
    let parse = |s: &str| {
        s.parse::<f32>()
            .ok()
            .filter(|n| n.abs() <= 500_000.)
            .ok_or_else(|| {
                format!("invalid coordinate {s:?}, expected a number in -500000..500000")
            })
    };
    Ok(Vec2::new(parse(x)?, parse(z)?))
}

pub fn points(args: &[String]) -> Result<Vec<Vec2>> {
    if !(1..=128).contains(&args.len()) {
        return Err("provide 1 to 128 X,Z pairs".into());
    }
    args.iter().map(|arg| pair(arg)).collect()
}

pub struct Hit {
    pub height: f32,
    pub normal: Vec3,
    pub entity: String,
    pub material: Option<&'static str>,
}

pub fn report(tick: u64, mode: &str, points: &[Vec2], hits: &[Option<Hit>]) -> Result<String> {
    if points.len() != hits.len() {
        return Err("survey result count mismatch".into());
    }
    let number = |v: f32| J::Number(v.into());
    let mut samples = Vec::with_capacity(points.len());
    for (at, hit) in points.iter().zip(hits) {
        let mut row = vec![
            ("x_m".into(), number(at.x)),
            ("z_m".into(), number(at.y)),
            ("hit".into(), J::Bool(hit.is_some())),
        ];
        if let Some(hit) = hit {
            let n = hit.normal;
            if !hit.height.is_finite() || !n.is_finite() {
                return Err("non-finite surface sample".into());
            }
            row.push(("height_m".into(), number(hit.height)));
            row.push((
                "normal".into(),
                J::Array(vec![number(n.x), number(n.y), number(n.z)]),
            ));
            let slope = if n.length() > 1e-6 {
                number((n.y / n.length()).clamp(-1., 1.).acos().to_degrees())
            } else {
                J::Null
            };
            row.push(("slope_deg".into(), slope));
            row.push(("entity".into(), J::String(hit.entity.clone())));
            if let Some(material) = hit.material {
                row.push(("material".into(), J::String(material.into())));
            }
        }
        samples.push(J::Object(row));
    }
    Ok(write_json(
        &J::Object(vec![
            ("version".into(), J::Number(1.)),
            ("tick".into(), J::Number(tick as f64)),
            ("mode".into(), J::String(mode.into())),
            ("samples".into(), J::Array(samples)),
        ]),
        false,
    ))
}

pub(crate) fn support(game: &Game, args: &[String]) -> Result<String> {
    let limits = pair(args.first().ok_or("support TOP,BOTTOM X,Z ...")?)?;
    if limits.x <= limits.y {
        return Err("TOP must be above BOTTOM".into());
    }
    let at = points(&args[1..])?;
    let hits: Vec<_> = at
        .iter()
        .map(|p| {
            let ask = RayAsk {
                from: Vec3::new(p.x, limits.x, p.y),
                direction: Vec3::new(0., -1., 0.),
                reach: limits.x - limits.y,
                ignore: aero_world::Entity::NONE,
            };
            crate::game::nearest(&game.systems, &ask).map(|h| Hit {
                height: h.point.y,
                normal: h.normal,
                entity: game.world.name(h.entity).to_string(),
                material: None,
            })
        })
        .collect();
    report(game.world.tick, "collision", &at, &hits)
}
