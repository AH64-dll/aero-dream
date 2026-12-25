//! Utility AI scoring with response curves, compensation factor, and deterministic hysteresis.
use aero_math::{exp, powf};

/// Curve mapping normalized input `[0, 1]` to desirability `[0, 1]`.
#[derive(Clone, Copy, Debug)]
pub enum ResponseCurve {
    Linear { slope: f32, offset: f32 },
    Quadratic { exponent: f32 },
    Logistic { steepness: f32, midpoint: f32 },
    Inverse,
    Step { threshold: f32 },
}

impl ResponseCurve {
    pub fn eval(self, x: f32) -> f32 {
        let x = if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 };
        match self {
            Self::Linear { slope, offset } => (x * slope + offset).clamp(0.0, 1.0),
            Self::Quadratic { exponent } => powf(x, exponent.max(0.01)).clamp(0.0, 1.0),
            Self::Logistic { steepness, midpoint } => {
                (1.0 / (1.0 + exp(-steepness * (x - midpoint)))).clamp(0.0, 1.0)
            }
            Self::Inverse => (1.0 - x).clamp(0.0, 1.0),
            Self::Step { threshold } => if x >= threshold { 1.0 } else { 0.0 },
        }
    }
}

/// How consideration scores combine into a single action score.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CombineMode {
    WeightedSum,
    Multiplicative,
    Min,
}

/// One scored factor contributing to an action's utility.
#[derive(Clone, Copy, Debug)]
pub struct Consideration {
    pub input_index: usize,
    pub curve: ResponseCurve,
    pub weight: f32,
}

/// Plain-data utility action option.
#[derive(Clone, Debug)]
pub struct UtilityAction {
    pub id: u32,
    pub combine: CombineMode,
    pub considerations: Vec<Consideration>,
    pub bias: f32,
}

impl UtilityAction {
    pub fn score(&self, inputs: &[f32]) -> f32 {
        if self.considerations.is_empty() { return self.bias.max(0.0); }
        let raw = match self.combine {
            CombineMode::WeightedSum => {
                let (mut sum, mut wsum) = (0.0f32, 0.0f32);
                for c in &self.considerations {
                    let x = inputs.get(c.input_index).copied().unwrap_or(0.0);
                    let w = c.weight.max(0.0);
                    sum += c.curve.eval(x) * w;
                    wsum += w;
                }
                if wsum > 1e-6 { sum / wsum } else { 0.0 }
            }
            CombineMode::Multiplicative => {
                let mut prod = 1.0f32;
                let n = self.considerations.len() as f32;
                for c in &self.considerations {
                    let x = inputs.get(c.input_index).copied().unwrap_or(0.0);
                    prod *= c.curve.eval(x);
                }
                // Dave Mark's compensation factor offsets score shrinkage from multiplying many factors.
                let mod_f = 1.0 - 1.0 / n.max(1.0);
                let make_up = (1.0 - prod) * mod_f;
                prod + make_up * prod
            }
            CombineMode::Min => {
                let mut lo = 1.0f32;
                for c in &self.considerations {
                    let x = inputs.get(c.input_index).copied().unwrap_or(0.0);
                    lo = lo.min(c.curve.eval(x));
                }
                lo
            }
        };
        (raw + self.bias).max(0.0)
    }
}

/// Evaluates all actions and selects the highest score with hysteresis and deterministic tie-break.
pub fn choose_utility_action(
    actions: &[UtilityAction],
    inputs: &[f32],
    current_id: Option<u32>,
    hysteresis: f32,
) -> Option<(u32, f32)> {
    let mut best: Option<(u32, f32)> = None;
    let bonus = hysteresis.max(0.0);
    for a in actions {
        let mut s = a.score(inputs);
        if current_id == Some(a.id) { s += bonus; }
        let replace = match best {
            None => true,
            Some((bid, bs)) => s > bs + 1e-6 || ((s - bs).abs() <= 1e-6 && a.id < bid),
        };
        if replace { best = Some((a.id, s)); }
    }
    best
}
