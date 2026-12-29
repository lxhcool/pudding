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
    Todo,
    Note,
    Hotboard,
    Github,
    Moment,
    Snippet,
    Devtools,
    Translate,
    Bookmark,
    Clipboard,
    Shelf,
    Scene,
    Clock,
    App1,
    App2,
    App3,
    App4,
    App5,
    App6,
    App7,
    App8,
    App9,
    App10,
    App11,
    App12,
    App13,
    App14,
    App15,
    App16,
}
use Widget::*;
pub const LEGACY_CARDS_LEN: usize = 10;
pub const LEGACY_GALLERY_LEN: usize = LEGACY_CARDS_LEN + 1;
pub(crate) const PREVIOUS_COUNTS: [usize; 3] = [LEGACY_CARDS_LEN, 18, 19];
pub const CARDS: [Widget; 22] = [
    Weather, Date, Work, Sticker, Quote, Countdown, Music, Monitor, Calendar, Task, Todo, Note,
    Hotboard, Github, Moment, Snippet, Devtools, Translate, Bookmark, Clipboard, Shelf, Scene,
];
pub const GALLERY: [Widget; 23] = [
    Clock, Weather, Date, Work, Sticker, Quote, Countdown, Music, Monitor, Calendar, Task, Todo,
    Note, Hotboard, Github, Moment, Snippet, Devtools, Translate, Bookmark, Clipboard, Shelf, Scene,
];
pub const APPS: [Widget; 16] = [
    App1, App2, App3, App4, App5, App6, App7, App8, App9, App10, App11, App12, App13, App14, App15,
    App16,
];
pub const ALL: [Widget; 39] = [
    Clock, Weather, Date, Work, Sticker, Quote, Countdown, Music, Monitor, Calendar, Task, Todo,
    Note, Hotboard, Github, Moment, Snippet, Devtools, Translate, Bookmark, Clipboard, Shelf, Scene,
    App1, App2, App3, App4, App5, App6, App7, App8, App9, App10, App11, App12, App13, App14, App15,
    App16,
];
pub type Cards = [ClockConfig; CARDS.len()];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    All,
    Daily,
    Efficiency,
    System,
    Decor,
}
impl Category {
    pub const ALL: [Self; 5] = [Self::All, Self::Daily, Self::Efficiency, Self::System, Self::Decor];
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Daily => "日常",
            Self::Efficiency => "效率",
            Self::System => "系统",
            Self::Decor => "装饰",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    Small,
    Wide,
    Tall,
    Square,
    Banner,
    Large,
    Panorama,
}
impl Shape {
    pub fn span(self) -> [usize; 2] {
        match self {
            Self::Small => [1, 1],
            Self::Wide => [2, 1],
            Self::Tall => [1, 2],
            Self::Square => [2, 2],
            Self::Banner => [4, 2],
            Self::Large => [4, 4],
            Self::Panorama => [6, 3],
        }
    }
    fn dimensions(self, pitch: f32, gap: f32) -> [f32; 2] {
        self.span().map(|n| n as f32 * pitch - gap)
    }
    pub fn options(k: Widget, folder: bool) -> &'static [Self] {
        use Shape::*;
        if folder {
            &[Wide, Tall, Square]
        } else if k.app() {
            &[Small, Square]
        } else if k == Bookmark {
            &[Small, Wide, Tall]
        } else if k == Weather {
            &[Wide, Square, Banner, Large, Panorama]
        } else if k == Sticker {
            &[Tall, Wide, Small, Square, Banner, Large]
        } else if k == Date {
            &[Small, Wide, Tall, Square, Banner, Large]
        } else if k == Todo {
            &[Wide, Square, Banner]
        } else if matches!(k, Note | Moment | Translate) {
            &[Square, Banner]
        } else if k == Hotboard {
            &[Banner, Large]
        } else if k == Github {
            &[Wide, Banner]
        } else if matches!(k, Snippet | Devtools) {
            &[Wide, Square]
        } else if matches!(k, Clipboard | Shelf) {
            &[Small, Wide, Square]
        } else if k == Scene {
            &[Wide, Square, Banner]
        } else {
            &[Wide, Tall, Square, Banner, Large]
        }
    }
    // Offer the Station sizes in the gallery. Keep older presets valid for
    // existing layouts and allow a user to switch back while editing one.
    pub fn gallery_options(k: Widget, current: Shape) -> &'static [Self] {
        use Shape::*;
        let sizes: &'static [Shape] = match k {
            Weather | Work | Countdown => &[Wide, Square],
            Calendar => &[Square, Banner],
            Sticker => &[Tall, Wide, Small],
            Quote => &[Square],
            Todo => &[Square, Banner, Wide],
            _ => Self::options(k, false),
        };
        if sizes.contains(&current) { sizes } else { Self::options(k, false) }
    }
    fn from_span(span: [usize; 2]) -> Self {
        match span {
            [1, 1] => Self::Small,
            [2, 1] => Self::Wide,
            [1, 2] => Self::Tall,
            [4, 2] => Self::Banner,
            [4, 4] => Self::Large,
            _ => Self::Square,
        }
    }
}

impl Widget {
    pub fn app(self) -> bool {
        self as usize > Clock as usize
    }
    pub fn retired(self) -> bool {
        matches!(self, Hotboard | Moment | Translate | Bookmark)
    }
    pub fn configurable(self) -> bool {
        !self.app()
    }
    pub fn category(self) -> Category {
        match self {
            Clock | Weather | Date | Calendar | Countdown => Category::Daily,
            Work | Task | Todo | Note | Github | Snippet | Devtools | Translate => {
                Category::Efficiency
            }
            Music | Monitor | Clipboard | Shelf | Scene | Hotboard => Category::System,
            Sticker | Quote | Moment | Bookmark => Category::Decor,
            _ => Category::All,
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Clock => "桌面悬浮点阵时钟与日期",
            Weather => "实时气温、天气状况与空气湿度",
            Date => "简洁日期卡片，支持 1×1 小尺寸",
            Work => "实时展示下班进度、本周进度与发薪倒数",
            Sticker => "双字个性贴纸，自定义祝福或状态",
            Quote => "每日精选金句与短诗，点击刷新或复制",
            Countdown => "重要日子与目标节点倒计时",
            Music => "专辑封面、切歌暂停与动态音浪",
            Monitor => "实时 CPU、内存占用与上下行网速",
            Calendar => "极简点阵日历，横版展示农历与完整月历",
            Task => "番茄专注与待办倒计时",
            Todo => "待办事项清单，桌面直接勾选与新增",
            Note => "随手便签，桌面点击直接输入并自动保存",
            Hotboard => "微博、B站、知乎实时热榜，点击直达",
            Github => "GitHub 提交贡献热力图与年提交量",
            Moment => "图文日常动态卡片，记录当下心情",
            Snippet => "常用邮箱、地址或文本，点击一键复制",
            Devtools => "时间戳、UUID 与随机密码一键复制",
            Translate => "中英快捷互译卡片，点击复制译文",
            Bookmark => "快速访问常用网站，可自定义图标与名称",
            Clipboard => "点击打开剪贴板历史，随时回溯复制记录",
            Shelf => "点击打开文件暂存架，临时中转文件",
            Scene => "桌面一键切换默认、工作、游戏、观影、睡眠",
            _ => "桌面应用或应用文件夹",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Clock => "像素时钟",
            Weather => "天气",
            Date => "日期",
            Work => "下班发薪进度",
            Sticker => "双字胶囊",
            Quote => "每日一言",
            Countdown => "倒数日",
            Music => "正在播放",
            Monitor => "系统监控",
            Calendar => "日历日程",
            Task => "待办计时",
            Todo => "待办清单",
            Note => "便签笔记",
            Hotboard => "实时热榜",
            Github => "GitHub 热力",
            Moment => "桌面动态",
            Snippet => "常用短语",
            Devtools => "开发工具",
            Translate => "快捷翻译",
            Bookmark => "快捷书签",
            Clipboard => "剪贴板历史",
            Shelf => "文件暂存",
            Scene => "场景切换",
            _ => "应用",
        }
    }
    // The footprint controls the frame. Artwork has its own coordinate system.
    pub fn span(self, size: u8) -> [usize; 2] {
        match self {
            k if k.app() && size == 0 => [1, 1],
            Bookmark => [1, 1],
            Sticker => [1, 2],
            Countdown | Task | Clipboard | Shelf | Scene if size != 2 => [2, 1],
            Date if size == 0 => [1, 1],
            Music if size == 0 => [2, 1],
            Music | Github => [4, 2],
            Hotboard => [4, 4],
            _ => [2, 2],
        }
    }
    pub fn artwork(self) -> [f32; 2] {
        match self {
            Clock => [super::WIDTH, super::HEIGHT],
            Bookmark => [72., 72.],
            Sticker => [82., 180.],
            Countdown | Task | Clipboard | Shelf | Scene => [180., 82.],
            Music => [278., 118.],
            Calendar => [224., 224.],
            Github => [330., 158.],
            Hotboard => [330., 330.],
            _ => [180., 180.],
        }
    }
}

