use crate::appearance::{Appearance, BASE_ICON_SIZE, DOCK_LOWER_PADDING};

const GAP: f64 = 7.;
const CELL_PADDING: f64 = 7.;
const APP_ROW_END_PADDING: f64 = 12.;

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
    search_width: f64,
    gap: f64,
    pub icon: f64,
    hover: f64,
    pub height: f64,
    pub strip_left: f64,
    pub strip_right: f64,
    pub width: f64,
}

impl Layout {
    fn row_width(appearance: &Appearance, count: usize) -> f64 {
        2. * appearance.horizontal_padding + count as f64 * BASE_ICON_SIZE
            + count.saturating_sub(1) as f64 * (GAP + CELL_PADDING)
    }

    // Choose the overflow boundary at the default size so zooming keeps the same items.
    pub fn slot_capacity(appearance: &Appearance, dpi: f64, width_px: f64, system_width: f64) -> usize {
        let available = width_px / dpi - 16. - 2. * appearance.horizontal_padding - system_width;
        let gap = GAP + CELL_PADDING;
        ((available + gap) / (BASE_ICON_SIZE + gap)).floor().max(4.) as usize
    }

    pub fn drawing_scale(
        appearance: &Appearance, dpi: f64, width_px: f64, system_width: f64, count: usize,
    ) -> f64 {
        let required_width = Self::row_width(appearance, count) + system_width + 16.;
        (dpi * appearance.controls.dock_scale).min(width_px.max(1.) / required_width)
    }

    pub fn new(appearance: &Appearance, count: usize, system_width: f64) -> Self {
        let row_width = Self::row_width(appearance, count);
        let extra_edge = (appearance.horizontal_padding - APP_ROW_END_PADDING).max(0.);
        Self {
            edge: appearance.horizontal_padding,
            search_width: 0.,
            gap: GAP + CELL_PADDING,
            icon: BASE_ICON_SIZE,
            hover: appearance.controls.hover_scale - 1.,
            height: appearance.height(),
            strip_left: row_width - extra_edge - appearance.horizontal_padding.min(4.),
            strip_right: row_width + system_width - extra_edge,
            width: row_width + system_width,
        }
    }

    // The search button occupies part of the reserved non-app width. Keeping
    // it out of the tile array preserves pin, drag-and-drop and overflow indices.
    pub fn with_search(mut self, width: f64) -> Self {
        self.search_width = width;
        self.strip_left += width;
        self
    }

    pub fn search_center(&self, slots: &[IconPlacement]) -> Option<f64> {
        if self.search_width == 0. { return None; }
        let start = slots.first()?;
        let next = slots.get(1)?;
        Some((start.left + start.size + next.left) * 0.5)
    }

    pub fn search_hit(&self, slots: &[IconPlacement], x: f64, y: f64) -> bool {
        self.search_center(slots).is_some_and(|mid| (x-mid).abs() <= 15.)
            && (y-self.content_center()).abs() <= 16.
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
        let center = self.edge + self.icon / 2. + index as f64 * pitch
            + if index > 0 { self.search_width } else { 0. };
        let phase = ((pointer - center).abs() / (1.85 * pitch)).min(1.);
        self.hover * (1. + (std::f64::consts::PI * phase).cos()) / 2.
    }

