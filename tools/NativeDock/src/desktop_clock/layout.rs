use super::ClockConfig;
use crate::appearance::Preferences;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::RECT;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Widget {
    Weather,
    Date,
    Work,
    Sticker,
    Quote,
    Countdown,
    Music,
    Monitor,
    Calendar,
    Task,
    Clock,
}
use Widget::*;
pub const CARDS: [Widget; 10] = [
    Weather, Date, Work, Sticker, Quote, Countdown, Music, Monitor, Calendar, Task,
];
pub const GALLERY: [Widget; 11] = [
    Clock, Weather, Date, Work, Sticker, Quote, Countdown, Music, Monitor, Calendar, Task,
];
pub type Cards = [ClockConfig; CARDS.len()];

impl Widget {
    pub fn name(self) -> &'static str {
        match self {
            Clock => "像素时钟",
            Weather => "天气",
            Date => "日期",
            Work => "下班与发薪",
            Sticker => "文字贴纸",
            Quote => "每日一言",
            Countdown => "倒数日",
            Music => "正在播放",
            Monitor => "系统监控",
            Calendar => "月历",
            Task => "待办计时",
        }
    }
    // Fixed mode uses half-size tracks. Each template picks its own footprint.
    pub fn span(self, size: u8) -> [usize; 2] {
        match self {
            Sticker => [1, 2],
            Countdown | Task if size != 2 => [2, 1],
            Date | Weather if size == 0 => [1, 1],
            Music if size == 0 => [2, 1],
            Music => [4, 2],
            _ => [2, 2],
        }
    }
    pub fn templates(self) -> &'static [u8] {
        match self {
            Weather | Date | Music => &[0, 1],
            Countdown | Task => &[1, 2],
            _ => &[1],
        }
    }
    pub fn fixed_dimensions(self, size: u8) -> [f32; 2] {
        self.span(size).map(|n| n as f32 * FIXED_STEP - FIXED_GAP)
    }
    pub fn compact(self, width: f32) -> bool {
        match self {
            Weather | Date => width < 120.,
            Music => width < 248.,
            _ => false,
        }
    }
    pub fn dimensions(self) -> [f32; 2] {
        match self {
            Clock => [super::WIDTH, super::HEIGHT],
            Sticker => [82., 180.],
            Countdown | Task => [180., 82.],
            Music => [278., 118.],
            Calendar => [224., 224.],
            _ => [180., 180.],
        }
    }
}

