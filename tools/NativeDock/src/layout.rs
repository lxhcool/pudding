use crate::appearance::{Appearance, DOCK_LOWER_PADDING};

const GAP: f64 = 7.;
const CELL_PADDING: f64 = 7.;

#[derive(Clone, Copy, Default)]
pub struct IconPlacement {
    pub left: f64,
    pub top: f64,
    pub size: f64,
    pub hit_padding: f64,
}

#[derive(Clone, Copy, Default)]
pub struct Hover {
    growth: f64,
    velocity: f64,
}

impl Hover {
    pub fn at(growth: f64) -> Self {
        Self {
            growth,
            velocity: 0.,
        }
    }

    pub fn advance(&mut self, target: f64, elapsed: f64) -> bool {
        let offset = self.growth - target;
        let decay = (-22. * elapsed).exp();
        let initial = self.velocity + 22. * offset;
        let moving = self.growth != target || self.velocity != 0.;
        self.growth = target + (offset + initial * elapsed) * decay;
        self.velocity = (self.velocity - 22. * initial * elapsed) * decay;
        if (self.growth - target).abs() < 0.002 && self.velocity.abs() < 0.03 {
            self.growth = target;
            self.velocity = 0.;
        }
        moving
    }
}

pub struct Layout {
    edge: f64,
    gap: f64,
    density: f64,
    icon: f64,
    hover: f64,
    pub height: f64,
    pub row_width: f64,
    pub width: f64,
    pub host_width: f64,
}

impl Layout {
    pub fn max_visible_slots(appearance: &Appearance, work_width: f64, system_width: f64) -> usize {
        let available = (work_width - 16. - 2. * appearance.horizontal_padding - system_width).max(140.);
        let min_icon = (appearance.controls.icon_size * 0.75).clamp(24., 32.);
        let slot_pitch = min_icon + GAP + CELL_PADDING * 0.75;
        ((available + GAP) / slot_pitch).floor().max(4.) as usize
    }

    pub fn new(appearance: &Appearance, count: usize, work_width: f64, system_width: f64) -> Self {
        let available = work_width - 16.;
        let spaces = count.saturating_sub(1) as f64;
        let count = count as f64;
        let padding = appearance.horizontal_padding;
        let fixed = 2. * padding + spaces * GAP + system_width;
        let density =
            |size: f64| ((available - fixed) / (count * (size + CELL_PADDING))).clamp(0.2, 1.);
        let icon_size = appearance.controls.icon_size;
        let scale = density(icon_size);
        let gap = GAP + CELL_PADDING * scale;
        let icon = icon_size * scale;
        let height = appearance.height();
        let edge = ((height - DOCK_LOWER_PADDING - icon) / 2. + 1.).max(10.);
        let row_width = 2. * edge + count * icon + spaces * gap;
        let largest_width = fixed + count * (48. + CELL_PADDING) * density(48.);
        Self {
            edge,
            gap,
            density: scale,
            icon,
            hover: appearance.controls.hover_scale - 1.,
            height,
            row_width,
            width: row_width + system_width,
            host_width: largest_width.max(available.min(230.)).ceil(),
        }
    }

    pub fn content_center(&self) -> f64 {
        (self.height - DOCK_LOWER_PADDING) / 2.
    }

    pub fn indicator_center(&self) -> f64 {
        self.height - 5.5 - DOCK_LOWER_PADDING / 2.
    }

    fn icon_top(&self, growth: f64) -> f64 {
        (self.content_center() - self.icon / 2.).max(4.) - growth - (growth / 2.).min(6.)
    }

    pub fn menu_overhang(&self) -> f64 {
        // Include the upward click animation before the system menu takes focus.
        (4. - self.icon_top(self.icon * self.hover)).max(0.)
    }

    pub fn target(&self, index: usize, pointer: f64) -> f64 {
        let pitch = self.icon + self.gap;
        let center = self.edge + self.icon / 2. + index as f64 * pitch;
        let phase = ((pointer - center).abs() / (1.85 * pitch)).min(1.);
        self.hover * (1. + (std::f64::consts::PI * phase).cos()) / 2.
    }

    pub fn arrange(&self, states: &[Hover], positions: &mut Vec<IconPlacement>) {
        let spaces = states.len().saturating_sub(1) as f64;
        let minimum_edge = self.edge.min(6.);
        let room = 2. * (self.edge - minimum_edge) + spaces * (self.gap - 5.).max(0.);
        let growth_at = |state: &Hover| self.icon * state.growth.clamp(0., self.hover);
        let total_growth: f64 = states.iter().map(growth_at).sum();
        let used = room.min(total_growth);
        let growth_limit = if total_growth > 0. {
            used / total_growth
        } else {
            1.
        };
        let spacing = if room > 0. { (room - used) / room } else { 1. };
        let mut left = minimum_edge + (self.edge - minimum_edge) * spacing;
        let gap = 5. + (self.gap - 5.).max(0.) * spacing;

        positions.clear();
        positions.extend(states.iter().map(|state| {
            let growth = growth_at(state) * growth_limit;
            let size = self.icon + growth;
            let rect = IconPlacement {
                left,
                top: self.icon_top(growth),
                size,
                hit_padding: 2. * self.density * size / self.icon,
            };
            left += size + gap;
            rect
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_menu_clears_the_largest_hover_and_click_lift() {
        for size in [16., 28., 48.] {
            for magnification in [1., 1.59, 1.75] {
                let mut appearance = Appearance::default();
                appearance.controls.icon_size = size;
                appearance.controls.hover_scale = magnification;
                let layout = Layout::new(&appearance, 18, 1100., 250.);
                let mut positions = Vec::new();
                let states = [Hover {
                    growth: magnification - 1.,
                    velocity: 0.,
                }; 18];
                layout.arrange(&states, &mut positions);
                assert!(positions[0].top - 4. >= -layout.menu_overhang() - 0.001);
            }
        }
    }

    #[test]
    fn magnification_lifts_about_the_resting_bottom_edge() {
        let mut appearance = Appearance::default();
        appearance.controls.hover_scale = 1.75;
        for size in [16., 28., 48.] {
            appearance.controls.icon_size = size;
            let layout = Layout::new(&appearance, 5, 1920., 192.);
            let mut states = [Hover::default(); 5];
            let center = layout.edge + layout.icon / 2. + 2. * (layout.icon + layout.gap);
            let mut positions = Vec::new();
            layout.arrange(&states, &mut positions);
            let rest_top = positions[2].top;
            let expected_top = (((size + 22.).max(48.) - size) / 2.).max(4.);
            assert!((rest_top - expected_top).abs() < 0.001);
            assert!((layout.height - (2. * rest_top + size) - DOCK_LOWER_PADDING).abs() < 0.001);
            assert!((layout.height - layout.indicator_center() - 6.5).abs() < 0.001);
            for (index, state) in states.iter_mut().enumerate() {
                for _ in 0..30 {
                    state.advance(layout.target(index, center), 0.016);
                }
            }
            layout.arrange(&states, &mut positions);
            let growth = positions[2].size - size;
            assert!(positions[2].size > positions[1].size && positions[1].size > size);
            assert!((positions[2].top - (rest_top - growth - (growth / 2.).min(6.))).abs() < 0.001);
            assert_eq!(positions[0].size, size);
        }
    }
}