pub fn defaults() -> Cards {
    [ClockConfig::default(); CARDS.len()]
}
pub fn read_cards<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Cards, D::Error> {
    let mut v = Vec::<ClockConfig>::deserialize(d)?;
    if PREVIOUS_COUNTS.contains(&v.len()) {
        v.resize_with(CARDS.len(), ClockConfig::default);
    }
    v.try_into()
        .map_err(|_| serde::de::Error::custom("invalid desktop card count"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<Widget>")]
pub struct Order(pub [Widget; ALL.len() - 1]);
// Keep the canonical v1 form when no application has been reordered.
// Shared presets verify the serialized representation on import.
impl Serialize for Order {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0[CARDS.len()..] == APPS {
            self.0[..CARDS.len()].serialize(serializer)
        } else {
            self.0.as_slice().serialize(serializer)
        }
    }
}
impl TryFrom<Vec<Widget>> for Order {
    type Error = &'static str;
    fn try_from(mut v: Vec<Widget>) -> Result<Self, Self::Error> {
        if let Some(count) = PREVIOUS_COUNTS.into_iter()
            .find(|&n| v.len() == n || v.len() == n + APPS.len())
        {
            let pos = v.iter().position(|w| w.app()).unwrap_or(v.len());
            v.splice(pos..pos, CARDS[count..].iter().copied());
        }
        if v.len() == CARDS.len() {
            v.extend(APPS);
        }
        let order = Self(v.try_into().map_err(|_| "invalid order length")?);
        if !order.valid() {
            return Err("invalid widget order");
        }
        Ok(order)
    }
}
impl Default for Order {
    fn default() -> Self {
        Self([
            Weather, Sticker, Music, Quote, Date, Work, Monitor, Calendar, Countdown, Task, Todo,
            Note, Hotboard, Github, Moment, Snippet, Devtools, Translate, Bookmark, Clipboard,
            Shelf, Scene, App1, App2, App3, App4, App5, App6, App7, App8, App9, App10, App11,
            App12, App13, App14, App15, App16,
        ])
    }
}
impl Order {
    pub fn valid(&self) -> bool {
        CARDS.iter().chain(APPS.iter()).all(|k| self.0.contains(k))
    }
}
#[derive(Debug, Copy, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub clock: ClockConfig,
    #[serde(deserialize_with = "read_cards")]
    pub cards: Cards,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Order>,
    #[serde(default, skip_serializing_if = "Arrangement::is_default")]
    pub arrangement: Arrangement,
    // Derived from the local launcher library. Never put folder contents
    // into a saved layout or a shared design.
    #[serde(skip)]
    folder_counts: [u8; APPS.len()],
}
impl Layout {
    pub fn current(p: &Preferences) -> Self {
        Self {
            clock: p.desktop_clock,
            cards: p.workspace.cards,
            order: p.workspace.card_order,
            arrangement: p.workspace.arrangement,
            folder_counts: [0; APPS.len()],
        }
    }
    pub fn with_launchers(mut self, library: &super::launcher::Library) -> Self {
        for k in APPS {
            let id = self.arrangement.app_id(k);
            self.set_launcher_size(k, library.get(id));
        }
        self
    }
    pub(super) fn set_launcher_size(&mut self, k: Widget, entry: Option<&super::launcher::Entry>) {
        self.folder_counts[k as usize - GALLERY.len()] = entry
            .filter(|e| e.folder)
            .map_or(0, |e| e.items.len().min(super::launcher::MAX_FOLDER_ITEMS) as u8);
    }
    pub fn get(&self, k: Widget) -> ClockConfig {
        if k.retired() {
            return ClockConfig::default();
        }
        if k.app() {
            ClockConfig {
                enabled: self.arrangement.app_id(k) != 0,
                size: u8::from(self.arrangement.large & (1 << (k as usize - GALLERY.len())) != 0),
                ..Default::default()
            }
        } else if k == Clock {
            self.clock
        } else {
            self.cards[k as usize]
        }
    }
    pub fn set(&mut self, k: Widget, c: ClockConfig) {
        if k.retired() {
            return;
        }
        if k.app() {
            let index = k as usize - GALLERY.len();
            if !c.enabled {
                self.arrangement.assign(k, 0);
            }
            self.arrangement.large =
                (self.arrangement.large & !(1 << index)) | (u16::from(c.size > 0) << index);
        } else if k == Clock {
            self.clock = c
        } else {
            self.cards[k as usize] = c
        }
    }
    pub fn gallery_shape(&self, k: Widget) -> Shape {
        if k == Countdown && !self.get(k).enabled && self.arrangement.preset(k).is_none() {
            Shape::Square
        } else {
            self.shape(k)
        }
    }
    pub fn shape(&self, k: Widget) -> Shape {
        let shape = self.arrangement.preset(k).unwrap_or_else(|| {
            if k == Clock {
                Shape::Banner
            } else {
                Shape::from_span(k.span(self.get(k).size))
            }
        });
        if !k.app() && !Shape::options(k, false).contains(&shape) {
            // Retain the original square footprint for malformed legacy
            // presets. The first menu choice can be a horizontal banner.
            return if k == Bookmark { Shape::Small } else { Shape::Square };
        }
        shape
    }
    // A clock without an explicit preset retains its original transparent face.
    pub fn frame_shape(&self, k: Widget) -> Option<Shape> {
        if k == Clock {
            self.arrangement.preset(k)
        } else {
            Some(self.shape(k))
        }
    }
    pub fn apply_shape(&mut self, k: Widget, shape: Shape, display: Display) -> bool {
        let mut next = *self;
        next.arrangement.set_shape(k, Some(shape));
        let space = next.space(display);
        let width = (shape.span()[0] as f32 * space.unit() - GAP) as u16;
        if let Some(p) = next.arrangement.places[k as usize].as_mut() {
            p.width = width;
        }
        if self.arrangement.custom && self.get(k).enabled {
            let mut grid = self.arrange(display);
            let Some(previous) = grid.cells[k as usize] else {
                // On a small secondary display the entire free layout may have
                // fallen back to scaled fixed positions. Allow downsizing there.
                if !next.arrange(display).editable
                    && shape.span().iter().product::<usize>()
                        >= self.shape(k).span().iter().product()
                {
                    return false;
                }
                *self = next;
                return true;
            };
            let cell = space.snap_visual(k, Some(shape), [previous.x, previous.y, width as f32]);
            grid.shapes[k as usize] = Some(shape);
            if cell.w != width as f32 + GAP {
                return false;
            }
            if grid.fits_visual(k, cell) {
                grid.put(k, cell);
            } else if !grid.place_nearest(k, cell) {
                return false;
            }
            next.remember(&grid);
        }
        *self = next;
        true
    }
    pub fn count(&self) -> usize {
        ALL.iter().filter(|&&k| self.get(k).enabled).count()
    }
    pub fn valid(&self) -> bool {
        self.arrangement.valid()
            && self.order.is_none_or(|order| order.valid())
            && ALL.iter().all(|&k| self.get(k).valid())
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
        let grid = self.fixed(self.space(display));
        let [x, y] = pointer;
        // A long corner group may extend past the screen midpoint. The
        // hovered card takes precedence over the quadrant in that case.
        let hovered = order.0.into_iter().find(|&k| {
            grid.get(k)
                .is_some_and(|[l, t, r, b]| x >= l && x <= r && y >= t && y <= b)
        });
        let corner = hovered.map_or(corner, |k| self.arrangement.corner(k));
        if hovered.is_none() {
            self.drop_in_space(kind, corner, pointer, &grid);
            return;
        }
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

    // On empty space, try insertion positions and row widths together. Keep
    // the fixed grid anchored, but let a sideways drop grow a new column.
    fn drop_in_space(&mut self, kind: Widget, corner: Corner, [x, y]: [f32; 2], grid: &Grid) {
        let mut next = *self;
        next.arrangement.anchor(kind, corner);
        let mut config = next.get(kind);
        config.enabled = true;
        next.change(kind, config);
        let mut order = next.order();
        let src = order.0.iter().position(|&k| k == kind).unwrap();
        order.0[..=src].rotate_right(1);
        let group = |k: Widget| next.get(k).enabled && next.arrangement.corner(k) == corner;
        let limit: usize = order
            .0
            .into_iter()
            .filter(|&k| group(k))
            .map(|k| next.shape(k).span()[0])
            .sum();
        let mut widths = self.arrangement.widths.unwrap_or([4; 5]);
        let original = widths[corner as usize];
        let mut best = f32::INFINITY;
        for i in 0..order.0.len() {
            if i > 0 {
                order.0.swap(i - 1, i);
                if !group(order.0[i - 1]) {
                    continue;
                }
            }
            for n in 4..=limit.clamp(4, 40) {
                widths[corner as usize] = n as u8;
                let mut candidate = next;
                candidate.order = Some(order);
                candidate.arrangement.widths = (widths != [4; 5]).then_some(widths);
                let packed = candidate.fixed(grid.space);
                let [l, t, r, b] = packed.get(kind).unwrap();
                let delta = (x - (l + r) * 0.5).hypot(y - (t + b) * 0.5);
                let cost = delta / grid.space.dpi
                    + (n as f32 - original as f32).abs() * 2.
                    + (grid.radius - packed.radius).max(0.) * 1000.;
                if cost < best {
                    best = cost;
                    self.order = candidate.order;
                    self.arrangement = candidate.arrangement;
                }
            }
        }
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
            folder_counts: [0; APPS.len()],
        };
        for kind in [Date, Work, Sticker, Quote, Monitor, Music, Countdown] {
            layout.cards[kind as usize].enabled = true;
        }
        layout
    }

    // Desktop and preview share the exact same pixel rectangles. Only the
    // preview applies a final scale and translation.
    pub fn preset_dimensions(&self, shape: Shape, display: Display) -> [f32; 2] {
        let space = self.space(display);
        space.dimensions(shape, self.arrangement.custom)
    }
    fn space(&self, display: Display) -> Space {
        let mut space = Space::new(display, self.arrangement.step());
        if self.arrangement.names {
            space.caption = CAPTION;
        }
        space
    }
    pub fn arrange(&self, display: Display) -> Grid {
        let space = self.space(display);
        if !self.arrangement.custom {
            return self.fixed(space);
        }
        // Seed unsaved positions from the original grid, even when labels are
        // visible. A caption toggle must not push a right-anchored column over.
        let fixed = self.fixed(Space {
            caption: 0.,
            ..space
        });
        // Try remembered sizes first. On a smaller monitor, repack at the
        // readable minimum before falling back to a scaled edge layout.
        self.custom(space, &fixed, false)
            .or_else(|| self.custom(space, &fixed, true))
            .unwrap_or_else(|| {
                if space.caption > 0. {
                    self.fixed(space)
                } else {
                    fixed
                }
            })
    }

    fn visible(&self) -> impl Iterator<Item = Widget> + '_ {
        std::iter::once(Clock)
            .chain(self.order().0)
            .filter(|&k| self.get(k).enabled)
    }

    fn fixed(&self, space: Space) -> Grid {
        let mut grid = self.corners(space);
        if self.clock.enabled {
            let [w, h] = self
                .arrangement
                .preset(Clock)
                .map(|shape| space.dimensions(shape, self.arrangement.custom))
                .unwrap_or([248., 248. * super::HEIGHT / super::WIDTH]);
            let scale = 1_f32
                .min(space.w / w)
                .min((space.h * 0.4 - space.caption - 14.).max(1.) / h);
            let width = w * scale;
            let height = h * scale + space.caption;
            let left = (space.w - width) * 0.5;
            let rect = space.pixels([left, 0., width, h * scale], grid.caption());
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
            grid.bounds[Clock as usize] =
                Some(space.pixels([left, 0., width, h * scale], grid.caption()));
        }
        grid
    }

    fn corners(&self, space: Space) -> Grid {
        // Start with the width requested by the drag. If it cannot fit a
        // different display, also try narrower rows before scaling cards.
        // Captions use the gutter. Toggling them keeps every track in place.
        let pitch = space.pitch(self.arrangement.custom);
        let gap = space.gap(self.arrangement.custom);
        let gutter = if space.w >= 1100. { 62. } else { 0. };
        let mut best = [None; ALL.len()];
        let mut center = [0; 2];
        let mut scale = 0.;
        let order = self.order();
        let mut minimum = [4u8; 5];
        for k in order.0 {
            if self.get(k).enabled {
                let cols = &mut minimum[self.arrangement.corner(k) as usize];
                *cols = (*cols).max(self.shape(k).span()[0] as u8);
            }
        }
        let preferred = self.arrangement.widths.unwrap_or([4; 5]);
        let attempts =
            std::iter::once(preferred).chain((4..=4 * CARDS.len() as u8).map(|n| [n; 5]));
        for tracks in attempts {
            let mut slots = [None; ALL.len()];
            let mut occupied = [[0u64; ALL.len() * 4]; 5];
            let mut widths = [0; 5];
            let mut heights = [0; 5];
            let mut cursor = [0; 5];
            for k in order.0 {
                let config = self.get(k);
                if !config.enabled {
                    continue;
                }
                let c = self.arrangement.corner(k) as usize;
                let [w, h] = self.shape(k).span();
                let rows = &mut occupied[c];
                let columns = tracks[c].clamp(minimum[c], 40) as usize;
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
            let mut fit = 1_f32
                .min((space.w - gutter) / (cols.max(1) as f32 * pitch))
                .min(space.h / (rows.max(1) as f32 * pitch));
            if widths[4] > 0 {
                fit = fit
                    .min(space.w / (widths[4] as f32 * pitch))
                    .min(space.h / (heights[4] as f32 * pitch));
                // A group only needs to clear the center on one axis.
                for i in 0..4 {
                    if widths[i] == 0 {
                        continue;
                    }
                    let inset = if i % 2 == 0 { gutter } else { 0. };
                    let horizontal =
                        (space.w - 2. * inset) / ((2 * widths[i] + widths[4]) as f32 * pitch);
                    let vertical = space.h / ((2 * heights[i] + heights[4]) as f32 * pitch);
                    fit = fit.min(horizontal.max(vertical));
                }
            }
            if fit > scale {
                center = [widths[4], heights[4]];
                scale = fit;
                best = slots;
            }
            if fit == 1. {
                break;
            }
        }
        let mut grid = Grid::new(space, self.folder_counts);
        for k in ALL {
            grid.shapes[k as usize] = self.frame_shape(k);
        }
        grid.radius *= scale;
        for k in order.0 {
            let Some([col, row]) = best[k as usize] else {
                continue;
            };
            let corner = self.arrangement.corner(k);
            let [w, h] = self.shape(k).dimensions(pitch, gap).map(|v| v * scale);
            let mut x = col as f32 * pitch * scale;
            let mut y = row as f32 * pitch * scale;
            if corner == Corner::Center {
                x += (space.w - (center[0] as f32 * pitch - gap) * scale) * 0.5;
                y += (space.h - (center[1] as f32 * pitch - gap + space.caption) * scale) * 0.5;
            } else if corner.right() {
                x = space.w - x - w;
            } else {
                x += gutter;
            }
            if corner.bottom() {
                y = space.h - y - h - space.caption * scale;
            }
            grid.bounds[k as usize] = Some(space.pixels([x, y, w, h], grid.caption()));
        }
        grid
    }
    // Old free layouts stored widths measured from each illustration. Normalize
    // only the old standard sizes. Keep deliberate enlargements and the clock.
    fn grid_places(&self, space: Space) -> [Option<Place>; ALL.len()] {
        let mut places = self.arrangement.places;
        if self.arrangement.modular {
            // Move standard sizes to the new desktop scale, keeping intentional
            // free resizes and the user's saved top-left anchors.
            let saved = self
                .arrangement
                .saved_unit
                .map(f32::from)
                .unwrap_or_else(|| (FIXED_STEP / space.step).round() * space.step);
            if saved != space.unit() {
                for k in ALL {
                    if let Some(place) = places[k as usize].as_mut()
                        && let Some(shape) = self.frame_shape(k)
                    {
                        let columns = shape.span()[0] as f32;
                        if place.width as f32 + GAP == saved * columns {
                            place.width = (space.unit() * columns - GAP) as u16;
                        }
                    }
                }
            }
            return places;
        }
        let mut rows = Vec::new();
        for k in CARDS {
            let Some(place) = &mut places[k as usize] else {
                continue;
            };
            let old = *place;
            let w = old.width as f32 + GAP;
            let [cols, lines] = match k {
                Date if old.width < 120 => [1, 1],
                Music if old.width < 248 => [2, 1],
                _ => k.span(self.get(k).size),
            };
            let pitch = w / cols as f32;
            if !(68. ..=100.).contains(&pitch) {
                continue;
            }
            let width = cols as f32 * space.unit();
            place.width = (width - GAP) as u16;
            if self.get(k).enabled {
                rows.push((
                    k,
                    old,
                    w,
                    pitch * lines as f32,
                    width,
                    space.unit() * lines as f32,
                ));
            }
        }
        // Compact adjacent rows against the same edge. Detached cards stay
        // at their saved coordinates and still go through collision checks.
        let limit = (space.w + GAP).div_euclid(space.step) * space.step;
        let tolerance = 32.;
        for right in [false, true] {
            let distance = |x: f32, w: f32| if right { limit - x - w } else { x };
            let mut edge: Vec<_> = rows
                .iter()
                .filter(|(_, p, w, ..)| distance(p.x as f32, *w).abs() <= tolerance)
                .collect();
            edge.sort_by_key(|(_, p, ..)| p.y);
            let mut prior: Option<(f32, f32)> = None;
            for &(_, anchor, _, old_height, _, height) in edge {
                let top = anchor.y as f32;
                let y = prior
                    .filter(|(old, _)| (top - old).abs() <= tolerance)
                    .map_or(top, |(_, next)| next);
                prior = Some((top + old_height, y + height));
                let mut row: Vec<_> = rows
                    .iter()
                    .filter(|(_, p, ..)| (p.y as f32 - top).abs() <= tolerance)
                    .collect();
                row.sort_by(|a, b| {
                    distance(a.1.x as f32, a.2).total_cmp(&distance(b.1.x as f32, b.2))
                });
                let (mut old_end, mut end) = (0., 0.);
                for &(k, p, w, _, width, _) in row {
                    let start = distance(p.x as f32, w);
                    if (start - old_end).abs() > tolerance || end + width > limit {
                        break;
                    }
                    let place = places[k as usize].as_mut().unwrap();
                    place.x = distance(end, width) as u16;
                    place.y = y as u16;
                    old_end = start + w;
                    end += width;
                }
            }
        }
        places
    }
    fn custom(&self, space: Space, fixed: &Grid, compact: bool) -> Option<Grid> {
        let mut grid = Grid::new(space, self.folder_counts);
        grid.shapes = fixed.shapes;
        grid.editable = true;
        let places = self.grid_places(space);
        let mut kinds: Vec<_> = self.visible().collect();
        // Enabling a new card should never push an already placed card aside.
        kinds.sort_by_key(|&k| self.arrangement.places[k as usize].is_none());
        for k in kinds {
            let [l, t, _, _] = fixed.get(k)?;
            let pref = places[k as usize].unwrap_or_else(|| {
                let width = if k == Clock && self.arrangement.preset(k).is_none() {
                    248
                } else {
                    (space.unit() * self.shape(k).span()[0] as f32 - GAP) as u16
                };
                Place {
                    x: ((l - space.x) / space.dpi).round() as u16,
                    y: ((t - space.y) / space.dpi).round() as u16,
                    width,
                }
            });
            let rect = if self.arrangement.places[k as usize].is_some() {
                grid.snap_visual_cell(
                    k,
                    grid.shapes[k as usize],
                    [
                        pref.x as f32,
                        pref.y as f32,
                        if compact { 0. } else { pref.width as f32 },
                    ],
                )
            } else {
                space.snap(
                    k,
                    grid.shapes[k as usize],
                    [
                        pref.x as f32,
                        pref.y as f32,
                        if compact { 0. } else { pref.width as f32 },
                    ],
                )
            };
            let [w, h] = rect.size();
            if w > space.w || h > space.h {
                return None;
            }
            if self.arrangement.places[k as usize].is_some() && grid.fits_visual(k, rect) {
                grid.put(k, rect);
            } else if !grid.place_nearest(k, rect) {
                return None;
            }
        }
        Some(grid)
    }
    pub fn remember(&mut self, grid: &Grid) {
        if !grid.editable {
            return;
        }
        self.arrangement.places = self.grid_places(grid.space);
        self.arrangement.modular = true;
        self.arrangement.saved_unit = Some(grid.space.unit() as u16);
        for k in ALL {
            if let Some(c) = grid.cells[k as usize] {
                self.arrangement.places[k as usize] = Some(Place {
                    x: c.x as u16,
                    y: c.y as u16,
                    width: (c.w - GAP) as u16,
                });
            } else if k.app() && !self.get(k).enabled {
                self.arrangement.places[k as usize] = None;
            }
        }
    }

    pub fn apply_preset(&mut self, preset: LayoutPreset, display: Display) {
        self.arrangement.custom = true;
        if preset == LayoutPreset::Station {
            self.clock.enabled = true;
            self.arrangement.set_shape(Clock, None);
        } else {
            self.clock.enabled = false;
        }
        let space = self.space(display);
        let unit = space.unit();
        let max_cols = ((space.w + GAP) / unit).floor().max(4.) as usize;
        let mut grid = Grid::new(space, self.folder_counts);
        grid.editable = true;
        let visible: Vec<Widget> = self.visible().collect();
        for &k in &visible {
            grid.shapes[k as usize] = self.frame_shape(k);
        }

        let clock_w = if matches!(preset, LayoutPreset::Station | LayoutPreset::SplitSides) {
            (unit * 4.0).clamp(300., 360.)
        } else {
            (unit * 3.4).clamp(260., 340.)
        };

        let try_place = |grid: &mut Grid, k: Widget, px: f32, py: f32| -> bool {
            let width = if k == Clock && grid.shapes[k as usize].is_none() {
                clock_w
            } else {
                self.shape(k).span()[0] as f32 * unit - GAP
            };
            let cell = grid.snap_visual_cell(k, grid.shapes[k as usize], [px, py, width]);
            if grid.fits_visual(k, cell) {
                grid.put(k, cell);
                true
            } else {
                false
            }
        };

        let fallback_place = |grid: &mut Grid, k: Widget, pref_x: f32, pref_y: f32| {
            let width = if k == Clock && grid.shapes[k as usize].is_none() {
                clock_w
            } else {
                self.shape(k).span()[0] as f32 * unit - GAP
            };
            let cell = grid.snap_visual_cell(k, grid.shapes[k as usize], [pref_x, pref_y, width]);
            let _ = grid.place_nearest(k, cell);
        };

        // Composite bento module: every module is either a single card or two vertically stacked
        // half-height cards (e.g. 2x1 + 2x1 -> 2x2, 1x1 + 1x1 -> 1x2) so rows stay razor-flush.
        #[derive(Clone, Copy)]
        struct Module {
            w: usize,
            h: usize,
            top: Widget,
            bottom: Option<Widget>,
        }

        let build_modules = |items: &[Widget]| -> Vec<Module> {
            let mut mods = Vec::new();
            let mut w21: Vec<Widget> = Vec::new();
            let mut w11: Vec<Widget> = Vec::new();
            for &k in items {
                let [cw, ch] = self.shape(k).span();
                if cw == 2 && ch == 1 {
                    w21.push(k);
                } else if cw == 1 && ch == 1 {
                    w11.push(k);
                } else {
                    mods.push(Module { w: cw, h: ch, top: k, bottom: None });
                }
            }
            for pair in w21.chunks(2) {
                if pair.len() == 2 {
                    mods.push(Module { w: 2, h: 2, top: pair[0], bottom: Some(pair[1]) });
                } else {
                    mods.push(Module { w: 2, h: 1, top: pair[0], bottom: None });
                }
            }
            for pair in w11.chunks(2) {
                if pair.len() == 2 {
                    mods.push(Module { w: 1, h: 2, top: pair[0], bottom: Some(pair[1]) });
                } else {
                    mods.push(Module { w: 1, h: 1, top: pair[0], bottom: None });
                }
            }
            // Place height-2 modules first (wider ones toward center/top), then leftover height-1.
            mods.sort_by_key(|m| (std::cmp::Reverse(m.h), std::cmp::Reverse(m.w)));
            mods
        };

        // Pack modules into horizontal bands (max `band_cols` wide) with razor-straight edges.
        let pack_bands = |mods: Vec<Module>, band_cols: usize| -> Vec<Vec<Module>> {
            let mut bands: Vec<(usize, Vec<Module>)> = Vec::new();
            for m in mods {
                if let Some((used, list)) = bands
                    .iter_mut()
                    .find(|(used, list)| {
                        *used + m.w <= band_cols
                            && list.first().is_none_or(|first| first.h == m.h)
                    })
                {
                    *used += m.w;
                    list.push(m);
                } else {
                    bands.push((m.w, vec![m]));
                }
            }
            bands.into_iter().map(|(_, list)| list).collect()
        };

        // Priority ordering so semantically related widgets sit naturally together.
        let priority = |k: Widget| -> usize {
            match k {
                Weather => 0,
                Github => 1,
                Quote => 2,
                Sticker => 3,
                Calendar => 4,
                Work => 5,
                Monitor => 6,
                Music => 7,
                Countdown => 8,
                Todo => 9,
                Note => 10,
                Task => 11,
                Snippet => 12,
                Devtools => 13,
                Scene => 14,
                Clipboard => 15,
                Shelf => 16,
                Date => 17,
                _ => 30 + k as usize,
            }
        };

        let mut widgets: Vec<Widget> = visible
            .iter()
            .copied()
            .filter(|&k| k != Clock && !k.app())
            .collect();
        widgets.sort_by_key(|&k| priority(k));
        let mut apps: Vec<Widget> = visible
            .iter()
            .copied()
            .filter(|&k| k.app())
            .collect();
        apps.sort_by_key(|&k| {
            let s = self.shape(k).span();
            (std::cmp::Reverse(s[0] * s[1]), std::cmp::Reverse(s[0]), k as usize)
        });

        let place_band_row = |grid: &mut Grid,
                              band: &[Module],
                              origin_x: f32,
                              y: f32,
                              card_gap: f32| {
            let mut x = origin_x;
            for m in band {
                let py = y;
                if !try_place(grid, m.top, x, py) {
                    fallback_place(grid, m.top, x, py);
                }
                if let Some(bot) = m.bottom {
                    let by = py + unit;
                    if !try_place(grid, bot, x, by) {
                        fallback_place(grid, bot, x, by);
                    }
                }
                x += m.w as f32 * unit + card_gap;
            }
        };

        let snap_step = |v: f32| (v / space.step).round().max(0.) * space.step;
        let clock_enabled = visible.contains(&Clock);

        match preset {
            LayoutPreset::Station => {
                // Organic Interleaved Bento Gallery (modeled on station.lxhcool.cn):
                // - Razor-clean top horizon with alternating shapes & color accents:
                //   [2x2] [1x2 Sticker] [4x2 GitHub] [1x1+1x1] [2x2 Quote]
                // - Middle row anchors hero 2x2 cards (Calendar, Work) in the center,
                //   framed by slim 2x1 / 1x1 cards on the sides for breathing rhythm
                //   (never 5 identical 2x2 boxes in a spreadsheet row!).
                // - Bottom naturally tapers instead of forming a heavy rigid brick.
                if clock_enabled {
                    let cx = snap_step(((space.w - clock_w) * 0.5).max(0.));
                    if !try_place(&mut grid, Clock, cx, 0.) {
                        fallback_place(&mut grid, Clock, cx, 0.);
                    }
                }
                let clock_bottom = grid.cells[Clock as usize]
                    .map(|c| c.y + grid.visual_size(Clock, c)[1])
                    .unwrap_or(0.);
                let gallery_top = if clock_enabled {
                    ((clock_bottom + (unit * 1.10).max(88.)) / space.step).ceil() * space.step
                } else {
                    0.
                };

                let cols = max_cols.min(10);
                let block_w = cols as f32 * unit - GAP;
                let origin_x = snap_step(((space.w - block_w) * 0.5).max(0.));

                let mut remaining: Vec<Widget> = visible
                    .iter()
                    .copied()
                    .filter(|&k| k != Clock)
                    .collect();

                let mut take = |pred: &dyn Fn(Widget, [usize; 2]) -> bool| -> Option<Widget> {
                    let pos = remaining.iter().position(|&k| pred(k, self.shape(k).span()))?;
                    Some(remaining.remove(pos))
                };

                let place_at = |grid: &mut Grid, k: Widget, c: usize, r: usize| -> bool {
                    try_place(grid, k, origin_x + c as f32 * unit, gallery_top + r as f32 * unit)
                };

                if cols >= 10 {
                    // --- Top Horizon (Rows 0..2): [2x2] [1x2] [4x2] [1x1+1x1] [2x2] ---
                    // Left 0..2: Weather, or Monitor/Snippet 2x2
                    if let Some(k) = take(&|k, s| k == Weather && s == [2, 2])
                        .or_else(|| take(&|k, s| k == Monitor && s == [2, 2]))
                        .or_else(|| take(&|k, s| !k.app() && s == [2, 2] && k != Quote && k != Calendar && k != Work))
                    {
                        let _ = place_at(&mut grid, k, 0, 0);
                    }
                    // Col 2..3: Sticker (1x2) or twin 1x1
                    if let Some(k) = take(&|k, s| k == Sticker && s == [1, 2])
                        .or_else(|| take(&|_, s| s == [1, 2]))
                    {
                        let _ = place_at(&mut grid, k, 2, 0);
                    } else {
                        if let Some(k) = take(&|_, s| s == [1, 1]) { let _ = place_at(&mut grid, k, 2, 0); }
                        if let Some(k) = take(&|_, s| s == [1, 1]) { let _ = place_at(&mut grid, k, 2, 1); }
                    }
                    // Center 3..7: GitHub (4x2) or two 2x2 hero widgets
                    if let Some(k) = take(&|k, s| k == Github && s == [4, 2])
                        .or_else(|| take(&|_, s| s == [4, 2]))
                    {
                        let _ = place_at(&mut grid, k, 3, 0);
                    } else {
                        if let Some(k) = take(&|k, s| k == Calendar && s == [2, 2])
                            .or_else(|| take(&|_, s| s == [2, 2]))
                        {
                            let _ = place_at(&mut grid, k, 3, 0);
                        }
                        if let Some(k) = take(&|k, s| k == Work && s == [2, 2])
                            .or_else(|| take(&|_, s| s == [2, 2]))
                        {
                            let _ = place_at(&mut grid, k, 5, 0);
                        }
                    }
                    // Col 7..8: twin 1x1 (Date + an App) breaking up GitHub and Quote
                    if let Some(k) = take(&|k, s| k == Date && s == [1, 1])
                        .or_else(|| take(&|_, s| s == [1, 1]))
                    {
                        let _ = place_at(&mut grid, k, 7, 0);
                    }
                    if let Some(k) = take(&|k, s| k.app() && s == [1, 1])
                        .or_else(|| take(&|_, s| s == [1, 1]))
                    {
                        let _ = place_at(&mut grid, k, 7, 1);
                    }
                    // Far right 8..10: Quote (2x2 warm amber accent)
                    if let Some(k) = take(&|k, s| k == Quote && s == [2, 2])
                        .or_else(|| take(&|_, s| s == [2, 2]))
                    {
                        let _ = place_at(&mut grid, k, 8, 0);
                    }

                    // --- Middle Band (Rows 2..4): slim/apps framing center Calendar + Work ---
                    // Left 0..1: two 1x1 apps or 1x2
                    if let Some(k) = take(&|k, s| k.app() && s == [1, 1])
                        .or_else(|| take(&|_, s| s == [1, 1]))
                    {
                        let _ = place_at(&mut grid, k, 0, 2);
                    }
                    if let Some(k) = take(&|k, s| k.app() && s == [1, 1])
                        .or_else(|| take(&|_, s| s == [1, 1]))
                    {
                        let _ = place_at(&mut grid, k, 0, 3);
                    }
                    // Col 1..3: two stacked 2x1 folders/widgets, or a 2x2 folder/monitor
                    if let Some(k1) = take(&|k, s| k.app() && s == [2, 1]) {
                        let _ = place_at(&mut grid, k1, 1, 2);
                        if let Some(k2) = take(&|k, s| k.app() && s == [2, 1])
                            .or_else(|| take(&|_, s| s == [2, 1]))
                        {
                            let _ = place_at(&mut grid, k2, 1, 3);
                        }
                    } else if let Some(k) = take(&|k, s| k.app() && s == [2, 2])
                        .or_else(|| take(&|k, s| k == Monitor && s == [2, 2]))
                        .or_else(|| take(&|_, s| s == [2, 2]))
                    {
                        let _ = place_at(&mut grid, k, 1, 2);
                    }
                    // Center 3..5: Calendar (2x2)
                    if let Some(k) = take(&|k, s| k == Calendar && s == [2, 2])
                        .or_else(|| take(&|_, s| s == [2, 2]))
                    {
                        let _ = place_at(&mut grid, k, 3, 2);
                    }
                    // Center 5..7: Work (2x2)
                    if let Some(k) = take(&|k, s| k == Work && s == [2, 2])
                        .or_else(|| take(&|_, s| s == [2, 2]))
                    {
                        let _ = place_at(&mut grid, k, 5, 2);
                    }
                    // Right 7..9: Music (2x1) on top + Countdown/Task/Folder (2x1) below
                    if let Some(k1) = take(&|k, s| k == Music && s == [2, 1])
                        .or_else(|| take(&|_, s| s == [2, 1]))
                    {
                        let _ = place_at(&mut grid, k1, 7, 2);
                        if let Some(k2) = take(&|k, s| matches!(k, Countdown | Task) && s == [2, 1])
                            .or_else(|| take(&|_, s| s == [2, 1]))
                        {
                            let _ = place_at(&mut grid, k2, 7, 3);
                        }
                    } else if let Some(k) = take(&|k, s| k == Countdown && s == [2, 2])
                        .or_else(|| take(&|_, s| s == [2, 2]))
                    {
                        let _ = place_at(&mut grid, k, 7, 2);
                    }
                    // Far right 9..10: 1x1 apps
                    if let Some(k) = take(&|_, s| s == [1, 1]) {
                        let _ = place_at(&mut grid, k, 9, 2);
                    }
                    if let Some(k) = take(&|_, s| s == [1, 1]) {
                        let _ = place_at(&mut grid, k, 9, 3);
                    }
                }

                // Pack any remaining widgets & apps cleanly into open gaps inside cols 0..cols
                // (preferring 2x2 / 2x1 first, then 1x1 into leftover corners for organic taper).
                remaining.sort_by_key(|&k| {
                    let s = self.shape(k).span();
                    (std::cmp::Reverse(s[0] * s[1]), std::cmp::Reverse(s[1]), priority(k))
                });
                let max_bento_rows = ((space.h - gallery_top) / unit).floor().max(6.) as usize;
                for k in remaining {
                    let span = self.shape(k).span();
                    let limit_c = cols.saturating_sub(span[0]);
                    let mut placed = false;
                    'scan: for r in 0..max_bento_rows {
                        for c in 0..=limit_c {
                            if place_at(&mut grid, k, c, r) {
                                placed = true;
                                break 'scan;
                            }
                        }
                    }
                    if !placed {
                        fallback_place(&mut grid, k, origin_x, gallery_top);
                    }
                }

                // Vertically center the whole composition on screen with comfortable top margin.
                let mut min_y = f32::INFINITY;
                let mut max_y = 0.0f32;
                let mut group = Selection::default();
                for &k in &visible {
                    if let Some(cell) = grid.cells[k as usize] {
                        let [_, vh] = grid.visual_size(k, cell);
                        min_y = min_y.min(cell.y);
                        max_y = max_y.max(cell.y + vh);
                        group.toggle(k);
                    }
                }
                if min_y.is_finite() && max_y > min_y {
                    let spare = (space.h - (max_y - min_y)).max(0.);
                    let desired_top = (spare * 0.40).max(unit * 0.35).min(spare);
                    let shift = desired_top - min_y;
                    if shift > space.step * 0.5 {
                        let _ = grid.translate(group, 0., shift);
                    }
                }
            }
            LayoutPreset::LeftDock | LayoutPreset::RightDock => {
                // Clean flush side rail (4 or 6 cols wide depending on widget count),
                // leaving the opposite side of the wallpaper completely open!
                let is_right = preset == LayoutPreset::RightDock;
                let total_area: usize = visible
                    .iter()
                    .filter(|&&k| k != Clock)
                    .map(|&k| {
                        let s = self.shape(k).span();
                        s[0] * s[1]
                    })
                    .sum();
                let rail_cols = if total_area > 28 && max_cols >= 12 {
                    6
                } else {
                    max_cols.min(4)
                };
                let rail_w = rail_cols as f32 * unit - GAP;
                let origin_x = if is_right {
                    (((space.w - rail_w) / space.step).floor().max(0.)) * space.step
                } else {
                    0.
                };
                let mut y = 0.;
                if clock_enabled {
                    let cx = if is_right {
                        0.
                    } else {
                        (((space.w - clock_w) / space.step).floor().max(0.)) * space.step
                    };
                    if !try_place(&mut grid, Clock, cx, unit * 0.35) {
                        fallback_place(&mut grid, Clock, cx, 0.);
                    }
                }
                let mut all_items = widgets;
                all_items.extend(apps);
                let bands = pack_bands(build_modules(&all_items), rail_cols);
                for band in &bands {
                    let band_h = band.iter().map(|m| m.h).max().unwrap_or(1);
                    place_band_row(&mut grid, band, origin_x, y, 0.);
                    y += band_h as f32 * unit;
                }
            }
            LayoutPreset::SplitSides => {
                // Framed Split Wings: big hero clock at top-center,
                // flush 4-col left wing (widgets) + flush 4-col right wing (media & apps),
                // keeping the entire center wallpaper wide open!
                if clock_enabled {
                    let cx = snap_step(((space.w - clock_w) * 0.5).max(0.));
                    if !try_place(&mut grid, Clock, cx, unit * 0.35) {
                        fallback_place(&mut grid, Clock, cx, 0.);
                    }
                }
                let wing = max_cols.min(4);
                let wing_w = wing as f32 * unit - GAP;
                let lx = 0.;
                let rx = (((space.w - wing_w) / space.step).floor().max(0.)) * space.step;
                let mut left_items = Vec::new();
                let mut right_items = Vec::new();
                for k in widgets {
                    if matches!(k, Weather | Calendar | Monitor | Work | Github | Todo | Note | Devtools) {
                        left_items.push(k);
                    } else {
                        right_items.push(k);
                    }
                }
                right_items.extend(apps);
                let mut ly = 0.;
                for band in &pack_bands(build_modules(&left_items), wing) {
                    let bh = band.iter().map(|m| m.h).max().unwrap_or(1);
                    place_band_row(&mut grid, band, lx, ly, 0.);
                    ly += bh as f32 * unit;
                }
                let mut ry = 0.;
                for band in &pack_bands(build_modules(&right_items), wing) {
                    let bh = band.iter().map(|m| m.h).max().unwrap_or(1);
                    place_band_row(&mut grid, band, rx, ry, 0.);
                    ry += bh as f32 * unit;
                }
            }
        }

        self.remember(&grid);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutPreset {
    Station,
    LeftDock,
    RightDock,
    SplitSides,
}

// The Shell bag stores the desktop view's logical icon size. Apply monitor
// scaling only when converting the common grid to physical pixels.
pub type Display = (RECT, RECT, f64, u32);
pub fn desktop_display() -> Display {
    use windows::{
        Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        core::w,
    };
    let (work, screen, dpi) = crate::appearance_preview::display_info();
    let mut icon = 0u32;
    let mut len = size_of::<u32>() as u32;
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\Shell\\Bags\\1\\Desktop"),
            w!("IconSize"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut icon as *mut u32).cast()),
            Some(&mut len),
        );
    }
    (
        work,
        screen,
        dpi,
        if (16..=256).contains(&icon) { icon } else { 32 },
    )
}