pub fn defaults() -> Cards {
    [ClockConfig::default(); CARDS.len()]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order(pub [Widget; CARDS.len()]);
impl Default for Order {
    fn default() -> Self {
        Self([
            Weather, Sticker, Music, Quote, Date, Work, Monitor, Calendar, Countdown, Task,
        ])
    }
}
impl Order {
    pub fn valid(&self) -> bool {
        CARDS.iter().all(|k| self.0.contains(k))
    }
}
#[derive(Debug, Copy, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub clock: ClockConfig,
    pub cards: Cards,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Order>,
    #[serde(default, skip_serializing_if = "Arrangement::is_default")]
    pub arrangement: Arrangement,
}
impl Layout {
    pub fn current(p: &Preferences) -> Self {
        Self {
            clock: p.desktop_clock,
            cards: p.workspace.cards,
            order: p.workspace.card_order,
            arrangement: p.workspace.arrangement,
        }
    }
    pub fn get(&self, k: Widget) -> ClockConfig {
        if k == Clock {
            self.clock
        } else {
            self.cards[k as usize]
        }
    }
    pub fn set(&mut self, k: Widget, c: ClockConfig) {
        if k == Clock {
            self.clock = c
        } else {
            self.cards[k as usize] = c
        }
    }
    pub fn count(&self) -> usize {
        GALLERY.iter().filter(|&&k| self.get(k).enabled).count()
    }
    pub fn valid(&self) -> bool {
        self.arrangement.valid()
            && self.order.is_none_or(|order| order.valid())
            && GALLERY.iter().all(|&k| self.get(k).valid())
    }
    pub fn fields(&self, p: &Preferences) -> [(&'static str, serde_json::Value); 2] {
        let mut workspace = p.workspace;
        workspace.cards = self.cards;
        workspace.card_order = self.order;
        workspace.arrangement = self.arrangement;
        [
            ("Workspace", serde_json::json!(workspace)),
            ("DesktopClock", serde_json::json!(self.clock)),
        ]
    }
    // Legacy freeform layouts keep their reading order. The original coordinates
    // remain untouched until the user edits the arrangement.
    pub fn order(&self) -> Order {
        if let Some(order) = self.order.filter(Order::valid) {
            return order;
        }
        let mut order = Order::default();
        let mut visible: Vec<_> = order
            .0
            .into_iter()
            .filter(|&k| self.get(k).enabled)
            .collect();
        visible.sort_by_key(|&k| {
            let c = self.get(k);
            (c.y, c.x)
        });
        let mut sorted = visible.into_iter();
        for k in &mut order.0 {
            if self.get(*k).enabled {
                *k = sorted.next().unwrap();
            }
        }
        order
    }
    pub fn change(&mut self, kind: Widget, config: ClockConfig) {
        self.order = Some(self.order());
        self.set(kind, config);
    }
    pub fn swap(&mut self, a: Widget, b: Widget) -> bool {
        if self.arrangement.corner(a) != self.arrangement.corner(b)
            || a == b
            || a == Clock
            || b == Clock
            || !self.get(a).enabled
            || !self.get(b).enabled
        {
            return false;
        }
        let mut order = self.order();
        let i = order.0.iter().position(|&k| k == a).unwrap();
        let j = order.0.iter().position(|&k| k == b).unwrap();
        order.0.swap(i, j);
        self.order = Some(order);
        true
    }
    // Insert at a boundary in the original order. Using the original grid for
    // hit testing keeps the destination stable while the preview reflows.
    pub fn drop_fixed(
        &mut self,
        kind: Widget,
        corner: Corner,
        pointer: [f32; 2],
        display: Display,
    ) {
        if kind == Clock {
            return;
        }
        let mut order = self.order();
        let src = order.0.iter().position(|&k| k == kind).unwrap();
        let grid = self.fixed(Space::new(display, self.arrangement.step()));
        let [x, y] = pointer;
        // A long corner group may extend past the screen midpoint. The
        // hovered card takes precedence over the quadrant in that case.
        let corner = CARDS
            .into_iter()
            .find(|&k| {
                grid.get(k)
                    .is_some_and(|[l, t, r, b]| x >= l && x <= r && y >= t && y <= b)
            })
            .map_or(corner, |k| self.arrangement.corner(k));
        let mut nearest = f32::INFINITY;
        let mut dest = src;
        let mut last = None;
        for (i, &k) in order.0.iter().enumerate() {
            if self.arrangement.corner(k) != corner {
                continue;
            }
            let Some([l, t, r, b]) = grid.get(k) else {
                continue;
            };
            last = Some(i);
            let distance = (x - x.clamp(l, r)).powi(2) + (y - y.clamp(t, b)).powi(2);
            if distance >= nearest {
                continue;
            }
            nearest = distance;
            let mut fraction = (x - l) / (r - l);
            if corner.right() {
                fraction = 1. - fraction;
            }
            if y < t || y > b {
                fraction = if (y > b) != corner.bottom() { 1. } else { 0. };
            }
            let after = if (0.4..=0.6).contains(&fraction) {
                i > src
            } else {
                fraction > 0.5
            };
            dest = i + usize::from(after);
        }
        if nearest > (32. * grid.space.dpi).powi(2) {
            dest = last.map_or(src, |i| i + 1);
        }
        if dest < src {
            order.0[dest..=src].rotate_right(1);
        } else if dest > src + 1 {
            order.0[src..dest].rotate_left(1);
        }
        self.order = Some(order);
        self.arrangement.anchor(kind, corner);
    }

    pub fn starter() -> Self {
        let mut layout = Self {
            clock: ClockConfig {
                enabled: true,
                ..Default::default()
            },
            cards: defaults(),
            order: Some(Order::default()),
            arrangement: Arrangement::default(),
        };
        for kind in [Date, Work, Sticker, Quote, Monitor, Music, Countdown] {
            layout.cards[kind as usize].enabled = true;
        }
        layout
    }

    // Desktop and preview share the exact same pixel rectangles. Only the
    // preview applies a final scale and translation.
    pub fn arrange(&self, display: Display) -> Grid {
        let space = Space::new(display, self.arrangement.step());
        let fixed = self.fixed(space);
        if !self.arrangement.custom {
            return fixed;
        }
        // Try remembered sizes first. On a smaller monitor, repack at the
        // readable minimum before falling back to a scaled edge layout.
        self.custom(space, &fixed, false)
            .or_else(|| self.custom(space, &fixed, true))
            .unwrap_or(fixed)
    }

    fn visible(&self) -> impl Iterator<Item = Widget> + '_ {
        std::iter::once(Clock)
            .chain(self.order().0)
            .filter(|&k| self.get(k).enabled)
    }

