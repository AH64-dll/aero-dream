//! What a player's settings mean on this card.
use aero_gpu::Gpu;
use aero_script::Graphics;

/// What is drawn, and how.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Chosen {
    pub traces: bool,
    /// Half of the rays, and simpler smoke.
    pub spares: bool,
    /// 0 none, 1 simple, 2 soft. Rays have their own.
    pub shadows: u32,
    pub has_corners: bool,
    pub blurs: bool,
    pub grass: f32,
    /// Everything in one go, and nothing of the above: see plain.rs.
    pub is_plain: bool,
}

impl Chosen {
    pub fn of(graphics: Option<Graphics>, gpu: &Gpu) -> Chosen {
        Chosen::on(graphics, gpu.has_ray_query, gpu.is_fast, gpu.is_processor)
    }

    fn on(graphics: Option<Graphics>, can_trace: bool, is_fast: bool, is_processor: bool) -> Chosen {
        let all = Chosen { traces: can_trace, spares: false, shadows: 2, has_corners: true, blurs: true, grass: 1.0, is_plain: false };
        let Some(g) = graphics else { return all };
        let level = match g.level {
            0 if is_processor => 5,
            0 if is_fast && can_trace => 3,
            0 if is_fast => 2,
            0 => 1,
            level => level,
        };
        let one = match level {
            1 => Chosen { traces: false, spares: true, shadows: 1, blurs: false, ..all },
            2 => Chosen { spares: true, blurs: false, ..all },
            3 => all,
            5 => Chosen { traces: false, spares: true, shadows: 1, has_corners: false, blurs: false, is_plain: true, ..all },
            _ => Chosen { traces: can_trace && g.rays > 0, spares: g.rays < 2, shadows: g.shadows, has_corners: g.corners != 0, blurs: g.blur != 0, ..all },
        };
        Chosen { grass: g.grass.clamp(0.0, 1.0), ..one }
    }

    /// Whether the cheap ways of the shaders do.
    pub fn is_simple(&self) -> bool {
        !self.traces && self.shadows < 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_script::Component;

    #[test]
    fn a_processor_draws_plainly_only_where_the_game_lets_players_choose() {
        let level = |level| Some(Graphics { level, ..Graphics::start() });
        assert!(!Chosen::on(None, true, false, true).is_plain, "pictures of older scenes stay as they are");
        assert!(Chosen::on(level(0), true, false, true).is_plain);
        assert!(!Chosen::on(level(1), true, false, true).is_plain, "whoever asks for another gets it");
        assert!(!Chosen::on(level(0), true, true, false).is_plain && Chosen::on(level(0), true, true, false).traces);
        assert!(!Chosen::on(level(0), false, false, false).is_plain, "a small graphics chip has the light level");
        let asked = Chosen::on(level(5), true, true, false);
        assert!(asked.is_plain && !asked.traces, "anybody may ask for it");
    }
}