const FIXED_STEP: f32 = 87.;
const FIXED_GAP: f32 = 15.;
const NAMED_GAP: f32 = 25.;
const GAP: f32 = 10.;
const CAPTION: f32 = 18.;
pub const CARD_RADIUS: f32 = 22.;
const WIDGET_SCALE: f32 = 0.90;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Corner {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
    Center,
}
impl Corner {
    pub fn at([l, t, r, b]: [f32; 4], [x, y]: [f32; 2]) -> Option<Self> {
        if x < l || x > r || y < t || y > b {
            return None;
        }
        if (x - (l + r) * 0.5).abs() <= (r - l) / 6. && (y - (t + b) * 0.5).abs() <= (b - t) / 6. {
            return Some(Self::Center);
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
    #[serde(deserialize_with = "read_slots", serialize_with = "write_slots")]
    corners: [Option<Corner>; ALL.len()],
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub names: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_opt_slots",
        serialize_with = "write_opt_slots"
    )]
    shapes: Option<[Option<Shape>; ALL.len()]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    apps: Option<[u64; APPS.len()]>,
    #[serde(default, skip_serializing_if = "no_large_apps")]
    large: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    widths: Option<[u8; 5]>,
    pub density: u8,
    #[serde(deserialize_with = "read_slots", serialize_with = "write_slots")]
    places: [Option<Place>; ALL.len()],
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    modular: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    saved_unit: Option<u16>,
}
impl Default for Arrangement {
    fn default() -> Self {
        Self {
            custom: false,
            names: false,
            shapes: None,
            apps: None,
            large: 0,
            corners: [None; ALL.len()],
            widths: None,
            density: 1,
            places: [None; ALL.len()],
            modular: false,
            saved_unit: None,
        }
    }
}
fn no_large_apps(large: &u16) -> bool {
    *large == 0
}
fn write_slots<S: serde::Serializer, T: Serialize>(
    v: &[Option<T>; ALL.len()],
    s: S,
) -> Result<S::Ok, S::Error> {
    if v[GALLERY.len()..].iter().all(Option::is_none) {
        v[..GALLERY.len()].serialize(s)
    } else {
        v.as_slice().serialize(s)
    }
}
fn write_opt_slots<S: serde::Serializer, T: Serialize>(
    v: &Option<[Option<T>; ALL.len()]>,
    s: S,
) -> Result<S::Ok, S::Error> {
    match v {
        Some(arr) => write_slots(arr, s),
        None => s.serialize_none(),
    }
}
fn read_opt_slots<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<[Option<T>; ALL.len()]>, D::Error> {
    Option::<Vec<Option<T>>>::deserialize(d)?
        .map(expand_slots)
        .transpose()
}
fn read_slots<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<[Option<T>; ALL.len()], D::Error> {
    expand_slots(Vec::<Option<T>>::deserialize(d)?)
}
// Slot arrays follow enum order. New cards precede the clock and all existing launchers.
fn expand_slots<T, E: serde::de::Error>(
    mut v: Vec<Option<T>>,
) -> Result<[Option<T>; ALL.len()], E> {
    if let Some(count) = PREVIOUS_COUNTS.into_iter()
        .find(|&n| v.len() == n + 1 || v.len() == n + 1 + APPS.len())
    {
        v.splice(count..count, (count..CARDS.len()).map(|_| None));
    }
    if v.len() == GALLERY.len() {
        v.resize_with(ALL.len(), || None);
    }
    v.try_into().map_err(|_| E::custom("invalid desktop slot count"))
}
impl Arrangement {
    fn preset(&self, k: Widget) -> Option<Shape> {
        self.shapes.as_ref().and_then(|v| v[k as usize])
    }
    pub fn set_shape(&mut self, k: Widget, shape: Option<Shape>) {
        let shapes = self.shapes.get_or_insert([None; ALL.len()]);
        shapes[k as usize] = shape;
        if shapes.iter().all(Option::is_none) {
            self.shapes = None;
        }
    }
    pub fn app_id(self, k: Widget) -> u64 {
        if !k.app() {
            return 0;
        }
        self.apps.map_or(0, |ids| ids[k as usize - GALLERY.len()])
    }
    pub fn assign(&mut self, k: Widget, id: u64) {
        let index = k as usize - GALLERY.len();
        let prev = self.apps.map_or(0, |ids| ids[index]);
        let ids = self.apps.get_or_insert([0; APPS.len()]);
        ids[index] = id;
        if id == 0 || prev == 0 {
            self.places[k as usize] = None;
            self.corners[k as usize] = None;
            self.large &= !(1 << index);
            let empty = ids.iter().all(|&id| id == 0);
            self.set_shape(k, None);
            if empty {
                self.apps = None;
            }
        }
    }
    pub(super) fn apply_app_default_shape(&mut self, k: Widget, shape: Shape, is_replace: bool) {
        let index = k as usize - GALLERY.len();
        if shape == Shape::Small {
            self.large &= !(1 << index);
        }
        self.set_shape(k, Some(shape));
        if is_replace {
            if shape == Shape::Small {
                if let Some(p) = self.places[k as usize].as_mut() {
                    p.width = 0;
                }
            } else if shape == Shape::Square
                && self.places[k as usize].is_some_and(|p| p.width < 140)
            {
                self.places[k as usize] = None;
            }
        }
    }
    pub fn corner(&self, k: Widget) -> Corner {
        self.corners[k as usize].unwrap_or(match k {
            Clock | Date | Work => Corner::TopRight,
            Weather | Calendar | Sticker | Quote => Corner::TopLeft,
            Music | Monitor | Task => Corner::BottomLeft,
            Countdown => Corner::BottomRight,
            _ => Corner::TopRight,
        })
    }
    pub fn anchor(&mut self, k: Widget, c: Corner) {
        self.corners[k as usize] = Some(c);
    }
    pub fn valid(self) -> bool {
        self.density <= 2
            && ALL.iter().all(|&k| {
                self.preset(k).is_none_or(|shape| {
                    if k.app() {
                        matches!(shape, Shape::Small | Shape::Wide | Shape::Tall | Shape::Square)
                    } else {
                        Shape::options(k, false).contains(&shape)
                    }
                })
            })
            && self
                .widths
                .is_none_or(|ws| ws.iter().all(|w| (4..=40).contains(w)))
            && self.places.iter().flatten().all(|p| p.width > 0)
    }
    pub fn step(self) -> f32 {
        [8., 16., 24.][self.density.min(2) as usize]
    }
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn normalize_shapes(&mut self) {
        self.custom = true;
        for k in GALLERY {
            if let Some(shape) = self.preset(k)
                && !Shape::options(k, false).contains(&shape)
            {
                let choices = Shape::options(k, false);
                let fallback = if choices.contains(&Shape::Square) { Shape::Square } else { choices[0] };
                self.set_shape(k, Some(fallback));
                self.places[k as usize] = None;
            }
        }
    }
    pub fn clear(&mut self) {
        self.places = [None; ALL.len()];
        self.modular = false;
        self.saved_unit = None;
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
    pub caption: f32,
    icon: f32,
}
impl Space {
    fn new((work, screen, dpi, icon): Display, step: f32) -> Self {
        // Use the full display for the density floor, but fit the grid in the
        // work area. A taskbar change must not change the base scale.
        let short_edge = (screen.right - screen.left).min(screen.bottom - screen.top) as f32;
        let dpi = (dpi as f32).max(0.1);
        let dpi = dpi.max((short_edge / 1440.).min(dpi * 1.25)) * WIDGET_SCALE;
        let width = (work.right - work.left).max(1) as f32 / dpi;
        let height = (work.bottom - work.top).max(1) as f32 / dpi;
        let margin = 22_f32.min(width * 0.04).min(height * 0.06);
        let reserve = (height * 0.12).min(78.);
        Self {
            x: (work.left - screen.left) as f32 + margin * dpi,
            y: (work.top - screen.top) as f32 + margin * dpi,
            w: width - 2. * margin,
            h: height - margin - reserve,
            dpi,
            step,
            caption: 0.,
            icon: icon as f32,
        }
    }
    fn pixels(self, [l, t, w, h]: [f32; 4], caption_px: f32) -> [f32; 4] {
        // Rounding the two edges separately makes identical cards differ by
        // a pixel depending on where they sit at fractional DPI.
        let extent = |v: f32| (v * self.dpi).round();
        let x = (self.x + l * self.dpi).round();
        let y = (self.y + t * self.dpi).round();
        [x, y, x + extent(w), y + extent(h) + caption_px]
    }
    fn pitch(self, custom: bool) -> f32 {
        if custom { self.unit() } else { FIXED_STEP }
    }
    fn gap(self, custom: bool) -> f32 {
        if self.caption > 0. {
            NAMED_GAP.max(self.pitch(custom) - 66.)
        } else if custom {
            GAP
        } else {
            FIXED_GAP
        }
    }
    fn dimensions(self, shape: Shape, custom: bool) -> [f32; 2] {
        shape.dimensions(self.pitch(custom), self.gap(custom))
    }
    fn cell_pixels(self, cell: Cell, caption_px: f32) -> [f32; 4] {
        let gap = self.gap(true);
        self.pixels([cell.x, cell.y, cell.w - gap, cell.h - gap], caption_px)
    }
    fn unit(self) -> f32 {
        (FIXED_STEP / self.step).ceil() * self.step
    }
    fn snap(self, k: Widget, shape: Option<Shape>, [x, y, width]: [f32; 3]) -> Cell {
        self.snap_with_gap(k, shape, [x, y, width], GAP)
    }
    fn snap_visual(self, k: Widget, shape: Option<Shape>, [x, y, width]: [f32; 3]) -> Cell {
        self.snap_with_gap(k, shape, [x, y, width], self.gap(true))
    }
    fn snap_with_gap(
        self,
        k: Widget,
        shape: Option<Shape>,
        [x, y, width]: [f32; 3],
        edge_gap: f32,
    ) -> Cell {
        let round = |v: f32| (v / self.step).round() * self.step;
        let floor = |v: f32| (v / self.step).floor() * self.step;
        let (w, h) = if shape.is_none() {
            let [a, b] = k.artwork();
            let min = ((184. + GAP) / self.step).ceil() * self.step;
            let max = floor(self.w + GAP)
                .min(floor(self.h * a / b + GAP))
                .max(min);
            let w = round(width + GAP).clamp(min, max);
            (w, (w - GAP) * b / a + GAP)
        } else {
            // Spans include the trailing gap. Two small squares plus one gap
            // are exactly as wide as a single horizontal card.
            let [cols, rows] = shape.unwrap().span();
            let (a, b) = match cols.cmp(&rows) {
                std::cmp::Ordering::Greater => (2., 1.),
                std::cmp::Ordering::Less => (1., 2.),
                _ => (1., 1.),
            };
            let min = if a == 1.
                && b == 1.
                && !k.app()
                && !Shape::options(k, false).contains(&Shape::Small)
            {
                ((1.5 * self.unit()) / self.step).ceil() * self.step
            } else {
                self.unit()
            };
            let max = floor(((self.w + GAP) / a).min((self.h + GAP) / b)).max(min);
            let short = round((width + GAP) / a).clamp(min, max);
            (short * a, short * b)
        };
        Cell {
            x: round(x).clamp(0., floor(self.w + edge_gap - w).max(0.)),
            y: round(y).clamp(0., floor(self.h + edge_gap - h).max(0.)),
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
    fn intersects(self, o: Self) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }
}

// Editor-only state. Neither selection nor keyboard focus belongs in a saved layout.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Selection(u64);
impl Selection {
    pub fn one(k: Widget) -> Self {
        Self(1u64 << k as usize)
    }
    pub fn contains(self, k: Widget) -> bool {
        self.0 & Self::one(k).0 != 0
    }
    pub fn toggle(&mut self, k: Widget) {
        self.0 ^= Self::one(k).0;
    }
    pub fn len(self) -> u32 {
        self.0.count_ones()
    }
    pub fn members(self) -> impl Iterator<Item = Widget> {
        ALL.into_iter().filter(move |&k| self.contains(k))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Grid {
    bounds: [Option<[f32; 4]>; ALL.len()],
    cells: [Option<Cell>; ALL.len()],
    folder_counts: [u8; APPS.len()],
    pub space: Space,
    pub radius: f32,
    pub editable: bool,
    shapes: [Option<Shape>; ALL.len()],
}
impl Grid {
    fn new(space: Space, folder_counts: [u8; APPS.len()]) -> Self {
        Self {
            bounds: [None; ALL.len()],
            cells: [None; ALL.len()],
            folder_counts,
            space,
            editable: false,
            shapes: [None; ALL.len()],
            radius: CARD_RADIUS * space.dpi,
        }
    }
    // Scale the glyph independently of the widget layout. Ratios work in
    // desktop pixels as well as in the reduced editor and drag preview.
    pub fn icon_ratio(&self, k: Widget, folder: bool) -> f32 {
        let scale = self.radius / CARD_RADIUS;
        let small_side = (self.space.dimensions(Shape::Small, self.editable)[0] * scale).round();
        if folder {
            // Keep folder sub-icons compact and identical across all folder shapes.
            let icon = (self.space.icon * scale)
                .round()
                .clamp(small_side * 0.50, small_side * 0.54);
            let side = self
                .get(k)
                .map(|[l, t, r, b]| (r - l).min(b - t - self.caption()))
                .unwrap_or(small_side);
            (icon / side.max(1.)).min(1.)
        } else {
            // Standalone 1x1 app icons fill more of their tile so the bezel stays slim.
            let icon = (self.space.icon * scale)
                .round()
                .clamp(small_side * 0.64, small_side * 0.68);
            (icon / small_side.max(1.)).min(1.)
        }
    }
    pub fn caption(&self) -> f32 {
        (self.space.caption * self.radius / CARD_RADIUS).round()
    }
    pub fn get(&self, k: Widget) -> Option<[f32; 4]> {
        self.bounds[k as usize]
    }
    pub fn cycle(&self, from: Option<Widget>, backward: bool) -> Option<Widget> {
        let mut items: Vec<_> = ALL.into_iter().filter(|&k| self.get(k).is_some()).collect();
        items.sort_by_key(|&k| {
            let [x, y, _, _] = self.get(k).unwrap();
            (y as i32, x as i32)
        });
        if backward {
            items.reverse();
        }
        let i = from
            .and_then(|k| items.iter().position(|&v| v == k))
            .map_or(0, |i| i + 1);
        items.get(i).or_else(|| items.first()).copied()
    }

    // Translate the selection by one shared, snapped delta. Test the destination
    // against stationary cards only, so a card can enter a teammate's old cell.
    pub fn translate(&mut self, group: Selection, dx: f32, dy: f32) -> bool {
        if !self.editable || group.len() == 0 {
            return false;
        }
        let step = self.space.step;
        let mut dx = (dx / step).round() * step;
        let mut dy = (dy / step).round() * step;
        let mut next = *self;
        for k in group.members() {
            let Some(cell) = next.cells[k as usize].take() else {
                return false;
            };
            let [w, h] = self.visual_size(k, cell);
            dx = dx.clamp(-cell.x, ((self.space.w - w - cell.x) / step).floor() * step);
            dy = dy.clamp(-cell.y, ((self.space.h - h - cell.y) / step).floor() * step);
        }
        let mut valid = true;
        for k in group.members() {
            let mut cell = self.cells[k as usize].unwrap();
            cell.x += dx;
            cell.y += dy;
            valid &= next.fits_visual(k, cell);
            next.put(k, cell);
        }
        self.bounds = next.bounds;
        if valid {
            self.cells = next.cells;
        }
        valid
    }

    pub fn shape(&self, k: Widget) -> Option<Shape> {
        self.shape_for(k, self.cells[k as usize])
    }
    fn shape_for(&self, k: Widget, cell: Option<Cell>) -> Option<Shape> {
        let shape = self.shapes[k as usize]?;
        if let Some(cell) = cell {
            let unit = self.space.unit();
            let h = cell.h;
            if cell.w == h {
                return Some(if h < 1.5 * unit && (k.app() || Shape::options(k, false).contains(&Shape::Small)) {
                    Shape::Small
                } else if h < 3. * unit {
                    Shape::Square
                } else {
                    Shape::Large
                });
            }
            if cell.w > h {
                return Some(if h < 1.5 * unit {
                    Shape::Wide
                } else if k == Weather && h >= 2.5 * unit {
                    Shape::Panorama
                } else {
                    Shape::Banner
                });
            }
        }
        Some(shape)
    }
    fn place_nearest(&mut self, k: Widget, rect: Cell) -> bool {
        let space = self.space;
        if self.fits(k, rect) {
            self.put(k, rect);
            return true;
        }
        let mut xs = vec![0., rect.x];
        let mut ys = vec![0., rect.y];
        for other in self.cells.iter().flatten() {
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
                if self.fits(k, test) {
                    cost = distance;
                    best = Some(test);
                }
            }
        }
        if let Some(target) = best {
            self.put(k, target);
            true
        } else {
            false
        }
    }
    // Always compute the painted face in physical pixels, including the
    // renderer's rounding at fractional display scales.
    fn body_in(&self, k: Widget, shape: Option<Shape>, [l, t, r, b]: [f32; 4]) -> [f32; 4] {
        let rect = [l, t, r, b - self.caption()];
        if !k.app() {
            return rect;
        }
        let n = self.folder_counts[k as usize - GALLERY.len()];
        super::launcher::launcher_body(rect, shape, (n != 0).then_some(n as usize))
    }
    pub fn body(&self, k: Widget) -> Option<[f32; 4]> {
        Some(self.body_in(k, self.shape(k), self.get(k)?))
    }
    fn footprint(&self, k: Widget, cell: Cell) -> Footprint {
        let caption = self.caption();
        let bounds = self.space.cell_pixels(cell, caption);
        let body = self.body_in(k, self.shape_for(k, Some(cell)), bounds);
        let label = (caption > 0.).then(|| {
            let pad = super::cards::label_padding(bounds[2] - bounds[0], caption);
            [bounds[0] - pad, body[3], bounds[2] + pad, body[3] + caption]
        });
        Footprint { body, label }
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
    fn visual_size(&self, k: Widget, cell: Cell) -> [f32; 2] {
        let fp = self.footprint(k, cell);
        let dpi = self.space.dpi.max(0.1);
        let bottom = fp.label.map_or(fp.body[3], |l| l[3]);
        [(fp.body[2] - fp.body[0]) / dpi, (bottom - fp.body[1]) / dpi]
    }
    fn snap_visual_cell(&self, k: Widget, shape: Option<Shape>, [x, y, width]: [f32; 3]) -> Cell {
        let mut cell = self.space.snap_visual(k, shape, [x, y, width]);
        let [vw, vh] = self.visual_size(k, cell);
        let step = self.space.step;
        let max_x = ((self.space.w - vw) / step).floor().max(0.) * step;
        let max_y = ((self.space.h - vh) / step).floor().max(0.) * step;
        cell.x = (x / step).round().mul_add(step, 0.).clamp(0., max_x);
        cell.y = (y / step).round().mul_add(step, 0.).clamp(0., max_y);
        cell
    }
    fn fits_visual(&self, k: Widget, rect: Cell) -> bool {
        // GAP is the spacing for automatic packing, not an extra invisible
        // border around a manually positioned tile.
        let candidate = self.footprint(k, rect);
        let [vw, vh] = self.visual_size(k, rect);
        rect.x >= 0.
            && rect.y >= 0.
            && rect.x + vw <= self.space.w + 1.
            && rect.y + vh <= self.space.h + 1.
            && ALL.into_iter().all(|other| {
                other == k || self.cells[other as usize].is_none_or(|cell| {
                    !candidate.overlaps(self.footprint(other, cell))
                })
            })
    }
    fn put(&mut self, k: Widget, c: Cell) {
        self.cells[k as usize] = Some(c);
        self.bounds[k as usize] = Some(self.space.cell_pixels(c, self.caption()));
    }
    // Work in desktop DIPs. Invalid destinations can be drawn as a warning
    // in the preview but are never committed to the desktop.
    pub fn resize_step(&self, k: Widget) -> f32 {
        let wide =
            self.cells[k as usize].is_some_and(|c| c.w > c.h && self.shapes[k as usize].is_some());
        if wide {
            2. * self.space.step
        } else {
            self.space.step
        }
    }
    // A single grid step is only a few pixels at preview scale. Snap small
    // misses into a gap, but do not displace another card or change its size.
    pub fn drag(&mut self, k: Widget, dx: f32, dy: f32, resize: bool) -> bool {
        if self.edit(k, dx, dy, resize) {
            return true;
        }
        if resize {
            return false;
        }
        let Some(cell) = self.cells[k as usize] else {
            return false;
        };
        let mut best = None;
        let mut distance = f32::INFINITY;
        for i in -1..=1 {
            for j in -1..=1 {
                let step = self.space.step;
                let mut test = *self;
                if test.edit(k, dx + i as f32 * step, dy + j as f32 * step, false) {
                    let target = test.cells[k as usize].unwrap();
                    let d = (target.x - cell.x - dx).hypot(target.y - cell.y - dy);
                    if d < distance {
                        distance = d;
                        best = Some(test);
                    }
                }
            }
        }
        if let Some(grid) = best {
            *self = grid;
            return true;
        }
        false
    }
    pub fn edit(&mut self, k: Widget, dx: f32, dy: f32, resize: bool) -> bool {
        let Some(c) = self.cells[k as usize] else {
            return false;
        };
        let [width, _] = c.size();
        let values = if resize {
            let delta = if dx.abs() >= dy.abs() {
                dx
            } else {
                dy * c.w / c.h
            };
            [c.x, c.y, width + delta]
        } else {
            [c.x + dx, c.y + dy, width]
        };
        let next = self.snap_visual_cell(k, self.shapes[k as usize], values);
        let ok = self.fits_visual(k, next);
        if ok {
            self.put(k, next);
        } else {
            self.bounds[k as usize] = Some(self.space.cell_pixels(next, self.caption()));
        }
        ok
    }
}
struct Footprint {
    body: [f32; 4],
    label: Option<[f32; 4]>,
}

impl Footprint {
    fn overlaps(&self, other: Self) -> bool {
        // A label can be wider than a compact launcher. Reserve just its
        // own row without blocking the transparent sides of the tile.
        std::iter::once(self.body).chain(self.label).any(|[l, t, r, b]| {
            std::iter::once(other.body).chain(other.label).any(|[x, y, u, v]| {
                l < u && x < r && t < v && y < b
            })
        })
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
    fn display(w: i32, h: i32, dpi: f64) -> Display {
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
            32,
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
            for mask in 0..1 << LEGACY_GALLERY_LEN {
                let mut layout = Layout::starter();
                for (i, k) in GALLERY.into_iter().take(LEGACY_GALLERY_LEN).enumerate() {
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
        for &k in &CARDS[..LEGACY_CARDS_LEN] {
            layout.cards[k as usize].enabled = true;
        }
        let screen = display(3880, 2160, 1.5);
        let grid = layout.arrange(screen);
        let clock = grid.get(Clock).unwrap();
        assert!((clock[0] + clock[2] - 3920.).abs() <= 2.);
        assert_eq!(clock[1], (22. * 1.5 * WIDGET_SCALE).round());
        let s1 = (72. * 1.5 * WIDGET_SCALE).round();
        let s2 = (159. * 1.5 * WIDGET_SCALE).round();
        let s4 = (333. * 1.5 * WIDGET_SCALE).round();
        for &k in &CARDS[..LEGACY_CARDS_LEN] {
            let [l, t, r, b] = grid.get(k).unwrap();
            let expected = match k {
                Sticker => [s1, s2],
                Countdown | Task => [s2, s1],
                Music => [s4, s2],
                _ => [s2, s2],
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
    fn adjacent_folders_align_flush_with_standard_grid_cells() {
        let screen = display(3880, 2160, 1.5);
        let mut layout = empty_free_layout();
        let mut library = crate::desktop_clock::launcher::Library::default();
        for (kind, count, x) in [(App5, 2, 64), (App6, 3, 240)] {
            layout.arrangement.assign(kind, library.test_folder(count));
            layout.arrangement.set_shape(kind, Some(Shape::Wide));
            layout.arrangement.places[kind as usize] = Some(Place { x, y: 0, width: 166 });
        }
        let grid = layout.with_launchers(&library).arrange(screen);
        let left = grid.body(App5).unwrap();
        let right = grid.body(App6).unwrap();
        assert_eq!(left[2] - left[0], (166. * 1.5 * WIDGET_SCALE).round());
        assert_eq!(right[2] - right[0], left[2] - left[0]);
        assert!(right[0] > left[2]);
    }

    #[test]
    fn all_widgets_and_trimmed_folders_reach_all_four_edges() {
        let screen = display(3880, 2160, 1.5);
        let mut library = crate::desktop_clock::launcher::Library::default();
        let mut layout = empty_free_layout();
        layout.arrangement.density = 0;
        layout.cards[Weather as usize].enabled = true;
        layout.arrangement.assign(App1, 1);
        layout.arrangement.assign(App2, library.test_folder(2));
        layout.arrangement.set_shape(App2, Some(Shape::Wide));
        layout.arrangement.assign(App3, library.test_folder(4));
        layout.arrangement.set_shape(App3, Some(Shape::Square));
        layout.arrangement.assign(App4, library.test_folder(5));
        layout.arrangement.set_shape(App4, Some(Shape::Square));
        for k in [Weather, App1, App2, App3, App4] {
            let mut single = empty_free_layout();
            single.arrangement.density = 0;
            if k == Weather {
                single.cards[Weather as usize].enabled = true;
            } else {
                single.arrangement.assign(k, layout.arrangement.app_id(k));
                single.arrangement.set_shape(k, layout.arrangement.preset(k));
            }
            let mut grid = single.with_launchers(&library).arrange(screen);
            let s = grid.space;
            let step_px = s.step * s.dpi;
            // Top-left
            assert!(grid.drag(k, -9999., -9999., false));
            let tl = grid.body(k).unwrap();
            assert!((tl[0] - s.x).abs() <= 1., "{k:?} left edge: {tl:?} vs {}", s.x);
            assert!((tl[1] - s.y).abs() <= 1., "{k:?} top edge: {tl:?} vs {}", s.y);
            // Bottom-right
            assert!(grid.drag(k, 9999., 9999., false));
            let br = grid.body(k).unwrap();
            let right_edge = s.x + s.w * s.dpi;
            let bottom_edge = s.y + s.h * s.dpi;
            assert!(
                right_edge - br[2] >= -1.5 && right_edge - br[2] <= step_px + 1.5,
                "{k:?} right edge: {br:?} vs {right_edge}"
            );
            assert!(
                bottom_edge - br[3] >= -1.5 && bottom_edge - br[3] <= step_px + 1.5,
                "{k:?} bottom edge: {br:?} vs {bottom_edge}"
            );
        }
    }

    fn empty_free_layout() -> Layout {
        let mut layout = Layout::starter();
        layout.clock.enabled = false;
        layout.cards = defaults();
        layout.arrangement.custom = true;
        layout.arrangement.modular = true;
        layout.arrangement.saved_unit = Some(88);
        layout.arrangement.density = 0;
        layout
    }

    #[test]
    fn weather_snaps_below_icons_beside_a_folder_at_right_edge() {
        let screen = display(3880, 2160, 1.5);
        let mut layout = empty_free_layout();
        let mut library = crate::desktop_clock::launcher::Library::default();
        layout.arrangement.assign(App10, library.test_folder(7));
        layout.arrangement.assign(App3, 3);
        layout.arrangement.assign(App4, 4);
        layout.cards[Weather as usize].enabled = true;
        for (kind, shape, x, y, width) in [
            (App10, Shape::Square, 2176, 704, 166),
            (App3, Shape::Small, 2432, 704, 78),
            (App4, Shape::Small, 2344, 704, 78),
            (Weather, Shape::Square, 1640, 0, 166),
        ] {
            layout.arrangement.set_shape(kind, Some(shape));
            layout.arrangement.places[kind as usize] = Some(Place { x, y, width });
        }
        let mut grid = layout.with_launchers(&library).arrange(screen);
        let original = grid;
        // The pointer lands just inside the two icons; one snap down clears them cleanly.
        assert!(grid.drag(Weather, 704., 784., false));
        let weather = grid.body(Weather).unwrap();
        assert_eq!(weather[0] - grid.body(App10).unwrap()[2], 3.);
        assert!(weather[1] > grid.body(App4).unwrap()[3]);
        for k in [App10, App3, App4] {
            assert_eq!(grid.get(k), original.get(k));
        }
        layout.remember(&grid);
        assert_eq!(layout.with_launchers(&library).arrange(screen).cells, grid.cells);
        assert!(!grid.drag(Weather, 0., -48., false));
    }

    #[test]
    fn displayed_labels_and_enlarged_icons_still_block_overlap() {
        let mut layout = empty_free_layout();
        layout.arrangement.names = true;
        layout.arrangement.assign(App1, 1);
        layout.arrangement.assign(App2, 2);
        let mut grid = layout.arrange(display(3880, 2160, 1.5));
        grid.put(App1, Cell { x: 0., y: 0., w: 88., h: 88. });
        let below = Cell { x: 0., y: 48., w: 88., h: 88. };
        assert!(!grid.fits_visual(App2, below));
        assert!(!grid.fits_visual(App2, Cell { y: 72., ..below }));
        assert!(grid.fits_visual(App2, Cell { y: 88., ..below }));
        grid.put(App1, Cell { x: 0., y: 0., w: 176., h: 176. });
        assert_eq!(grid.shape(App1), Some(Shape::Square));
        assert!(!grid.fits_visual(App2, Cell { x: 136., y: 0., ..below }));
    }

    #[test]
    fn free_drag_snaps_near_a_gap_without_displacing_neighbors() {
        let mut layout = Layout::starter();
        layout.arrangement.custom = true;
        let mut grid = layout.arrange(display(3880, 2160, 1.5));
        let date = grid.cells[Date as usize].unwrap();
        let work = grid.cells[Work as usize].unwrap();
        let dx = date.x - work.x - work.w;
        let dy = date.y - work.y;
        assert!(grid.drag(Work, dx + grid.space.step, dy, false));
        assert_eq!(grid.cells[Date as usize], Some(date));
        let moved = grid.cells[Work as usize].unwrap();
        assert_eq!(moved.x + moved.w, date.x);
        assert!(!grid.drag(Work, work.w, 0., false));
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
                if k.retired() {
                    continue;
                }
                let [l, t, r, b] = grid.get(k).unwrap();
                for &other in &GALLERY[..i] {
                    if other.retired() {
                        continue;
                    }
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
        layout.arrangement.assign(App1, 1);
        layout.order = Some(
            Order::try_from(vec![
                Calendar, Sticker, Date, App1, Task, Countdown, Music, Work, Quote, Monitor,
                Weather, App2, App3, App4, App5, App6, App7, App8, App9, App10, App11, App12,
                App13, App14, App15, App16,
            ])
            .unwrap(),
        );
        layout.arrangement.anchor(App1, Corner::TopRight);
        for &k in &CARDS[..LEGACY_CARDS_LEN] {
            layout.arrangement.anchor(k, Corner::TopRight);
            layout.set(
                k,
                ClockConfig {
                    enabled: true,
                    size: if matches!(k, Date | Music) { 0 } else { 1 },
                    ..Default::default()
                },
            );
        }
        let grid = layout.arrange(display(3880, 2160, 1.5));
        let bounds = |k| grid.get(k).unwrap();
        let [l, t, r, b] = bounds(Sticker);
        let s1 = (72. * 1.5 * WIDGET_SCALE).round();
        let s2 = (159. * 1.5 * WIDGET_SCALE).round();
        assert_eq!([r - l, b - t], [s1, s2]);
        for k in [Date, App1] {
            let [a, y, c, d] = bounds(k);
            assert_eq!([c - a, d - y], [s1, s1]);
            assert_eq!(grid.shape(k), Some(Shape::Small));
        }
        for k in [Task, Countdown, Music] {
            let [a, y, c, d] = bounds(k);
            assert_eq!([c - a, d - y], [s2, s1]);
        }
        assert_eq!(bounds(Date)[1], t);
        assert!((bounds(App1)[3] - b).abs() <= 1.);
        assert!((bounds(Date)[2] + (15. * 1.5 * WIDGET_SCALE) - l).abs() <= 1.);
    }

    #[test]
    fn drag_inserts_instead_of_swapping_and_can_cross_corners() {
        let mut layout = Layout::starter();
        let screen = display(3880, 2160, 1.5);
        layout.order = Some(
            Order::try_from(vec![
                Date, Work, Monitor, Quote, Music, Sticker, Weather, Task, Countdown, Calendar,
            ])
            .unwrap(),
        );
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
    fn all_card_sizes_share_tracks_and_keep_their_shape() {
        for step in [8., 16., 24.] {
            let space = Space::new(display(3880, 2160, 1.5), step);
            for k in GALLERY {
                for size in 0..=2 {
                    for width in [0., 125., 200., 400., 4000.] {
                        let cell = space.snap(
                            k,
                            (k != Clock).then(|| Shape::from_span(k.span(size))),
                            [0., 0., width],
                        );
                        if k == Clock {
                            let [w, h] = cell.size();
                            let [a, b] = k.artwork();
                            assert!((w * b / a - h).abs() < 0.01);
                        } else {
                            let [a, b] = k.span(size);
                            assert_eq!(cell.w * b as f32, cell.h * a as f32);
                            assert_eq!(cell.w % step, 0.);
                            assert_eq!(cell.h % step, 0.);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn fixed_blank_drop_can_extend_the_right_group_sideways() {
        let mut layout = Layout::starter();
        let display = display(3880, 2160, 1.5);
        for &k in &CARDS[..LEGACY_CARDS_LEN] {
            layout.arrangement.anchor(k, Corner::TopRight);
            layout.cards[k as usize].enabled = true;
            layout.cards[k as usize].size = u8::from(!matches!(k, Weather | Music | Date));
        }
        layout.arrangement.assign(App1, 1);
        layout.arrangement.anchor(App1, Corner::TopRight);
        layout.order = Some(
            Order::try_from(vec![
                Date, Sticker, App1, Task, Work, Quote, Music, Monitor, Calendar, Countdown,
                Weather, App2, App3, App4, App5, App6, App7, App8, App9, App10, App11, App12,
                App13, App14, App15, App16,
            ])
            .unwrap(),
        );
        layout.cards[Weather as usize].enabled = false;
        let grid = layout.arrange(display);
        let [l, t, _, _] = grid.get(Quote).unwrap();
        layout.drop_fixed(Countdown, Corner::TopRight, [l - 140., t + 70.], display);
        let wider = layout.arrange(display);
        let [a, b, c, d] = wider.get(Countdown).unwrap();
        assert!(c < l && (b - t).abs() < 130.);
        assert_eq!(
            [c - a, d - b],
            [(159. * 1.5 * WIDGET_SCALE).round(), (72. * 1.5 * WIDGET_SCALE).round()]
        );
        assert_eq!(grid.radius, wider.radius);
    }

    #[test]
    fn fixed_center_is_saved_and_clear_of_other_groups() {
        assert_eq!(
            Corner::at([0., 0., 100., 100.], [50., 50.]),
            Some(Corner::Center)
        );
        let mut layout = Layout::starter();
        for kind in [Work, Quote, Monitor] {
            layout.arrangement.anchor(kind, Corner::Center);
        }
        let saved = serde_json::to_vec(&layout).unwrap();
        assert_eq!(serde_json::from_slice::<Layout>(&saved).unwrap(), layout);
        for screen in [
            display(3880, 2160, 1.5),
            display(1280, 720, 1.5),
            display(1080, 1920, 1.25),
        ] {
            let grid = layout.arrange(screen);
            let all: Vec<_> = grid.bounds.iter().flatten().collect();
            for (i, &&[l, t, r, b]) in all.iter().enumerate() {
                for &&[x, y, u, v] in &all[..i] {
                    assert!(l > u || r < x || t > v || b < y);
                }
            }
            let [l, _, _, _] = grid.get(Work).unwrap();
            let [_, _, r, _] = grid.get(Quote).unwrap();
            assert!(
                ((l + r) * 0.5 - grid.space.x - grid.space.w * grid.space.dpi * 0.5).abs() < 2.
            );
        }
    }

    #[test]
    fn selection_moves_as_one_and_cycles_in_visual_order() {
        let screen = display(3880, 2160, 1.5);
        let mut layout = Layout::starter();
        layout.arrangement.custom = true;
        for k in GALLERY {
            let mut c = layout.get(k);
            c.enabled = matches!(k, Work | Quote | Monitor);
            layout.set(k, c);
        }
        let mut grid = layout.arrange(screen);
        for (i, k) in [Work, Quote, Monitor].into_iter().enumerate() {
            grid.put(
                k,
                Cell {
                    x: [0., 160., 480.][i],
                    y: 0.,
                    w: 160.,
                    h: 160.,
                },
            );
        }
        let mut group = Selection::one(Work);
        group.toggle(Quote);
        assert_eq!(grid.cycle(None, false), Some(Work));
        assert_eq!(grid.cycle(Some(Quote), false), Some(Monitor));
        assert_eq!(grid.cycle(Some(Work), true), Some(Monitor));
        assert!(grid.translate(group, 160., 0.));
        let saved = grid.cells;
        assert!(!grid.translate(group, 16., 0.));
        assert_eq!(saved, grid.cells);
        assert!(grid.translate(group, -9999., 32.));
        assert_eq!(grid.cells[Work as usize].unwrap().x, 0.);
        assert_eq!(grid.cells[Quote as usize].unwrap().x, 160.);
        layout.remember(&grid);
        assert_eq!(layout.arrange(screen).cells, grid.cells);
    }
    #[test]
    fn adding_bookmark_preserves_clock_and_app_slots() {
        let mut current = Layout::starter();
        current.arrangement.assign(App1, 7);
        current.arrangement.assign(App16, 9);
        current.arrangement.custom = true;
        current.arrangement.set_shape(App1, Some(Shape::Tall));
        current.arrangement.set_shape(Clock, Some(Shape::Banner));
        current.arrangement.anchor(App16, Corner::BottomLeft);
        current.remember(&current.arrange(display(3880,2160,1.5)));
        let mut old = serde_json::to_value(current).unwrap();
        for key in ["shapes","places","corners"] {
            old["arrangement"][key].as_array_mut().unwrap().drain(18..CARDS.len());
        }
        old["cards"].as_array_mut().unwrap().truncate(18);
        old["order"].as_array_mut().unwrap().retain(|w| !matches!(w.as_str(), Some("Bookmark" | "Clipboard" | "Shelf" | "Scene")));
        let restored:Layout=serde_json::from_value(old).unwrap();
        assert_eq!(restored,current);
        assert_eq!(restored.arrangement.app_id(App16),9);
        assert!(!restored.get(Bookmark).enabled);
    }
    #[test]
    fn old_layout_arrays_extend_and_named_apps_are_collision_free() {
        let mut old = Layout::starter();
        old.arrangement.custom = true;
        let mut doc = serde_json::to_value(old).unwrap();
        doc["order"].as_array_mut().unwrap().truncate(10);
        for key in ["places", "corners"] {
            doc["arrangement"][key].as_array_mut().unwrap().truncate(11);
        }
        doc["arrangement"].as_object_mut().unwrap().remove("large");
        let mut layout: Layout = serde_json::from_value(doc).unwrap();
        assert_eq!(layout, old);
        layout.arrangement.names = true;
        for (i, k) in APPS.into_iter().enumerate() {
            layout.arrangement.assign(k, i as u64 + 1);
        }
        let screen = display(3880, 2160, 1.5);
        for custom in [true, false] {
            layout.arrangement.custom = custom;
            let grid = layout.arrange(screen);
            assert_eq!(grid.editable, custom);
            assert!(grid.caption() > 0.);
            for (i, k) in ALL.into_iter().enumerate() {
                let Some([l, t, r, b]) = grid.get(k) else {
                    continue;
                };
                if k.app() {
                    assert!((r - l - (b - t - grid.caption())).abs() < 1.);
                }
                for &other in &ALL[..i] {
                    if let Some([x, y, u, v]) = grid.get(other) {
                        assert!(l > u || r < x || t > v || b < y);
                    }
                }
            }
            layout.remember(&grid);
            assert_eq!(layout.arrange(screen).bounds, grid.bounds);
        }
    }
    #[test]
    fn shell_icon_size_changes_only_the_glyph_and_preserves_the_grid() {
        let mut layout = Layout::starter();
        for k in GALLERY {
            layout.set(
                k,
                ClockConfig {
                    enabled: k == Date,
                    size: 0,
                    ..Default::default()
                },
            );
        }
        layout.arrangement.assign(App1, 1);
        for custom in [false, true] {
            layout.arrangement.custom = custom;
            for names in [false, true] {
                layout.arrangement.names = names;
                for density in 0..=2 {
                    layout.arrangement.density = density;
                    for dpi in [1., 1.25, 1.5, 1.75, 2.] {
                        let mut screen = display(3880, 2160, dpi);
                        let mut saved = layout;
                        for icon in [32, 48, 24, 64, 32] {
                            screen.3 = icon;
                            let grid = saved.arrange(screen);
                            let date = grid.get(Date).unwrap();
                            let side = date[2] - date[0];
                            assert_eq!(
                                grid.bounds,
                                layout.arrange(display(3880, 2160, dpi)).bounds
                            );
                            for k in [Date, App1] {
                                let [l, t, r, b] = grid.get(k).unwrap();
                                assert_eq!([r - l, b - t - grid.caption()], [side; 2]);
                                assert_eq!(grid.shape(k), Some(Shape::Small));
                                if k == App1 {
                                    let area = [l, t, r, b - grid.caption()];
                                    let slot = crate::desktop_clock::launcher::icon_slots(
                                        area,
                                        1,
                                        false,
                                        grid.icon_ratio(k, false),
                                    )[0];
                                    let [x, y, u, v] = slot.area;
                                    let expected = (icon as f32 * grid.space.dpi)
                                        .round()
                                        .clamp(side * 0.64, side * 0.68);
                                    assert!(
                                        (u - x - expected).abs() < 0.01
                                            && (v - y - expected).abs() < 0.01
                                    );
                                }
                            }
                            saved.remember(&grid);
                        }
                    }
                }
            }
        }
    }
    fn top_right_desktop() -> Layout {
        let mut layout = Layout::starter();
        layout.clock.enabled = false;
        layout.order = Some(
            Order::try_from(vec![
                Date, Sticker, App6, Task, Work, Quote, Music, Monitor, Calendar, Countdown,
                App1, App2, App3, App4, App5, Weather, App7, App8, App9, App10, App11, App12,
                App13, App14, App15, App16,
            ])
            .unwrap(),
        );
        for &k in &CARDS[..LEGACY_CARDS_LEN] {
            layout.set(
                k,
                ClockConfig {
                    enabled: k != Weather,
                    size: if matches!(k, Date | Music) { 0 } else { 1 },
                    ..Default::default()
                },
            );
            layout.arrangement.anchor(k, Corner::TopRight);
        }
        for (i, k) in APPS.into_iter().take(6).enumerate() {
            layout.arrangement.assign(k, i as u64 + 1);
            layout.arrangement.anchor(k, Corner::TopRight);
        }
        layout
    }

    #[test]
    fn named_app_tiles_and_sticker_fit_common_desktop_resolutions() {
        let mut layout = top_right_desktop();
        layout.arrangement.names = true;
        layout.arrangement.set_shape(App5, Some(Shape::Square));
        for (w, h, dpi, side, long) in [
            (1366, 768, 1., 62., 149.),
            (1920, 1080, 1., 62., 149.),
            (1920, 1080, 1.5, 93., 224.),
            (2560, 1440, 1.25, 78., 186.),
            (3840, 2160, 1., 78., 186.),
            (3840, 2160, 1.5, 93., 224.),
            (3840, 2160, 2., 124., 298.),
        ] {
            let grid = layout.arrange(display(w, h, dpi));
            let side = (side * WIDGET_SCALE).round();
            let long = (long * WIDGET_SCALE).round();
            let mut prior: Vec<[f32; 4]> = Vec::new();
            for k in ALL {
                let Some([l, t, r, b]) = grid.get(k) else {
                    continue;
                };
                let size = [r - l, b - t - grid.caption()];
                let close = |got: [f32; 2], exp: [f32; 2]| {
                    assert!((got[0] - exp[0]).abs() <= 1. && (got[1] - exp[1]).abs() <= 1., "{got:?} vs {exp:?}");
                };
                match k {
                    App1 | App2 | App3 | App4 | Date => close(size, [side, side]),
                    App5 | Weather | Monitor | Calendar => close(size, [long, long]),
                    Sticker => close(size, [side, long]),
                    Task | Music => close(size, [long, side]),
                    _ => {}
                }
                assert!(l >= 40. && t >= 0. && r <= w as f32 && b <= (h - 48) as f32);
                for &[x, y, u, v] in &prior {
                    assert!(r < x || l > u || b < y || t > v);
                }
                prior.push([l, t, r, b]);
            }
            assert_eq!(prior.len(), 15);
        }
    }

    #[test]
    fn captions_align_stacked_tiles_with_spanning_neighbors() {
        let mut layout = top_right_desktop();
        for custom in [false, true] {
            layout.arrangement.custom = custom;
            for density in 0..=2 {
                layout.arrangement.density = density;
                for dpi in [1., 1.25, 1.37, 1.5, 1.75] {
                    let screen = display(3880, 2160, dpi);
                    layout.arrangement.names = false;
                    let plain = layout.arrange(screen);
                    layout.arrangement.names = true;
                    let grid = layout.arrange(screen);
                    assert_eq!(grid.cells, plain.cells);
                    let at = |k| grid.get(k).unwrap();
                    let near = |a: f32, b: f32| {
                        assert!(
                            (a - b).abs() <= 1.,
                            "{a} vs {b}, custom={custom} dpi={dpi} density={density}"
                        )
                    };
                    let pitch = at(Date)[0] - at(Sticker)[0];
                    near(at(Task)[1] - at(Date)[1], pitch);
                    near(at(Task)[3], at(Sticker)[3]);
                    near(at(Monitor)[1], at(Music)[1]);
                    near(at(Countdown)[3], at(Calendar)[3]);
                    near(at(App1)[1] - at(Calendar)[3], at(Quote)[1] - at(Task)[3]);
                    near(at(App1)[0] - at(App2)[0], pitch);
                    near(at(App5)[1] - at(App1)[1], pitch);
                    near(at(Work)[2] - at(Work)[0], at(Date)[2] - at(Sticker)[0]);
                    near(at(Work)[3] - at(Work)[1], at(Sticker)[3] - at(Sticker)[1]);
                    for k in CARDS[..LEGACY_CARDS_LEN]
                        .iter()
                        .copied()
                        .filter(|&k| k != Weather)
                        .chain(APPS.into_iter().take(6))
                    {
                        near(at(k)[1], plain.get(k).unwrap()[1]);
                    }
                }
            }
        }
    }
    #[test]
    fn presets_keep_square_bodies_across_layouts_and_displays() {
        for screen in [
            display(3880, 2160, 1.5),
            display(2600, 1440, 1.25),
            display(3100, 2100, 1.37),
        ] {
            for custom in [false, true] {
                for names in [false, true] {
                    for k in GALLERY.into_iter().chain([APPS[0]]).filter(|k| !k.retired()) {
                        let mut layout = Layout::starter();
                        for card in GALLERY {
                            layout.set(
                                card,
                                ClockConfig {
                                    enabled: card == k,
                                    ..Default::default()
                                },
                            );
                        }
                        if k.app() {
                            layout.arrangement.assign(k, 1);
                        }
                        layout.arrangement.custom = custom;
                        layout.arrangement.names = names;
                        for &shape in Shape::options(k, k.app()) {
                            assert!(layout.apply_shape(k, shape, screen), "{k:?} {shape:?}");
                            let saved = serde_json::to_vec(&layout).unwrap();
                            let restored: Layout = serde_json::from_slice(&saved).unwrap();
                            assert!(restored.valid());
                            let mut grid = restored.arrange(screen);
                            assert_eq!(grid.shape(k), Some(shape), "{k:?} custom {custom}");
                            let check = |grid: &Grid| {
                                let [l, t, r, b] = grid.get(k).unwrap();
                                let [w, h] = shape.span();
                                let body = b - t - grid.caption();
                                assert_eq!(
                                    (r - l).partial_cmp(&body),
                                    Some(w.cmp(&h)),
                                    "{k:?} {shape:?}"
                                );
                                assert_eq!(grid.caption() > 0., names);
                            };
                            check(&grid);
                            if custom {
                                assert!(grid.edit(k, 0., 55., true));
                                layout.remember(&grid);
                                check(&layout.arrange(screen));
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn crowded_fixed_presets_never_overlap() {
        let mut layout = Layout::starter();
        layout.arrangement.names = true;
        for (i, k) in ALL.into_iter().enumerate() {
            if k.app() {
                layout.arrangement.assign(k, i as u64 + 1);
            } else {
                layout.set(
                    k,
                    ClockConfig {
                        enabled: true,
                        ..Default::default()
                    },
                );
            }
            layout.arrangement.set_shape(
                k,
                Some(if k.app() {
                    Shape::Square
                } else if k == Weather {
                    Shape::Panorama
                } else {
                    Shape::Large
                }),
            );
            if i % 4 == 0 {
                layout.arrangement.anchor(k, Corner::Center);
            }
        }
        for screen in [
            display(3880, 2160, 1.5),
            display(1366, 768, 1.),
            display(1080, 1920, 1.25),
        ] {
            let grid = layout.arrange(screen);
            for (i, k) in ALL.into_iter().enumerate() {
                if k.retired() {
                    continue;
                }
                let [l, t, r, b] = grid.get(k).unwrap();
                if k != Weather {
                    assert_eq!(r - l, b - t - grid.caption());
                }
                for &other in &ALL[..i] {
                    if other.retired() {
                        continue;
                    }
                    let [x, y, u, v] = grid.get(other).unwrap();
                    assert!(
                        r <= x || l >= u || b <= y || t >= v,
                        "{k:?} overlaps {other:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn legacy_right_edge_cards_align_and_remain_editable() {
        let screen = display(3880, 2160, 1.5 / WIDGET_SCALE as f64);
        let mut layout = Layout::starter();
        layout.arrangement.custom = true;
        for (k, x, y, width) in [
            (Date, 2416, 0, 86),
            (Countdown, 2224, 0, 182),
            (App1, 2240, 96, 86),
            (Music, 2336, 96, 166),
            (Quote, 2192, 192, 150),
            (Work, 2352, 192, 150),
            (Monitor, 2176, 352, 150),
            (Calendar, 2336, 352, 166),
            (Task, 2192, 560, 182),
            (Sticker, 2416, 528, 86),
        ] {
            if k == App1 {
                layout.arrangement.assign(App1, 1);
            } else {
                layout.set(
                    k,
                    ClockConfig {
                        enabled: true,
                        size: if matches!(k, Date | Music) { 0 } else { 1 },
                        ..Default::default()
                    },
                );
            }
            layout.arrangement.places[k as usize] = Some(Place { x, y, width });
        }
        layout.set(Weather, ClockConfig::default());
        let grid = layout.arrange(screen);
        assert!(grid.editable);
        assert!((grid.radius - CARD_RADIUS * 1.5).abs() < 1e-4);
        let at = |k| grid.get(k).unwrap();
        for (a, b) in [
            (Countdown, Date),
            (Quote, Work),
            (Monitor, Calendar),
            (Task, Sticker),
        ] {
            assert_eq!(at(a)[1], at(b)[1]);
            assert!((at(a)[2] + 15. - at(b)[0]).abs() <= 1.);
            assert_eq!(at(b)[2], at(Date)[2]);
        }
        for &k in CARDS[..LEGACY_CARDS_LEN].iter().filter(|&&k| k != Weather) {
            let [x, y, r, b] = at(k);
            let [w, h] = k.span(layout.get(k).size);
            assert!(((r - x) - (w as f32 * 144. - 15.)).abs() <= 1.);
            assert!(((b - y) - (h as f32 * 144. - 15.)).abs() <= 1.);
        }
        layout.remember(&grid);
        let saved: Layout = serde_json::from_value(serde_json::to_value(layout).unwrap()).unwrap();
        assert_eq!(saved.arrange(screen).cells, grid.cells);
    }

    #[test]
    fn added_standalone_app_defaults_to_small_even_with_stale_place() {
        let mut layout = Layout::starter();
        layout.arrangement.custom = true;
        layout.arrangement.places[App1 as usize] = Some(Place {
            x: 100,
            y: 100,
            width: 182,
        });
        layout.arrangement.large |= 1;
        let entry = crate::desktop_clock::launcher::Entry {
            name: "Demo".into(),
            folder: false,
            items: vec![crate::desktop_clock::launcher::Shortcut {
                app: crate::appearance::App {
                    id: "demo.app".into(),
                    name: "Demo".into(),
                    launch_item: "demo".into(),
                    image_path: None,
                    in_tray: false,
                    background: false,
                },
                icon: String::new(),
            }],
        };
        let slot = crate::desktop_clock::launcher::add(&mut layout, std::slice::from_ref(&entry), None).unwrap();
        assert_eq!(slot, App1);
        assert_eq!(layout.shape(slot), Shape::Small);
        assert!(layout.arrangement.places[slot as usize].is_none());
        let grid = layout.arrange(display(2560, 1440, 1.0));
        assert_eq!(grid.shape(slot), Some(Shape::Small));
    }
}
