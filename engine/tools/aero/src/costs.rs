//! What each scene of a check cost, next to what it cost when its pictures were kept. Only a hint: a computer that does
//! something else at the same time is slower too.
use std::collections::BTreeMap;
use std::path::Path;

/// Microseconds, by what took them.
type Costs = BTreeMap<String, f32>;
/// Less than this isn't worth a word, and neither is less than this part more.
const LEAST: f32 = 250.0;
const MORE: f32 = 1.35;
const WAIT: &str = "picture: for the gpu";

/// From the answer to `perf`: `tick 12 us ..: physics 5, ..`, `picture 9 us ..` and `gpu 1.6 ms ..: draw 0.1, ..`.
fn read(log: &str) -> Costs {
    let mut out = Costs::new();
    for line in log.lines() {
        let (Some(what), Some(first)) = (line.split(' ').next(), line.split(' ').nth(1).and_then(|n| n.parse::<f32>().ok())) else { continue };
        let scale = match what {
            "tick" if line.contains(" us of ") => 1.0,
            "picture" => 1.0,
            "gpu" => 1000.0,
            _ => continue,
        };
        out.insert(what.into(), first * scale);
        // Passes with the same name count together.
        for part in line.rsplit_once(": ").map_or("", |l| l.1).split(", ") {
            if let Some((name, Ok(cost))) = part.rsplit_once(' ').map(|(n, c)| (n, c.parse::<f32>())) {
                *out.entry(format!("{what}: {name}")).or_default() += cost * scale;
            }
        }
    }
    out
}

fn logs(folder: &Path) -> BTreeMap<String, Costs> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let named = files.filter(|p| p.extension().is_none() && p.is_file() && p.with_extension("png").is_file());
    named.filter_map(|p| Some((p.file_name()?.to_string_lossy().to_string(), read(&std::fs::read_to_string(&p).ok()?)))).collect()
}

/// What was kept, by scene.
fn known(kept: &Path) -> BTreeMap<String, Costs> {
    let mut all: BTreeMap<String, Costs> = BTreeMap::new();
    for line in std::fs::read_to_string(kept.join("costs.txt")).unwrap_or_default().lines() {
        let mut words = line.splitn(3, ' ');
        if let (Some(scene), Some(Ok(cost)), Some(what)) = (words.next(), words.next().map(str::parse), words.next()) {
            all.entry(scene.into()).or_default().insert(what.into(), cost);
        }
    }
    all
}

/// Scenes that weren't run keep what they had.
pub fn keep(folder: &Path, kept: &Path) -> Result<(), String> {
    let mut text = String::new();
    let mut all = known(kept);
    all.extend(logs(folder));
    for (scene, costs) in all {
        for (what, cost) in costs.iter().filter(|c| *c.1 >= 50.0) {
            text += &format!("{scene} {cost:.0} {what}\n");
        }
    }
    std::fs::write(kept.join("costs.txt"), text).map_err(|e| e.to_string())
}

/// One line for each scene that is clearly slower or faster than before, with what changed most.
pub fn compare(folder: &Path, kept: &Path) -> Vec<String> {
    let before = known(kept);
    let mut out = Vec::new();
    let logs = logs(folder);
    // Small chips change their clock as they like. If most scenes are as much faster, it is that.
    let mut clocks: BTreeMap<&str, Vec<f32>> = BTreeMap::new();
    for (scene, now) in &logs {
        if let (Some(old), Some(new)) = (before.get(scene).and_then(|b| b.get("gpu")), now.get("gpu")) {
            clocks.entry(scene.rsplit('-').next().unwrap_or("")).or_default().push(new / old.max(1.0));
        }
    }
    let clocks: BTreeMap<&str, f32> = clocks.into_iter().map(|(gpu, mut all)| {
        all.sort_by(f32::total_cmp);
        (gpu, if all.len() < 5 { 1.0 } else { all[all.len() / 2] })
    }).collect();
    for (gpu, times) in clocks.iter().filter(|c| *c.1 > 1.25 || *c.1 < 0.8) {
        out.push(format!("faster: {gpu}: half of all scenes took {times:.2} of the time or less on the GPU, so its clock was another. That is taken out below").replace("faster", if *times > 1.0 { "slower" } else { "faster" }));
    }
    for (scene, now) in &logs {
        let Some(old) = before.get(scene) else { continue };
        let clock = clocks.get(scene.rsplit('-').next().unwrap_or("")).copied().unwrap_or(1.0);
        for whole in ["tick", "picture", "gpu"] {
            let of = |costs: &Costs, what: &str| costs.get(what).copied().unwrap_or(0.0);
            // To wait for the graphics chip is no work, and what the chip does counts by itself.
            let work = |costs: &Costs| of(costs, whole) - if whole == "picture" { of(costs, WAIT) } else { 0.0 };
            let (a, b) = (work(old) * if whole == "gpu" { clock } else { 1.0 }, work(now));
            if (a - b).abs() < LEAST || b < a * MORE && a < b * MORE {
                continue;
            }
            let word = if b > a { "slower" } else { "faster" };
            let parts = now.keys().chain(old.keys()).filter(|k| k.strip_prefix(whole).is_some_and(|r| r.starts_with(": ")) && *k != WAIT);
            let by = |k: &str| (of(now, k) - of(old, k) * if whole == "gpu" { clock } else { 1.0 }) * (b - a).signum();
            let most = parts.max_by(|x, y| by(x).total_cmp(&by(y))).map(|k| format!(", most of it {k}: {:.0} -> {:.0}", of(old, k), of(now, k)));
            out.push(format!("{word}: {scene} {whole} {a:.0} -> {b:.0} us{}", most.unwrap_or_default()));
        }
    }
    out
}

#[test]
fn says_what_got_slower() {
    let folder = std::env::temp_dir().join(format!("aero-costs-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let write = |gpu: &str| {
        std::fs::write(folder.join("a-fast.png"), "").unwrap();
        std::fs::write(folder.join("a-fast"), format!("tick 40\ntick 100 us of 16666, worst part in 10 s 9: physics 90\n{gpu}\n")).unwrap();
    };
    write("gpu 1.50 ms at 640x360, 4 things: draw 0.50, air 0.20, air 0.20");
    keep(&folder, &folder).unwrap();
    assert!(compare(&folder, &folder).is_empty());
    write("gpu 3.00 ms at 640x360, 4 things: draw 0.60, air 0.90, air 0.90");
    assert_eq!(compare(&folder, &folder), ["slower: a-fast gpu 1500 -> 3000 us, most of it gpu: air: 400 -> 1800"]);
    std::fs::remove_dir_all(&folder).unwrap();
}
