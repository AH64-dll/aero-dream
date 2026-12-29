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
}

impl Chosen {
    pub fn of(graphics: Option<Graphics>, gpu: &Gpu) -> Chosen {
        Chosen::on(graphics, gpu.has_ray_query, gpu.is_fast)
    }

    fn on(graphics: Option<Graphics>, can_trace: bool, is_fast: bool) -> Chosen {
        let all = Chosen { traces: can_trace, spares: false, shadows: 2, has_corners: true, blurs: true, grass: 1.0 };
        let Some(g) = graphics else { return all };
        let level = match g.level {
            0 if is_fast && can_trace => 3,
            0 if is_fast => 2,
            0 => 1,
            level => level,
        };
        let one = match level {
            1 => Chosen { traces: false, spares: true, shadows: 1, blurs: false, ..all },
            2 => Chosen { spares: true, blurs: false, ..all },
            3 => all,
            _ => Chosen { traces: can_trace && g.rays > 0, spares: g.rays < 2, shadows: g.shadows, has_corners: g.corners != 0, blurs: g.blur != 0, ..all },
        };
        Chosen { grass: g.grass.clamp(0.0, 1.0), ..one }
    }

    /// Whether the cheap ways of the shaders do.
    pub fn is_simple(&self) -> bool {
        !self.traces && self.shadows < 2
    }
}