    fn fixed(&self, space: Space) -> Grid {
        let mut grid = self.corners(space);
        if self.clock.enabled {
            let width = 248_f32.min(space.w).min(space.h * 0.45);
            let height = width * super::HEIGHT / super::WIDTH;
            let left = (space.w - width) * 0.5;
            let rect = space.pixels([left, 0., left + width, height]);
            let pad = (14. * space.dpi).ceil();
            // On narrow screens a corner group may reach the middle. Only
            // reserve a separate band when it would touch the clock.
            if grid
                .bounds
                .iter()
                .flatten()
                .any(|[l, t, r, _]| *t < rect[3] + pad && *r > rect[0] - pad && *l < rect[2] + pad)
            {
                let band = (height + 14.).min(space.h * 0.4);
                grid = self.corners(Space {
                    y: space.y + band * space.dpi,
                    h: space.h - band,
                    ..space
                });
                grid.space = space;
            }
            grid.bounds[Clock as usize] = Some(rect);
        }
        grid
    }

    fn corners(&self, space: Space) -> Grid {
        // Mirror a first-fit packing from each corner. Use extra columns only
        // when four tracks would force the groups to shrink on a short screen.
        let gutter = if space.w >= 1100. { 62. } else { 0. };
        let mut best = [None; CARDS.len()];
        let mut scale = 0.;
        let order = self.order();
        for columns in 4..=4 * CARDS.len() {
            let mut slots = [None; CARDS.len()];
            let mut occupied = [[0u64; CARDS.len() * 2]; 4];
            let mut widths = [0; 4];
            let mut heights = [0; 4];
            let mut cursor = [0; 4];
            for k in order.0 {
                let config = self.get(k);
                if !config.enabled {
                    continue;
                }
                let c = self.arrangement.corner(k) as usize;
                let [w, h] = k.span(config.size);
                let rows = &mut occupied[c];
                'place: for y in 0..=heights[c] {
                    for x in 0..=columns - w {
                        if y * columns + x < cursor[c] {
                            continue;
                        }
                        let mask = ((1u64 << w) - 1) << x;
                        if rows[y..y + h].iter().any(|row| row & mask != 0) {
                            continue;
                        }
                        for row in &mut rows[y..y + h] {
                            *row |= mask;
                        }
                        cursor[c] = y * columns + x + w;
                        widths[c] = widths[c].max(x + w);
                        heights[c] = heights[c].max(y + h);
                        slots[k as usize] = Some([x, y]);
                        break 'place;
                    }
                }
            }
            let cols = widths[0].max(widths[2]) + widths[1].max(widths[3]);
            let rows = heights[0].max(heights[1]) + heights[2].max(heights[3]);
            let fit = 1_f32
                .min((space.w - gutter) / (cols.max(1) as f32 * FIXED_STEP))
                .min(space.h / (rows.max(1) as f32 * FIXED_STEP));
            if fit > scale {
                scale = fit;
                best = slots;
            }
            if fit == 1. {
                break;
            }
        }
        let mut grid = Grid::new(space);
        for k in CARDS {
            let Some([col, row]) = best[k as usize] else {
                continue;
            };
            let corner = self.arrangement.corner(k);
            let [w, h] = k.fixed_dimensions(self.get(k).size).map(|v| v * scale);
            let mut x = col as f32 * FIXED_STEP * scale;
            let mut y = row as f32 * FIXED_STEP * scale;
            if corner.right() {
                x = space.w - x - w;
            } else {
                x += gutter;
            }
            if corner.bottom() {
                y = space.h - y - h;
            }
            grid.bounds[k as usize] = Some(space.pixels([x, y, x + w, y + h]));
        }
        grid
    }
    fn custom(&self, space: Space, fixed: &Grid, compact: bool) -> Option<Grid> {
        let mut grid = Grid::new(space);
        grid.editable = true;
        let mut kinds: Vec<_> = self.visible().collect();
        // Enabling a new card should never push an already placed card aside.
        kinds.sort_by_key(|&k| self.arrangement.places[k as usize].is_none());
        for k in kinds {
            let [l, t, _, _] = fixed.get(k)?;
            let pref = self.arrangement.places[k as usize].unwrap_or_else(|| {
                let width = match k {
                    Clock => 248,
                    Music | Date | Weather => k.fixed_dimensions(self.get(k).size)[0] as u16,
                    Sticker => 76,
                    Task | Countdown => 174,
                    _ => 158,
                };
                Place {
                    x: ((l - space.x) / space.dpi).round() as u16,
                    y: ((t - space.y) / space.dpi).round() as u16,
                    width,
                }
            });
            let mut rect = space.snap(
                k,
                [
                    pref.x as f32,
                    pref.y as f32,
                    if compact { 0. } else { pref.width as f32 },
                ],
            );
            let [w, h] = rect.size();
            if w > space.w || h > space.h {
                return None;
            }
            let mut xs = vec![0., rect.x];
            let mut ys = vec![0., rect.y];
            for other in grid.cells.iter().flatten() {
                xs.push(other.x + other.w);
                xs.push((other.x - rect.w).max(0.));
                ys.push(((other.y + other.h) / space.step).ceil() * space.step);
                ys.push(((other.y - rect.h).max(0.) / space.step).floor() * space.step);
            }
            let mut best = None;
            let mut cost = f32::INFINITY;
            for &x in &xs {
                for &y in &ys {
                    let distance = (x - rect.x).powi(2) + (y - rect.y).powi(2);
                    if distance >= cost {
                        continue;
                    }
                    let test = Cell { x, y, ..rect };
                    if grid.fits(k, test) {
                        cost = distance;
                        best = Some(test);
                    }
                }
            }
            rect = best?;
            grid.put(k, rect);
        }
        Some(grid)
    }
    pub fn remember(&mut self, grid: &Grid) {
        for k in GALLERY {
            if let Some(c) = grid.cells[k as usize] {
                self.arrangement.places[k as usize] = Some(Place {
                    x: c.x as u16,
                    y: c.y as u16,
                    width: (c.w - GAP) as u16,
                });
            }
        }
    }
}

