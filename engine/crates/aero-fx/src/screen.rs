//! Screen-space juice effects as data: trauma shake, hit pause, flash, chromatic pulse, slow motion.
use aero_math::{noise, Vec2, Vec3, Vec4};

/// Per-frame evaluated screen-effect outputs read by the camera, time controller, and finish pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenFxOutput {
    pub shake_offset: Vec2,
    pub shake_roll: f32,
    /// Scaled `dt` multiplier (`0.0` during hit pause, `< 1.0` during slow motion).
    pub time_scale: f32,
    pub hit_paused: bool,
    pub flash: Vec4,
    pub chromatic: f32,
}

/// Stateful screen-effect controller stepped strictly by `dt` seconds.
#[derive(Clone, Debug)]
pub struct ScreenFxState {
    pub trauma: f32,
    pub trauma_decay: f32,
    pub max_shake_offset: Vec2,
    pub max_shake_roll: f32,
    pub hit_pause_remaining: f32,
    pub flash_color: Vec4,
    pub flash_strength: f32,
    pub flash_decay: f32,
    pub chromatic_strength: f32,
    pub chromatic_decay: f32,
    pub slow_mo_scale: f32,
    pub slow_mo_remaining: f32,
    pub clock: f32,
    pub seed: u32,
}

impl Default for ScreenFxState {
    fn default() -> Self {
        Self {
            trauma: 0.0,
            trauma_decay: 1.6,
            max_shake_offset: Vec2::new(0.06, 0.045),
            max_shake_roll: 0.04,
            hit_pause_remaining: 0.0,
            flash_color: Vec4::ONE,
            flash_strength: 0.0,
            flash_decay: 4.0,
            chromatic_strength: 0.0,
            chromatic_decay: 3.5,
            slow_mo_scale: 1.0,
            slow_mo_remaining: 0.0,
            clock: 0.0,
            seed: 42,
        }
    }
}

impl ScreenFxState {
    pub fn new(seed: u32) -> Self {
        Self { seed, ..Self::default() }
    }

    pub fn add_trauma(&mut self, amount: f32) {
        if amount.is_finite() && amount > 0.0 {
            self.trauma = (self.trauma + amount).clamp(0.0, 1.0);
        }
    }

    pub fn trigger_hit_pause(&mut self, seconds: f32) {
        if seconds.is_finite() && seconds > 0.0 {
            self.hit_pause_remaining = self.hit_pause_remaining.max(seconds);
        }
    }

    pub fn trigger_flash(&mut self, color: Vec4, strength: f32, decay: f32) {
        self.flash_color = color;
        self.flash_strength = strength.clamp(0.0, 4.0);
        self.flash_decay = decay.max(0.01);
    }

    pub fn trigger_chromatic(&mut self, strength: f32, decay: f32) {
        self.chromatic_strength = self.chromatic_strength.max(strength.clamp(0.0, 2.0));
        self.chromatic_decay = decay.max(0.01);
    }

    pub fn trigger_slow_mo(&mut self, scale: f32, seconds: f32) {
        self.slow_mo_scale = scale.clamp(0.05, 1.0);
        self.slow_mo_remaining = self.slow_mo_remaining.max(seconds.max(0.0));
    }

    /// Advance all screen effects by unscaled `dt` seconds and return current outputs.
    pub fn step(&mut self, dt: f32) -> ScreenFxOutput {
        let dt = dt.clamp(0.0, 0.25);
        self.clock += dt;
        let hit_paused = self.hit_pause_remaining > 0.0;
        if hit_paused {
            self.hit_pause_remaining = (self.hit_pause_remaining - dt).max(0.0);
        }
        let time_scale = if hit_paused {
            0.0
        } else if self.slow_mo_remaining > 0.0 {
            self.slow_mo_remaining = (self.slow_mo_remaining - dt).max(0.0);
            self.slow_mo_scale
        } else {
            self.slow_mo_scale = 1.0;
            1.0
        };
        let shake_amt = self.trauma * self.trauma;
        let t = self.clock * 28.0;
        let sx = noise::perlin(Vec3::new(t, 0.3, 0.7), self.seed) * self.max_shake_offset.x * shake_amt;
        let sy = noise::perlin(Vec3::new(t, 11.7, 2.1), self.seed.wrapping_add(1))
            * self.max_shake_offset.y
            * shake_amt;
        let roll = noise::perlin(Vec3::new(t, 23.4, 5.9), self.seed.wrapping_add(2))
            * self.max_shake_roll
            * shake_amt;
        self.trauma = (self.trauma - self.trauma_decay * dt).max(0.0);
        let flash = Vec4::new(
            self.flash_color.x,
            self.flash_color.y,
            self.flash_color.z,
            self.flash_color.w * self.flash_strength,
        );
        self.flash_strength = (self.flash_strength - self.flash_decay * dt).max(0.0);
        let chromatic = self.chromatic_strength;
        self.chromatic_strength = (self.chromatic_strength - self.chromatic_decay * dt).max(0.0);
        ScreenFxOutput {
            shake_offset: Vec2::new(sx, sy),
            shake_roll: roll,
            time_scale,
            hit_paused,
            flash,
            chromatic,
        }
    }
}