    pub fn arrange(&self, states: &[Hover], positions: &mut Vec<IconPlacement>) {
        let spaces = states.len().saturating_sub(1) as f64;
        let minimum_edge = (self.edge - APP_ROW_END_PADDING).max(0.) + self.edge.min(6.);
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
        positions.extend(states.iter().enumerate().map(|(index,state)| {
            if index == 1 { left += self.search_width; }
            let growth = growth_at(state) * growth_limit;
            let size = self.icon + growth;
            let rect = IconPlacement {
                left,
                top: self.icon_top(growth),
                size,
                hit_padding: 2. * size / self.icon,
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
    fn search_reserves_a_gap_without_changing_tile_indices() {
        let style = Appearance::default();
        let base = Layout::new(&style, 6, 300.);
        let layout = Layout::new(&style, 6, 332.).with_search(32.);
        let mut slots = vec![];
        let mut old = vec![];
        for pointer in [f64::INFINITY, 34., 72., 112.] {
            let states:Vec<_>=(0..6).map(|i| Hover::at(layout.target(i,pointer))).collect();
            layout.arrange(&states,&mut slots);
            base.arrange(&states,&mut old);
            assert_eq!(slots.len(),old.len());
            assert_eq!(slots[0].left,old[0].left);
            assert!((slots[1].left-old[1].left-32.).abs()<0.001);
            let x = layout.search_center(&slots).unwrap();
            assert!(x-15. > slots[0].left+slots[0].size);
            assert!(x+15. < slots[1].left);
            assert!(layout.search_hit(&slots,x,layout.content_center()));
            assert!(!base.search_hit(&old,x,layout.content_center()));
        }
        assert_eq!(layout.strip_left-base.strip_left,32.);
        assert_eq!(layout.strip_right-base.strip_right,32.);
        assert_eq!(layout.width-base.width,32.);
    }


    #[test]
    fn extra_outer_padding_does_not_move_icons_relative_to_the_system_strip() {
        let mut appearance = Appearance::default();
        appearance.horizontal_padding = 12.;
        let original = Layout::new(&appearance, 6, 271.);
        appearance.horizontal_padding += 6.;
        let padded = Layout::new(&appearance, 6, 271.);
        assert_eq!(padded.width - original.width, 12.);
        assert_eq!(padded.strip_left - original.strip_left, 6.);
        assert_eq!(padded.strip_right - original.strip_right, 6.);
        let hover = [Hover::at(0.075); 6];
        let (mut previous, mut next) = (Vec::new(), Vec::new());
        original.arrange(&hover, &mut previous);
        padded.arrange(&hover, &mut next);
        for (original, padded) in previous.iter().zip(next) {
            assert!((padded.left - original.left - 6.).abs() < 0.0001);
            assert_eq!(padded.size, original.size);
        }
    }

    #[test]
    fn narrow_work_areas_fit_the_system_strip_and_four_accessible_slots() {
        for width in [320., 600., 1280., 1920.] {
            let mut appearance = Appearance::default();
            appearance.controls.dock_scale = 1.5;
            let system = 498.;
            let slots = Layout::slot_capacity(&appearance, 1.5, width, system);
            let scale = Layout::drawing_scale(&appearance, 1.5, width, system, slots);
            let layout = Layout::new(&appearance, slots, system);
            assert!(slots >= 4);
            assert!(layout.width * scale <= width + 0.001);
            assert_eq!(layout.icon, BASE_ICON_SIZE);
        }
    }

    #[test]
    fn a_crowded_dock_never_shrinks_as_the_slider_increases() {
        let mut appearance = Appearance::default();
        let dpi = 1.5;
        let width = 2560.;
        let system = 498.;
        let slots = Layout::slot_capacity(&appearance, dpi, width, system);
        let mut last = 0.;
        for percent in 50..=150 {
            appearance.controls.set_size_percent(f64::from(percent));
            assert_eq!(Layout::slot_capacity(&appearance, dpi, width, system), slots);
            let scale = Layout::drawing_scale(&appearance, dpi, width, system, slots);
            let layout = Layout::new(&appearance, slots, system);
            let pixels = layout.width * scale;
            assert!(pixels + 0.0001 >= last && pixels <= width);
            last = pixels;
        }
    }

    #[test]
    fn start_menu_clears_the_largest_hover_and_click_lift() {
        for scale in [0.5, 1., 1.5] {
            for magnification in [1., 1.59, 1.75] {
                let mut appearance = Appearance::default();
                appearance.controls.dock_scale = scale;
                appearance.controls.hover_scale = magnification;
                let layout = Layout::new(&appearance, 18, 250.);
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
        let size = BASE_ICON_SIZE;
        let layout = Layout::new(&appearance, 5, 192.);
        let mut states = [Hover::default(); 5];
        let center = layout.edge + layout.icon / 2. + 2. * (layout.icon + layout.gap);
        let mut positions = Vec::new();
        layout.arrange(&states, &mut positions);
        let rest_top = positions[2].top;
        let expected_top = (appearance.height - size) / 2.;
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