pub type Display = (RECT, RECT, f64);
const FIXED_STEP: f32 = 86.;
const FIXED_GAP: f32 = 14.;
const GAP: f32 = 10.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Corner {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}
impl Corner {
    pub fn at([l, t, r, b]: [f32; 4], [x, y]: [f32; 2]) -> Option<Self> {
        if x < l || x > r || y < t || y > b {
            return None;
        }
        Some(match (x > (l + r) * 0.5, y > (t + b) * 0.5) {
            (false, false) => Self::TopLeft,
            (true, false) => Self::TopRight,
            (false, true) => Self::BottomLeft,
            (true, true) => Self::BottomRight,
        })
    }
    fn right(self) -> bool {
        matches!(self, Self::TopRight | Self::BottomRight)
    }
    fn bottom(self) -> bool {
        matches!(self, Self::BottomLeft | Self::BottomRight)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Place {
    x: u16,
    y: u16,
    width: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arrangement {
    pub custom: bool,
    corners: [Option<Corner>; GALLERY.len()],
    pub density: u8,
    places: [Option<Place>; GALLERY.len()],
}
impl Default for Arrangement {
    fn default() -> Self {
        Self {
            custom: false,
            corners: [None; GALLERY.len()],
            density: 1,
            places: [None; GALLERY.len()],
        }
    }
}
impl Arrangement {
    pub fn corner(&self, k: Widget) -> Corner {
        self.corners[k as usize].unwrap_or(match k {
            Clock | Date | Work => Corner::TopRight,
            Weather | Calendar | Sticker | Quote => Corner::TopLeft,
            Music | Monitor | Task => Corner::BottomLeft,
            Countdown => Corner::BottomRight,
        })
    }
    pub fn anchor(&mut self, k: Widget, c: Corner) {
        self.corners[k as usize] = Some(c);
    }
    pub fn valid(self) -> bool {
        self.density <= 2 && self.places.iter().flatten().all(|p| p.width > 0)
    }
    pub fn step(self) -> f32 {
        [8., 16., 24.][self.density.min(2) as usize]
    }
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn clear(&mut self) {
        self.places = [None; GALLERY.len()];
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Space {
    pub x: f32,
    pub y: f32,
    pub dpi: f32,
    pub w: f32,
    pub h: f32,
    pub step: f32,
}
impl Space {
    fn new((work, screen, dpi): Display, step: f32) -> Self {
        let dpi = (dpi as f32).max(0.1);
        let width = (work.right - work.left).max(1) as f32 / dpi;
        let height = (work.bottom - work.top).max(1) as f32 / dpi;
        let margin = 22_f32.min(width * 0.04).min(height * 0.06);
        let reserve = (height * 0.18).min(104.);
        Self {
            x: (work.left - screen.left) as f32 + margin * dpi,
            y: (work.top - screen.top) as f32 + margin * dpi,
            w: width - 2. * margin,
            h: height - margin - reserve,
            dpi,
            step,
        }
    }
    fn pixels(self, [l, t, r, b]: [f32; 4]) -> [f32; 4] {
        [
            self.x + l * self.dpi,
            self.y + t * self.dpi,
            self.x + r * self.dpi,
            self.y + b * self.dpi,
        ]
        .map(f32::round)
    }
    fn snap(self, k: Widget, [x, y, width]: [f32; 3]) -> Cell {
        let minimum = match k {
            Music => 158.,
            Date | Weather => 72.,
            Clock => 184.,
            Sticker => 72.,
            Calendar => 160.,
            Task | Countdown => 168.,
            _ => 144.,
        };
        let [a, b] = k.dimensions();
        let ceil = |v: f32| (v / self.step).ceil() * self.step;
        let round = |v: f32| (v / self.step).round() * self.step;
        let floor = |v: f32| (v / self.step).floor() * self.step;
        let min = ceil(minimum + GAP);
        let max = floor(self.w + GAP)
            .min(floor((floor(self.h + GAP) - GAP) * a / b + GAP))
            .max(min);
        let w = round(width + GAP).clamp(min, max);
        // Snap the origin and width. Derive the height without distorting the artwork.
        let h = (w - GAP) * b / a + GAP;
        Cell {
            x: round(x).clamp(0., floor(self.w + GAP - w).max(0.)),
            y: round(y).clamp(0., floor(self.h + GAP - h).max(0.)),
            w,
            h,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cell {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}
impl Cell {
    fn size(self) -> [f32; 2] {
        [self.w - GAP, self.h - GAP]
    }
    fn bounds(self) -> [f32; 4] {
        [self.x, self.y, self.x + self.w - GAP, self.y + self.h - GAP]
    }
    fn intersects(self, o: Self) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Grid {
    bounds: [Option<[f32; 4]>; GALLERY.len()],
    cells: [Option<Cell>; GALLERY.len()],
    pub space: Space,
    pub editable: bool,
}
impl Grid {
    fn new(space: Space) -> Self {
        Self {
            bounds: [None; GALLERY.len()],
            cells: [None; GALLERY.len()],
            space,
            editable: false,
        }
    }
    pub fn get(&self, k: Widget) -> Option<[f32; 4]> {
        self.bounds[k as usize]
    }
    pub fn compact(&self, k: Widget) -> bool {
        self.get(k)
            .is_some_and(|[l, _, r, _]| k.compact((r - l) / self.space.dpi))
    }
    fn fits(&self, k: Widget, rect: Cell) -> bool {
        rect.x >= 0.
            && rect.y >= 0.
            && rect.x + rect.w - GAP <= self.space.w
            && rect.y + rect.h - GAP <= self.space.h
            && self
                .cells
                .iter()
                .enumerate()
                .all(|(i, cell)| i == k as usize || cell.is_none_or(|c| !rect.intersects(c)))
    }
    fn put(&mut self, k: Widget, c: Cell) {
        self.cells[k as usize] = Some(c);
        self.bounds[k as usize] = Some(self.space.pixels(c.bounds()));
    }
    // Work in desktop DIPs. Invalid destinations can be drawn as a warning
    // in the preview but are never committed to the desktop.
    pub fn edit(&mut self, k: Widget, dx: f32, dy: f32, resize: bool) -> bool {
        let Some(c) = self.cells[k as usize] else {
            return false;
        };
        let [width, height] = c.size();
        let values = if resize {
            let delta = if dx.abs() >= dy.abs() {
                dx
            } else {
                dy * width / height
            };
            [c.x, c.y, width + delta]
        } else {
            [c.x + dx, c.y + dy, width]
        };
        let next = self.space.snap(k, values);
        let ok = self.fits(k, next);
        if ok {
            self.put(k, next);
        } else {
            self.bounds[k as usize] = Some(self.space.pixels(next.bounds()));
        }
        ok
    }
}
impl ClockConfig {
    pub fn valid(self) -> bool {
        self.x <= 1000 && self.y <= 1000 && self.size <= 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn display(w: i32, h: i32, dpi: f64) -> (RECT, RECT, f64) {
        let screen = RECT {
            left: -w,
            top: -100,
            right: 0,
            bottom: h - 100,
        };
        (
            RECT {
                left: screen.left + 40,
                bottom: screen.bottom - 48,
                ..screen
            },
            screen,
            dpi,
        )
    }
    #[test]
    fn all_subsets_reflow_inside_work_area_and_clear_the_dock() {
        for display in [
            display(3840, 2160, 1.5),
            display(1920, 1080, 1.5),
            display(1366, 768, 1.),
            display(1080, 1920, 1.25),
            display(820, 640, 1.75),
        ] {
            for mask in 0..1 << GALLERY.len() {
                let mut layout = Layout::starter();
                for (i, k) in GALLERY.into_iter().enumerate() {
                    layout.set(
                        k,
                        ClockConfig {
                            enabled: mask & (1 << i) != 0,
                            size: ((mask + i) % 3) as u8,
                            ..Default::default()
                        },
                    );
                }
                for custom in [false, true] {
                    layout.arrangement.custom = custom;
                    layout.arrangement.density = (mask % 3) as u8;
                    let grid = layout.arrange(display);
                    let mut prior: Vec<[f32; 4]> = Vec::new();
                    for k in GALLERY {
                        assert_eq!(layout.get(k).enabled, grid.get(k).is_some());
                        if let Some(bounds) = grid.get(k) {
                            let [a, b, c, d] = bounds;
                            assert!(
                                a >= 40.
                                    && b >= 0.
                                    && c <= -display.1.left as f32
                                    && d <= (display.0.bottom - display.1.top) as f32 - 48.
                            );
                            assert!(a < c && b < d);
                            assert!(
                                prior.iter().all(|&[l, t, r, bottom]| c < l
                                    || r < a
                                    || d < t
                                    || bottom < b)
                            );
                            prior.push(bounds);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn fixed_clock_and_corner_groups_leave_the_center_clear() {
        let mut layout = Layout::starter();
        for k in CARDS {
            layout.cards[k as usize].enabled = true;
        }
        let screen = display(3880, 2160, 1.5);
        let grid = layout.arrange(screen);
        let clock = grid.get(Clock).unwrap();
        assert_eq!(clock[0] + clock[2], 3920.);
        assert_eq!(clock[1], 33.);
        for k in CARDS {
            let [l, t, r, b] = grid.get(k).unwrap();
            let expected = match k {
                Sticker => [108., 237.],
                Countdown | Task => [237., 108.],
                Music => [495., 237.],
                _ => [237., 237.],
            };
            assert_eq!([r - l, b - t], expected);
            assert!(r < 1000. || l > 2900.);
        }
        layout.arrangement.anchor(Date, Corner::BottomLeft);
        let moved = layout.arrange(screen);
        assert!(moved.get(Date).unwrap()[0] < 1000.);
        assert!(moved.get(Date).unwrap()[1] > 1200.);
        assert_eq!(moved.get(Clock), Some(clock));
        assert!(!layout.swap(Date, Clock));
    }
    #[test]
    fn free_drag_resize_rejects_collisions_and_restores_after_mode_change() {
        let screen = display(3880, 2160, 1.5);
        let mut layout = Layout::starter();
        layout.arrangement.custom = true;
        let mut grid = layout.arrange(screen);
        assert!(grid.editable);
        let clock = grid.cells[Clock as usize].unwrap();
        let date = grid.cells[Date as usize].unwrap();
        assert!(!grid.edit(Clock, date.x - clock.x, date.y - clock.y, false));
        assert_eq!(grid.cells[Clock as usize], Some(clock));
        assert!(grid.edit(Clock, -127., 364., false));
        assert!(grid.edit(Clock, 64., 0., true));
        let moved = grid.cells[Clock as usize].unwrap();
        assert_eq!(moved.w - clock.w, 64.);
        assert_eq!(moved.x % grid.space.step, 0.);
        layout.remember(&grid);
        layout.arrangement.custom = false;
        layout.arrangement.anchor(Work, Corner::BottomLeft);
        assert_ne!(grid.get(Clock), layout.arrange(screen).get(Clock));
        layout.arrangement.custom = true;
        let saved = serde_json::to_vec(&layout).unwrap();
        let restored: Layout = serde_json::from_slice(&saved).unwrap();
        assert_eq!(restored.arrange(screen).cells, grid.cells);
        assert!(grid.edit(Clock, -10000., 0., true));
        assert!(grid.cells[Clock as usize].unwrap().size()[0] >= 184.);
        assert!(!grid.edit(Clock, 10000., 0., true));
    }
    #[test]
    fn old_presets_and_dense_corners_remain_usable() {
        let mut layout = Layout::starter();
        let json = serde_json::to_value(layout).unwrap();
        assert!(json.get("arrangement").is_none());
        assert_eq!(serde_json::from_value::<Layout>(json).unwrap(), layout);
        for k in CARDS {
            layout.cards[k as usize].enabled = true;
            layout.arrangement.anchor(k, Corner::TopLeft);
        }
        for screen in [
            display(1080, 1920, 1.25),
            display(1280, 720, 1.5),
            display(3840, 2160, 1.5),
        ] {
            let grid = layout.arrange(screen);
            for (i, k) in GALLERY.into_iter().enumerate() {
                let [l, t, r, b] = grid.get(k).unwrap();
                for &other in &GALLERY[..i] {
                    let [x, y, u, v] = grid.get(other).unwrap();
                    assert!(l > u || r < x || t > v || b < y);
                }
            }
        }
        layout.arrangement.density = 255;
        assert!(!layout.valid());
    }

    #[test]
    fn mini_templates_fill_gaps_without_stretching_the_sticker() {
        let mut layout = Layout::starter();
        layout.order = Some(Order([
            Calendar, Sticker, Date, Weather, Task, Countdown, Music, Work, Quote, Monitor,
        ]));
        for k in CARDS {
            layout.arrangement.anchor(k, Corner::TopRight);
            layout.set(
                k,
                ClockConfig {
                    enabled: true,
                    size: if matches!(k, Date | Weather | Music) {
                        0
                    } else {
                        1
                    },
                    ..Default::default()
                },
            );
        }
        let grid = layout.arrange(display(3880, 2160, 1.5));
        let bounds = |k| grid.get(k).unwrap();
        let [l, t, r, b] = bounds(Sticker);
        assert_eq!([r - l, b - t], [108., 237.]);
        for k in [Date, Weather] {
            let [a, y, c, d] = bounds(k);
            assert_eq!([c - a, d - y], [108., 108.]);
            assert!(grid.compact(k));
        }
        for k in [Task, Countdown, Music] {
            let [a, y, c, d] = bounds(k);
            assert_eq!([c - a, d - y], [237., 108.]);
        }
        assert_eq!(bounds(Date)[1], t);
        assert_eq!(bounds(Weather)[3], b);
        assert_eq!(bounds(Date)[2] + 21., l);
    }

    #[test]
    fn drag_inserts_instead_of_swapping_and_can_cross_corners() {
        let mut layout = Layout::starter();
        let screen = display(3880, 2160, 1.5);
        layout.order = Some(Order([
            Date, Work, Monitor, Quote, Music, Sticker, Weather, Task, Countdown, Calendar,
        ]));
        for k in [Date, Work, Monitor, Quote] {
            layout.arrangement.anchor(k, Corner::TopRight);
        }
        let [l, t, r, b] = layout.arrange(screen).get(Monitor).unwrap();
        layout.drop_fixed(Date, Corner::TopRight, [(l + r) / 2., (t + b) / 2.], screen);
        assert_eq!(layout.order().0[..4], [Work, Monitor, Date, Quote]);
        let [l, t, r, b] = layout.arrange(screen).get(Work).unwrap();
        layout.drop_fixed(
            Quote,
            Corner::TopRight,
            [(l + r) / 2., (t + b) / 2.],
            screen,
        );
        assert_eq!(layout.order().0[..4], [Quote, Work, Monitor, Date]);
        layout.drop_fixed(Work, Corner::BottomLeft, [200., 1700.], screen);
        assert_eq!(layout.arrangement.corner(Work), Corner::BottomLeft);
        assert!(layout.order().valid());
        assert!(layout.arrange(screen).get(Work).unwrap()[1] > 1200.);
    }

    #[test]
    fn resizing_preserves_content_aspect_at_all_densities() {
        for step in [8., 16., 24.] {
            let space = Space::new(display(3880, 2160, 1.5), step);
            for k in GALLERY {
                let [a, b] = k.dimensions();
                for width in [0., 125., 200., 400., 4000.] {
                    let [w, h] = space.snap(k, [0., 0., width]).size();
                    assert!((w * b / a - h).abs() < 0.01);
                }
            }
        }
    }
}
