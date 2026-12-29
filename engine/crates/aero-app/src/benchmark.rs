//! Collect consecutive real-time frames without a window or a readback. No sampling
//! through the control socket. GPU timers describe the last completed command buffer.
use crate::{Result, show::Show};
use aero_codec::{JsonValue as J, write_json};
use std::{
    collections::BTreeMap,
    fmt::Write,
    fs,
    path::Path,
    time::{Duration, Instant},
};

const WARM: Duration = Duration::from_secs(3);

pub struct Benchmark {
    duration: Duration,
    start: Option<Instant>,
    last: Option<Instant>,
    wall: Vec<f64>,
    gpu: Vec<f64>,
    waits: Vec<f64>,
    zones: BTreeMap<&'static str, f64>,
    trace: String,
}

fn stats(mut v: Vec<f64>) -> J {
    if v.is_empty() {
        return J::Null;
    }
    v.sort_unstable_by(f64::total_cmp);
    let rank = |p: usize| J::Number(v[(v.len() * p).div_ceil(100) - 1]);
    J::Object(vec![
        ("samples".into(), J::Number(v.len() as f64)),
        ("median".into(), rank(50)),
        ("p95".into(), rank(95)),
        ("p99".into(), rank(99)),
        ("max".into(), rank(100)),
    ])
}

impl Benchmark {
    pub fn new(seconds: u32) -> Self {
        Self {
            duration: Duration::from_secs(seconds.into()),
            start: None,
            last: None,
            wall: Vec::new(),
            gpu: Vec::new(),
            waits: Vec::new(),
            zones: BTreeMap::new(),
            trace: "elapsed_s,tick,frame_ms,completed_gpu_ms,wait_ms,things,clusters\n".into(),
        }
    }

    pub fn frame(&mut self, show: &Show, tick: u64, state: &Path) -> Result<bool> {
        let now = Instant::now();
        let first = *self.start.get_or_insert(now);
        if now - first < WARM {
            return Ok(false);
        }
        let Some(last) = self.last.replace(now) else {
            self.start = Some(now - WARM);
            return Ok(false);
        };
        let elapsed = now - first - WARM;
        let ms = (now - last).as_secs_f64() * 1000.;
        let t = show.gpu.timings();
        self.wall.push(ms);
        self.waits.push(show.waited as f64);
        if t.total > 0.0 && t.total.is_finite() {
            self.gpu.push(t.total as f64);
            for &(name, cost) in &t.zones {
                if cost.is_finite() {
                    *self.zones.entry(name).or_default() += cost as f64;
                }
            }
        }
        writeln!(
            self.trace,
            "{:.6},{tick},{ms:.5},{:.5},{:.5},{},{}",
            elapsed.as_secs_f64(),
            t.total,
            show.waited,
            show.scene.count(),
            show.renderer.clusters
        )
        .unwrap();
        if elapsed < self.duration {
            return Ok(false);
        }
        let csv = state.join("frames.csv");
        let report = state.join("benchmark.json");
        let n = self.wall.len() as f64;
        let m = self.gpu.len().max(1) as f64;
        let mut passes: Vec<_> = self.zones.iter().collect();
        passes.sort_by(|a, b| b.1.total_cmp(a.1));
        let [w, h] = show.size;
        let data = J::Object(vec![
            ("mode".into(), J::String("offscreen-realtime".into())),
            ("gpu".into(), J::String(show.gpu.name.clone())),
            ("size".into(), J::String(format!("{w}x{h}"))),
            ("scale".into(), J::Number(show.pixels.scale as f64)),
            ("spare".into(), J::Bool(show.pixels.spares)),
            ("ray_query".into(), J::Bool(show.gpu.has_ray_query)),
            ("mesh_shader".into(), J::Bool(show.gpu.has_mesh_shader)),
            ("shader_sha256".into(), J::String(show.shader_hash.clone())),
            ("warmup_s".into(), J::Number(WARM.as_secs_f64())),
            ("duration_s".into(), J::Number(elapsed.as_secs_f64())),
            ("fps".into(), J::Number(n / elapsed.as_secs_f64())),
            ("frame_ms".into(), stats(std::mem::take(&mut self.wall))),
            ("gpu_ms".into(), stats(std::mem::take(&mut self.gpu))),
            ("wait_ms".into(), stats(std::mem::take(&mut self.waits))),
            (
                "mean_pass_ms".into(),
                J::Object(
                    passes
                        .into_iter()
                        .map(|(&name, &v)| (name.to_owned(), J::Number(v / m)))
                        .collect(),
                ),
            ),
            (
                "warnings".into(),
                J::Array(
                    show.renderer
                        .troubles
                        .iter()
                        .cloned()
                        .map(J::String)
                        .collect(),
                ),
            ),
            (
                "trace".into(),
                J::String(csv.to_string_lossy().into_owned()),
            ),
        ]);
        fs::write(&csv, &self.trace).map_err(|e| format!("{}: {e}", csv.display()))?;
        fs::write(&report, write_json(&data, true))
            .map_err(|e| format!("{}: {e}", report.display()))?;
        eprintln!("benchmark {}", report.display());
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn no_samples_are_unknown_and_tail_is_nearest_rank() {
        use super::*;
        assert!(matches!(stats(Vec::new()), J::Null));
        let result = stats((1..=100).rev().map(|n| n as f64).collect());
        for (k, n) in [("median", 50), ("p95", 95), ("p99", 99), ("max", 100)] {
            assert_eq!(result.get(k).unwrap().as_usize(), Some(n));
        }
    }
}
