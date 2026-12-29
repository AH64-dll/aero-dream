//! Numbers about pictures, for who can't trust their eyes: how bright one is, and why a place in it looks as it does.
use aero_codec::JsonValue as Json;
use aero_math::Vec3;
use aero_render::{Picture, Told};
use aero_world::World;

pub fn number(n: f32) -> Json {
    // Four digits are more than light is known to.
    let scale = 10f64.powi(4 - (n.abs().max(1e-6).log10().ceil() as i32));
    if n.is_finite() { Json::Number((n as f64 * scale).round() / scale) } else { Json::Null }
}

fn vector(v: Vec3) -> Json {
    Json::Array(vec![number(v.x), number(v.y), number(v.z)])
}

fn object(fields: Vec<(&str, Json)>) -> Json {
    Json::Object(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
}

fn brightness(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// How bright a picture is, from 0 to 1 as screens count: the mean, what a part of all pixels are darker than, and how
/// much of it has no steps left in black and in white.
pub fn light_of(picture: &Picture) -> Json {
    let mut counts = [0u32; 256];
    for p in picture.pixels.chunks_exact(4) {
        counts[((p[0] as u32 * 54 + p[1] as u32 * 183 + p[2] as u32 * 19) >> 8) as usize] += 1;
    }
    let all = (picture.pixels.len() / 4).max(1) as f32;
    let below = |part: f32| {
        let mut left = (all * part) as u32;
        let at = counts.iter().position(|&n| {
            let is_here = left < n;
            left = left.saturating_sub(n);
            is_here
        });
        number(at.unwrap_or(255) as f32 / 255.0)
    };
    let mean = counts.iter().enumerate().map(|(i, &n)| i as f32 * n as f32).sum::<f32>() / all / 255.0;
    let share = |range: std::ops::Range<usize>| number(counts[range].iter().sum::<u32>() as f32 / all);
    object(vec![
        ("mean", number(mean)),
        ("darkest_1_percent", below(0.01)),
        ("median", below(0.5)),
        ("brightest_1_percent", below(0.99)),
        ("lost_in_black", share(0..4)),
        ("burnt_out", share(252..256)),
    ])
}

/// All about one place. Light is before exposure: `exposure` times it is what the screen gets to show.
pub fn explain(told: &Told, world: &World, at: [f32; 2]) -> Json {
    let mut fields = vec![
        ("tick", Json::Number(world.tick as f64)),
        ("at", Json::Array(at.map(number).to_vec())),
        ("shown", vector(told.shown)),
        ("exposure", number(told.exposure)),
        ("mean_brightness_stops", number(told.metered)),
        ("light_with_everything_in_front", vector(told.whole)),
    ];
    if let Some(s) = &told.surface {
        let entity = s.entity.filter(|e| world.is_alive(*e)).map_or(Json::Null, |e| Json::String(world.name(e).to_string()));
        fields.push(("surface", object(vec![
            ("entity", entity),
            ("position_m", vector(s.at)),
            ("distance_m", number(s.metres)),
            ("normal", vector(s.normal)),
            ("color", vector(s.color)),
            ("roughness", number(s.roughness)),
            ("metal", number(s.metal)),
            ("clear", number(s.clear)),
            ("coat", number(s.coat)),
            ("fuzz", number(s.fuzz)),
            ("waxy", number(s.waxy)),
            ("open", number(s.open)),
        ])));
        fields.push(("light", object(vec![
            ("sun", vector(s.by_sun)),
            ("sun_gets_here", number(s.sunlit)),
            ("lamps", vector(s.by_lamps)),
            ("lamps_in_reach", Json::Number(s.lamps_near as f64)),
            ("around", vector(s.by_all)),
            ("mirror", vector(s.by_mirror)),
            ("glow", vector(s.glow)),
        ])));
    } else {
        fields.push(("surface", Json::Null));
    }
    if let Some(w) = &told.water {
        fields.push(("water", object(vec![
            ("distance_m", number(w.metres)),
            ("path_m", number(w.path)),
            ("depth_m", w.deep.map_or(Json::Null, number)),
            ("stays", vector(w.stays)),
            ("mirrors", number(w.mirrors)),
            ("mirror", vector(w.by_mirror)),
            ("sun_and_lamps", vector(w.by_lamps)),
            ("from_below", vector(w.from_below)),
        ])));
    }
    fields.push(("notes", Json::Array(notes(told).into_iter().map(Json::String).collect())));
    object(fields)
}

/// What stands out, in words.
fn notes(told: &Told) -> Vec<String> {
    let mut out = Vec::new();
    let mut say = |s: &str| out.push(s.to_string());
    // As screens count, and there half of the light is 0.73.
    let shown = brightness(told.shown);
    if shown > 0.98 {
        say("it burns out: less light here, or a lower camera.exposure");
    } else if shown < 0.02 {
        say("it is lost in black: more light here, or a higher camera.exposure");
    }
    let Some(s) = &told.surface else {
        say("this is the sky");
        return out;
    };
    let parts = [("the sun", s.by_sun), ("lamps", s.by_lamps), ("the sky and other things", s.by_all), ("what it mirrors", s.by_mirror), ("its own glow", s.glow)];
    let whole: f32 = parts.iter().map(|p| brightness(p.1)).sum();
    if let Some((name, part)) = parts.iter().map(|p| (p.0, brightness(p.1) / whole.max(1e-9))).find(|p| p.1 > 0.6) {
        say(&format!("{:.0}% of its light comes from {name}", part * 100.0));
    }
    if s.sunlit < 0.02 {
        say("the sun doesn't get here: it is in a shadow, faces away, or the sun is down");
    }
    if brightness(s.color) < 0.02 && s.metal < 0.5 {
        say("its material is nearly black, so light hardly shows on it");
    }
    if s.metal > 0.5 && s.roughness < 0.3 {
        say("smooth metal only shows what it mirrors: look at what is around it");
    }
    if told.water.as_ref().is_some_and(|w| brightness(w.stays) < 0.1) {
        say("hardly anything of the ground gets through this much water: raise water.clear to see it");
    }
    out
}
