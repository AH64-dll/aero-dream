//! Packs recordings into a file that the engine reads: `cook_motions OUT.amov [OPTION..] [NAME=]FILE.bvh[:FROM:TO]...`.
//! The part of a name before the first underscore is its style. FROM after TO turns it around in time. Options are for the files after them: `--look-up DEGREES`,
//! `--mirror` to add each a second time as in a mirror, `--plain` to stop that, `--rises`
//! for moves that leave the floor. `--stays` for somebody who stays where they are, `--afloat` for swimmers. `--in SECONDS` shortens the next one, most where the person hardly moves,
//! and `--upright PART` takes so much of the next one's lean away. `--other-side` turns the next one around as in a mirror,
//! `--facing DEGREES` turns it to the left, and with `--loop SECONDS` it goes round: its first seconds are used up for that.
//! `NAME=FILE.bvh:A:B:C:D` makes NAME_in, NAME that goes round from B to C, and NAME_out.
use aero_anim::{humanoid_skeleton, Bvh, Finder, Motions, RATE};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("cook_motions OUT.amov [--look-up DEGREES] [--mirror] [--plain] [--rises] [--stays] [--afloat] [--in SECONDS] [--upright PART] [--other-side] [--facing DEGREES] [--loop SECONDS] [NAME=]FILE.bvh[:FROM:TO]...");
        std::process::exit(2);
    }
    let (skeleton, _) = humanoid_skeleton();
    let mut motions = Motions::default();
    let (mut is_mirrored, mut seconds) = (false, None);
    let (mut upright, mut is_other_side, mut lead) = (0.0, false, None);
    let mut words = args[1..].iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--mirror" => is_mirrored = true,
            "--plain" => is_mirrored = false,
            "--rises" => (motions.rises, motions.stays, motions.afloat) = (true, false, false),
            "--stays" => (motions.rises, motions.stays, motions.afloat) = (false, true, false),
            "--afloat" => (motions.rises, motions.stays, motions.afloat) = (false, true, true),
            "--other-side" => is_other_side = true,
            "--facing" => motions.facing = words.next().and_then(|w| w.parse::<f32>().ok()).expect("degrees").to_radians(),
            "--loop" => lead = words.next().and_then(|w| w.parse::<f32>().ok()).map(|s| (s * RATE) as usize),
            "--in" => seconds = words.next().and_then(|w| w.parse::<f32>().ok()),
            "--upright" => upright = words.next().and_then(|w| w.parse::<f32>().ok()).expect("a part"),
            "--look-up" => motions.look_up = words.next().and_then(|w| w.parse::<f32>().ok()).expect("degrees").to_radians(),
            word => {
                let (name, word) = word.split_once('=').map_or((None, word), |(n, w)| (Some(n), w));
                let mut parts = word.split(':');
                let path = parts.next().unwrap_or("");
                let number = |p: Option<&str>| p.and_then(|v| v.parse::<usize>().ok());
                let mut marks: Vec<usize> = parts.by_ref().map(|p| number(Some(p)).unwrap_or_else(|| panic!("{word}: {p} is no frame"))).collect();
                let (from, to) = (marks.first().map_or(0, |m| *m), marks.last().filter(|_| marks.len() > 1).map_or(usize::MAX, |m| *m));
                let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
                let bvh = Bvh::parse(&text).unwrap_or_else(|e| panic!("{path}: {e}"));
                let stem = std::path::Path::new(path).file_stem().map_or(String::new(), |s| s.to_string_lossy().to_lowercase());
                let name = name.unwrap_or(&stem);
                motions.add(name, &bvh, from.min(to), to.max(from), &skeleton).unwrap_or_else(|e| panic!("{path}: {e}"));
                if from > to {
                    motions.reverse(motions.takes.len() - 1);
                }
                motions.straighten(std::mem::take(&mut upright));
                if let Some(seconds) = seconds.take() {
                    motions.quicken(seconds);
                }
                motions.facing = 0.0;
                if std::mem::take(&mut is_other_side) {
                    let last = motions.takes.len() - 1;
                    motions.add_mirrored(last, name).unwrap_or_else(|e| panic!("{path}: {e}"));
                    motions.remove(last);
                }
                if marks.len() == 4 {
                    let of = |frames: usize| (frames as f32 * bvh.frame_time * RATE) as usize;
                    marks = vec![of(marks[1] - marks[0]), of(marks[2] - marks[1])];
                    motions.split(&[&format!("{name}_in"), name, &format!("{name}_out")], &marks).unwrap_or_else(|e| panic!("{path}: {e}"));
                    let lead = lead.take().map_or(9, |l| l).min((marks[1] / 2).min(marks[0]));
                    motions.close(motions.takes.len() - 2, lead).unwrap_or_else(|e| panic!("{path}: {e}"));
                } else if let Some(lead) = lead.take() {
                    motions.round(lead).unwrap_or_else(|e| panic!("{path}: {e}"));
                }
                if is_mirrored {
                    motions.add_mirrored(motions.takes.len() - 1, &format!("{name}-m")).unwrap_or_else(|e| panic!("{path}: {e}"));
                }
            }
        }
    }
    for t in motions.takes.iter().filter(|_| motions.rises || motions.stays) {
        let (first, last) = (t.first as usize, (t.first + t.count) as usize - 1);
        let top = (first..=last).max_by(|a, b| motions.rise_at(*a).total_cmp(&motions.rise_at(*b))).unwrap_or(first);
        let ([ax, az, _], [bx, bz, _]) = (motions.path_at(first), motions.path_at(last));
        let holds = |bit: u8| (first..=last).map(|m| if motions.stands_at(m) & bit != 0 { '#' } else { '.' }).collect::<String>();
        println!("{}: {:.2} s, goes {:.2} m, highest {:.2} m after {:.2} s, ends at {:.2} m", t.name, t.count as f32 / 30.0,
            (bx - ax).hypot(bz - az), motions.rise_at(top), (top - first) as f32 / 30.0, motions.rise_at(last));
        [1, 2, 4, 8].iter().zip(["left foot ", "right foot", "left hand ", "right hand"]).for_each(|(b, n)| println!("  {n} {}", holds(*b)));
    }
    let bytes = motions.to_bytes();
    std::fs::write(&args[0], &bytes).unwrap_or_else(|e| panic!("{}: {e}", args[0]));
    let start = Instant::now();
    let finder = Finder::new(Motions::from_bytes(&bytes).expect("what was just written"));
    println!("{} moments, {} KB, ready in {:.1} ms", finder.motions.len(), bytes.len() / 1024, start.elapsed().as_secs_f64() * 1e3);
}
