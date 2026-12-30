mod tools;
mod widgets;
mod editor;
mod icons;
use icons::{Icons, Mark};
use super::{AppGroup, Area, Hit, Model, Section, State};
use crate::{
    app_runtime::Feature,
    appearance::{App, Season},
    glyphs::Glyph,
    graphics::{Drawing, rgba_color},
    layout::{Hover, Layout},
    lighting::Snapshot,
    popup,
    seasonal,
    shell::Icon,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
};
use windows::{
    Win32::{
        Graphics::{Direct2D::ID2D1Bitmap, DirectWrite::*},
        UI::WindowsAndMessaging::HICON,
    },
    core::Result,
};

type Rect = [f32; 4];
type Color = [u8; 4];
const LEFT: f32 = 192.;
const HEADER: f32 = 44.;
const CONTENT: f32 = 218.;

const fn rgb(n: u32) -> Color {
    [(n >> 16) as u8, (n >> 8) as u8, n as u8, 255]
}

pub struct Frame {
    pub geometry: (i32, i32, f32),
    pub canvas: Drawing,
    pub edit_pos: Cell<Option<Rect>>,
    pub stage: Cell<Option<Rect>>,
    pub widget_stage: Cell<Option<Rect>>,
    pub gallery_stage: Cell<Option<Rect>>,
    pub scroll_limit: Cell<f32>,
    pub pin_scroll: Cell<Option<(f32, f32, f32, f32, usize)>>,
    pub pin_strip: Cell<(f32, usize)>,
    brand: ID2D1Bitmap,
    fonts: [IDWriteTextFormat; 7],
    icons: Icons,
    symbols: [Glyph; 14],
    seasonal_preview: RefCell<seasonal::Preview>,
}

#[derive(Default)]
pub struct Placements {
    pub search: Option<Rect>,
    pub light: Option<Rect>,
    pub missing_icons: Vec<(String, String, Option<String>)>,
}

impl Frame {
    pub fn new(geometry: (i32, i32, f32)) -> Result<Self> {
        let (width, height, scale) = geometry;
        let canvas = Drawing::opaque(width, height)?;
        // The window bitmap can be scaled again after rendering. Avoid baking in RGB subpixels.
        canvas.grayscale_text();
        let icons = Icons::new(&canvas)?;
        let brand = canvas.pudding_bitmap()?;
        let font = |size, weight| popup::font_named(Some("Microsoft YaHei UI"), size, scale, weight);
        let normal = DWRITE_FONT_WEIGHT_NORMAL;
        let medium = DWRITE_FONT_WEIGHT_MEDIUM;
        let bold = DWRITE_FONT_WEIGHT_SEMI_BOLD;
        let fonts = [
            font(12.5, normal)?,
            font(11., normal)?,
            font(12.5, bold)?,
            font(14., bold)?,
            font(18., bold)?,
            font(15., bold)?,
            font(12., medium)?,
        ];
        let symbols = [
            Glyph::new(
                &canvas,
                "M 4,4 H 10 V 10 H 4 Z M 14,4 H 20 V 10 H 14 Z M 4,14 H 10 V 20 H 4 Z M 14,14 H 20 V 20 H 14 Z",
            )?,
            Glyph::new(
                &canvas,
                "M 3,6 A 2,2 0 0 1 5,4 H 19 A 2,2 0 0 1 21,6 V 18 A 2,2 0 0 1 19,20 H 5 A 2,2 0 0 1 3,18 Z M 7,16 H 17",
            )?,
            Glyph::new(
                &canvas,
                "M 9,18 H 15 M 10,21 H 14 M 8,14 C 3,10 6,3 12,3 C 18,3 21,10 16,14 L 15,16 H 9 Z",
            )?,
            Glyph::new(
                &canvas,
                "M 12,4 H 5 Q 4,4 4,5 V 19 Q 4,20 5,20 H 12 M 10,12 H 21 M 17,8 L 21,12 L 17,16",
            )?,
            Glyph::new(&canvas, "M 20,4 V 9 H 15 M 20,9 A 8,8 0 1 0 20,15")?,
            Glyph::from_dock_resource(&canvas, "Start")?,
            Glyph::new(&canvas, "M 0,1 H 10")?,
            Glyph::new(&canvas, "M 1,1 H 10 V 10 H 1 Z")?,
            Glyph::new(&canvas, "M 1,1 L 10,10 M 10,1 L 1,10")?,
            Glyph::new(&canvas, "M 12,3 A 9,9 0 1 0 12,21 A 9,9 0 1 0 12,3 M 12,7 V 12 L 16,14")?,
            Glyph::new(&canvas, "M 3 6 H 8 M 14 6 H 21 M 3 18 H 12 M 18 18 H 21 M 14 6 A 3 3 0 1 1 8 6 A 3 3 0 1 1 14 6 M 18 18 A 3 3 0 1 1 12 18 A 3 3 0 1 1 18 18")?,
            Glyph::new(&canvas,"M 7 3 H 17 L 16 10 L 20 14 V 15 H 4 V 14 L 8 10 Z M 12 15 V 22")?,
            Glyph::new(&canvas,"M 3 3 H 21 V 9 H 3 Z M 3 13 H 10 V 21 H 3 Z M 14 13 H 21 V 21 H 14 Z")?,
            Glyph::new(&canvas,"M 3 8 L 12 3 L 21 8 L 12 13 Z M 3 12 L 12 17 L 21 12 M 3 16 L 12 21 L 21 16")?,
        ];
        Ok(Self {
            geometry,
            canvas,
            edit_pos: Cell::new(None),
            stage: Cell::new(None),
            widget_stage: Cell::new(None),
            gallery_stage: Cell::new(None),
            scroll_limit: Cell::new(0.),
            pin_scroll: Cell::new(None),
            pin_strip: Cell::new((0., 0)),
            brand,
            fonts,
            icons,
            symbols,
            seasonal_preview: RefCell::new(seasonal::Preview::default()),
        })
    }

    pub fn render(
        &mut self,
        state: &State,
        model: &Model<'_>,
        areas: &mut Vec<Area>,
        cache: &mut HashMap<String, Option<Icon>>,
        loading: bool,
        lamp: Option<&Snapshot>,
        light_height: Option<f32>,
    ) -> Result<Placements> {
        let palette = Palette::new(model.light);
        let (width, height, scale) = self.geometry;
        let width = (width as f32) / scale;
        let height = (height as f32) / scale;
        if state.feature != Feature::Dock
            || state.section != Section::Appearance
            || !model.enabled
            || model.settings.preferences.dock_season() == Season::Off
        {
            self.seasonal_preview.get_mut().clear();
        }
        self.canvas.begin(None, rgba_color(palette.bg))?;
        self.stage.set(None);
        self.widget_stage.set(None);
        self.gallery_stage.set(None);
        self.scroll_limit.set(0.);
        areas.clear();
        // Keep a few recently visited rows. Prune only off-screen entries so a
        // large viewport never triggers a cycle of discarding and reloading icons.
        let prune = cache.len() > 64;
        let (mut places, gdi, missing, visible) = {
            let mut p = Paint {
                frame: self,
                scale,
                width,
                height,
                c: palette,
                areas,
                state,
                icons: cache,
                visible: prune.then(HashSet::new),
                gdi: Vec::new(),
                missing: Vec::new(),
                clip: None,
            };
            p.shell(model);
            p.clip([LEFT + 1., HEADER + 1., width - 1., height - 1.]);
            let places = match state.feature {
                Feature::Updates => {
                    p.updates(model.update)?;
                    Placements::default()
                }
                Feature::Home => {
                    p.home(model);
                    Placements::default()
                }
                Feature::Dock => p.dock(model, loading),
                Feature::Widgets if state.picker.is_some()=>p.app_picker(model,loading),
                Feature::Widgets => {
                    p.widgets(model)?;
                    Placements::default()
                }
                Feature::Lighting => p.lighting(lamp, light_height)?,
            };
            p.unclip();
            (places, p.gdi, p.missing, p.visible)
        };
        places.missing_icons = missing;
        self.canvas.finish()?;
        for (icon, [left, top, right, _]) in gdi {
            let px = |number: f32| (number * scale).round() as i32;
            self.canvas.icon(icon, px(left), px(top), px(right - left));
        }
        if let Some(visible) = visible {
            cache.retain(|key, _| visible.contains(key));
        }
        Ok(places)
    }
}

#[derive(Clone, Copy)]
struct Palette {
    bg: Color,
    sidebar: Color,
    surface: Color,
    elevated: Color,
    hover: Color,
    selected: Color,
    border: Color,
    divider: Color,
    text: Color,
    quiet: Color,
    muted: Color,
    accent: Color,
    fill: Color,
    accent_soft: Color,
    danger: Color,
    danger_soft: Color,
    control: Color,
    control_border: Color,
    track: Color,
    thumb: Color,
    light_badge: Color,
    badge: Color,
}

impl Palette {
    fn new(_light: bool) -> Self {
        // Refined neutral charcoal-slate surfaces + Pudding logo caramel-gold accent.
        // Keep selected/soft fills neutral (no muddy brown wash) so gold stays crisp and restrained.
        Self {
            bg: rgb(0x13151c),
            sidebar: rgb(0x0f1117),
            surface: rgb(0x181b24),
            elevated: rgb(0x1f2330),
            hover: rgb(0x262b3a),
            selected: rgb(0x252936),
            border: rgb(0x232836),
            divider: rgb(0x1e222e),
            text: rgb(0xedf0f7),
            quiet: rgb(0x9ca5ba),
            muted: rgb(0x737d94),
            accent: rgb(0xf4b350),
            fill: rgb(0xd98a2b),
            accent_soft: rgb(0x242836),
            danger: rgb(0xf87171),
            danger_soft: rgb(0x331b20),
            control: rgb(0x1c202c),
            control_border: rgb(0x2f3546),
            track: rgb(0x2c3242),
            thumb: rgb(0xffffff),
            light_badge: rgb(0x252936),
            badge: rgb(0x1f2330),
        }
    }
}

pub(crate) fn lighting_surfaces(light: bool) -> (Color, Color) {
    let palette = Palette::new(light);
    (palette.bg, palette.surface)
}

struct Paint<'a> {
    frame: &'a Frame,
    scale: f32,
    width: f32,
    height: f32,
    c: Palette,
    areas: &'a mut Vec<Area>,
    state: &'a State,
    icons: &'a mut HashMap<String, Option<Icon>>,
    visible: Option<HashSet<String>>,
    gdi: Vec<(HICON, Rect)>,
    missing: Vec<(String, String, Option<String>)>,
    clip: Option<Rect>,
}

impl Paint<'_> {
    fn scale(&self, bounds: Rect) -> Rect {
        bounds.map(|v| v * self.scale)
    }
    fn tile(&self, bounds: Rect, radius: f32, color: Color) {
        if bounds[0] < bounds[2] && bounds[1] < bounds[3] {
            self.frame
                .canvas
                .tile(self.scale(bounds), radius * self.scale, rgba_color(color));
        }
    }
    fn box_(&self, [l, t, r, b]: Rect, radius: f32, fill: Color, stroke: Color) {
        self.tile([l, t, r, b], radius, stroke);
        self.tile(
            [l + 1., t + 1., r - 1., b - 1.],
            (radius - 1.).max(0.),
            fill,
        );
    }
    fn text(&self, text: &str, bounds: Rect, font: usize, color: Color) {
        if bounds[0] < bounds[2] && bounds[1] < bounds[3] {
            self.frame.canvas.formatted_text(
                &text.encode_utf16().collect::<Vec<_>>(),
                self.scale(bounds),
                rgba_color(color),
                &self.frame.fonts[font],
            );
        }
    }
    fn center(&self, text: &str, bounds: Rect, font: usize, color: Color) {
        let format = &self.frame.fonts[font];
        unsafe {
            let _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
        }
        self.text(text, bounds, font, color);
        unsafe {
            let _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
        }
    }
    fn clip(&mut self, bounds: Rect) {
        self.clip = Some(bounds);
        self.frame.canvas.clip(self.scale(bounds));
    }
    fn unclip(&mut self) {
        self.frame.canvas.unclip();
        self.clip = None;
    }
    fn card(&self, bounds: Rect) {
        self.box_(bounds, 14., self.c.surface, self.c.border);
    }
    fn page_scroll(&self, bottom: f32) -> f32 {
        let limit = (bottom + 24. - self.height).max(0.);
        self.frame.scroll_limit.set(limit);
        self.state.scroll.min(limit)
    }
    fn active(&self, hit: Hit) -> bool {
        self.state.hover == Some(hit) || self.state.pressed == Some(hit)
    }
    fn hit(&mut self, hit: Hit, mut rect: Rect, enabled: bool) {
        if let Some([l, t, r, b]) = self.clip {
            rect = [
                l.max(rect[0]),
                t.max(rect[1]),
                r.min(rect[2]),
                b.min(rect[3]),
            ];
        }
        if rect[0] < rect[2] && rect[1] < rect[3] {
            self.areas.push(Area { hit, rect, enabled });
        }
    }
    fn focus(&self, hit: Hit, bounds: Rect) {
        if self.state.focus == Some(hit) {
            let [l, t, r, b] = bounds;
            for rect in [
                [l + 2., t, r - 2., t + 1.],
                [l + 2., b - 1., r - 2., b],
                [l, t + 2., l + 1., b - 2.],
                [r - 1., t + 2., r, b - 2.],
            ] {
                self.tile(rect, 0., self.c.accent);
            }
        }
    }
    fn button(&mut self, label: &str, bounds: Rect, hit: Hit, enabled: bool, primary: bool) {
        let destructive = !primary && (label.contains("移除") || label.contains("删除"));
        let hovered = self.active(hit) && enabled;
        let (fill, border, ink) = if !enabled {
            (self.c.control, self.c.border, self.c.muted)
        } else if primary {
            let f = if hovered { rgb(0xf2c272) } else { rgb(0xeab256) };
            (f, f, rgb(0x16130e))
        } else if destructive {
            if hovered {
                (self.c.danger_soft, [248, 113, 113, 110], self.c.danger)
            } else {
                (self.c.control, self.c.control_border, self.c.quiet)
            }
        } else if hovered {
            (self.c.hover, [244, 179, 80, 115], self.c.text)
        } else {
            (self.c.control, self.c.control_border, self.c.text)
        };
        self.box_(bounds, 8., fill, border);
        self.control_label(label, bounds, hit, if primary { 2 } else { 6 }, ink);
        self.focus(hit, bounds);
        self.hit(hit, bounds, enabled);
    }
    fn segment(&mut self, label: &str, bounds: Rect, hit: Hit, selected: bool) {
        if selected {
            self.box_(bounds, 7., self.c.hover, rgb(0x363d52));
        } else if self.active(hit) {
            self.tile(bounds, 7., self.c.elevated);
        }
        self.control_label(
            label,
            bounds,
            hit,
            if selected { 2 } else { 6 },
            if selected { self.c.accent } else { self.c.quiet },
        );
        self.focus(hit, bounds);
        self.hit(hit, bounds, true);
    }
    fn switch(&mut self, x: f32, y: f32, on: bool, hit: Hit, enabled: bool) {
        let bounds = [x, y - 12., x + 42., y + 12.];
        self.box_(
            bounds,
            12.,
            if on && enabled {
                self.c.fill
            } else {
                self.c.track
            },
            if on && enabled {
                self.c.fill
            } else {
                self.c.control_border
            },
        );
        let t = if on { x + 21. } else { x + 3. };
        self.tile(
            [t, y - 9., t + 18., y + 9.],
            9.,
            if enabled { self.c.thumb } else { self.c.muted },
        );
        self.focus(hit, bounds);
        self.hit(hit, [x - 2., y - 15., x + 45., y + 15.], enabled);
    }
    fn glyph(&self, index: usize, x: f32, y: f32, size: f32, color: Color, fill: bool) {
        self.frame.symbols[index].draw(
            &self.frame.canvas,
            [x * self.scale, y * self.scale],
            size * self.scale,
            rgba_color(color),
            if fill { 0. } else { 1.65 * self.scale },
        );
    }
    fn dot(&self, x: f32, y: f32, color: Color) {
        self.tile([x - 3.5, y - 3.5, x + 3.5, y + 3.5], 3.5, color);
    }
    fn icon(&mut self, app: &App, bounds: Rect) {
        let source = self.state.catalog.icon_source(app);
        if let Some(visible) = &mut self.visible {
            visible.insert(source.to_owned());
        }
        if let Some(Some(icon)) = self.icons.get(source) {
            self.gdi.push((icon.0, bounds));
        } else {
            self.tile(bounds, 6., self.c.badge);
            if let Some(ch) = app.name.chars().find(|c| c.is_alphanumeric()) {
                self.center(&ch.to_uppercase().to_string(), bounds, 1, self.c.text);
            }
            if !self.icons.contains_key(source) {
                self.missing.push((
                    source.to_owned(),
                    app.launch_item.clone(),
                    app.image_path.clone(),
                ));
            }
        }
    }

    fn shell(&mut self, model: &Model<'_>) {
        let (w, h) = (self.width, self.height);
        self.tile([0., 0., LEFT, h], 0., self.c.sidebar);
        self.tile([LEFT - 1., 0., LEFT, h], 0., self.c.divider);
        self.tile([LEFT, HEADER - 1., w, HEADER], 0., self.c.divider);
        self.frame
            .canvas
            .bitmap(&self.frame.brand, self.scale([16., 11., 38., 33.]));
        self.text("Pudding", [46., 7., 114., 37.], 3, self.c.text);
        self.box_(
            [118., 13., 178., 31.],
            5.,
            self.c.badge,
            self.c.border,
        );
        self.center(
            concat!("v", env!("CARGO_PKG_VERSION")),
            [118., 13., 178., 31.],
            1,
            self.c.muted,
        );
        let show_lighting = model.settings.preferences.lighting_enabled;
        enum NavRow {
            Group(&'static str),
            Item(Hit, &'static str, &'static str, usize, bool, bool),
        }
        let mut rows = vec![
            NavRow::Group("桌面"),
            NavRow::Item(
                Hit::Navigate(Feature::Home),
                "概览",
                "状态与快捷入口",
                0,
                self.state.feature == Feature::Home,
                false,
            ),
            NavRow::Item(
                Hit::Navigate(Feature::Widgets),
                "桌面组件",
                "排版与组件商店",
                9,
                self.state.feature == Feature::Widgets,
                false,
            ),
        ];
        if show_lighting {
            rows.push(NavRow::Item(
                Hit::Navigate(Feature::Lighting),
                "桌面灯光",
                "屏幕挂灯与氛围灯",
                2,
                self.state.feature == Feature::Lighting,
                false,
            ));
        }
        rows.extend([
            NavRow::Group("Dock"),
            NavRow::Item(
                Hit::Section(Section::Appearance),
                "外观与动效",
                "主题、缩放与风格",
                10,
                self.state.feature == Feature::Dock && self.state.section == Section::Appearance,
                false,
            ),
            NavRow::Item(
                Hit::Section(Section::Pins),
                "固定应用",
                "管理 Dock 常用图标",
                11,
                self.state.feature == Feature::Dock && self.state.section == Section::Pins,
                false,
            ),
            NavRow::Item(
                Hit::Section(Section::General),
                "常规与行为",
                "启动、任务栏与通知",
                1,
                self.state.feature == Feature::Dock && self.state.section == Section::General,
                true,
            ),
            NavRow::Group("效率与系统"),
            NavRow::Item(
                Hit::Section(Section::Modules),
                "搜索与效率",
                "全局搜索、快捷键与监控",
                12,
                self.state.feature == Feature::Dock && self.state.section == Section::Modules,
                false,
            ),
            NavRow::Item(
                Hit::Section(Section::Tools),
                "场景与备份",
                "情景模式与导入导出",
                13,
                self.state.feature == Feature::Dock && self.state.section == Section::Tools,
                false,
            ),
            NavRow::Item(
                Hit::Navigate(Feature::Updates),
                "版本与更新",
                "检查更新与日志",
                4,
                self.state.feature == Feature::Updates,
                matches!(model.update.status, crate::updates::Status::Available(_)),
            ),
        ]);
        let group_h = 22.;
        let row_h = 34.;
        let mut y = 54.;
        for row in rows {
            match row {
                NavRow::Group(title) => {
                    self.text(title, [18., y + 3., LEFT - 14., y + group_h], 1, self.c.muted);
                    y += group_h;
                }
                NavRow::Item(hit, name, _desc, icon_idx, selected, show_dot) => {
                    let item_h = row_h - 3.;
                    let rect = [10., y, LEFT - 10., y + item_h];
                    let mid = y + item_h * 0.5;
                    if selected {
                        self.tile(rect, 8., self.c.elevated);
                        self.tile([10., mid - 7., 12.5, mid + 7.], 1.25, self.c.accent);
                    } else if self.active(hit) {
                        self.tile(rect, 8., self.c.hover);
                    }
                    let icon_ink = if selected { self.c.accent } else { self.c.muted };
                    let title_ink = if selected { self.c.text } else { self.c.quiet };
                    if hit == Hit::Navigate(Feature::Widgets) {
                        self.mark(Mark::Grid, 28., mid, 14., icon_ink);
                    } else {
                        self.glyph(icon_idx, 28., mid, 14., icon_ink, false);
                    }
                    let title_font = if selected { 2 } else { 0 };
                    self.text(name, [46., y, LEFT - 24., y + item_h], title_font, title_ink);
                    if show_dot {
                        self.dot(
                            LEFT - 20.,
                            mid,
                            if model.enabled || hit == Hit::Navigate(Feature::Updates) {
                                self.c.accent
                            } else {
                                self.c.muted
                            },
                        );
                    }
                    self.focus(hit, rect);
                    self.hit(hit, rect, true);
                    y += row_h;
                }
            }
        }
        let exit = [10., h - 44., LEFT - 10., h - 14.];
        if self.active(Hit::Exit) {
            self.tile(exit, 7., self.c.danger_soft);
        }
        let exit_color = if self.active(Hit::Exit) {
            self.c.danger
        } else {
            self.c.quiet
        };
        self.glyph(3, 28., h - 29., 13., exit_color, false);
        self.text("退出 Pudding", [46., h - 43., LEFT - 16., h - 15.], 6, exit_color);
        self.focus(Hit::Exit, exit);
        self.hit(Hit::Exit, exit, true);
        let title = match self.state.feature {
            Feature::Updates => "版本与更新",
            Feature::Home => "概览",
            Feature::Dock => match self.state.section {
                Section::General => "设置 / 常规与行为",
                Section::Appearance => "设置 / 外观与动效",
                Section::Pins => "设置 / 固定应用",
                Section::Modules=>"设置 / 搜索与效率",
                Section::Tools=>"设置 / 场景与备份",
            },
            Feature::Lighting => "设置 / 桌面灯光",
            Feature::Widgets => "桌面组件",
        };
        self.text(title, [CONTENT, 7., w - 154., 42.], 0, self.c.quiet);
        for (i, hit) in [Hit::Minimize, Hit::Maximize, Hit::Close]
            .into_iter()
            .enumerate()
        {
            let x = w - 134. + 42. * i as f32;
            let area = [x, 7., x + 42., 41.];
            let hover = self.active(hit);
            if hover {
                self.tile(
                    area,
                    6.,
                    if hit == Hit::Close {
                        rgb(0xc42b1c)
                    } else {
                        self.c.hover
                    },
                );
            }
            self.frame.symbols[i + 6].draw(
                &self.frame.canvas,
                [(x + 21.) * self.scale, 24. * self.scale],
                9. * self.scale,
                rgba_color(if hover && hit == Hit::Close {
                    rgb(0xffffff)
                } else {
                    self.c.quiet
                }),
                1.2,
            );
            self.focus(hit, area);
            self.hit(hit, area, true);
        }
    }

    fn updates(&mut self, updater: &crate::updates::Updater) -> Result<()> {
        use crate::updates::{Status, VERSION};
        let status = &updater.status;
        let (x, r) = (CONTENT, self.width - 28.);
        let (message, button, enabled) = match status {
            Status::Idle => ("从 Pudding 官网获取新版。".to_owned(), "检查更新", true),
            Status::Checking => ("正在读取官网更新清单…".to_owned(), "正在检查", false),
            Status::Current => ("已是最新版本。".to_owned(), "重新检查", true),
            Status::Available(release) => (format!("发现新版本 v{}，安装后会自动重启。", release.log.version), "下载安装", true),
            Status::Downloading { received, total } => {
                let downloaded_mb = *received as f64 / 1_000_000.;
                let message = match total {
                    Some(bytes) => format!("已下载 {downloaded_mb:.2} / {:.2} MB", *bytes as f64 / 1_000_000.),
                    None => format!("已下载 {downloaded_mb:.2} MB"),
                };
                (message, "正在下载", false)
            }
            Status::Installing => ("下载完成，正在校验并安装更新…".to_owned(), "正在更新", false),
            Status::Failed(reason) => (reason.clone(), "重新检查", true),
        };
        let progress = match status {
            Status::Downloading { received, total: Some(total) } => Some((*received, *total)),
            Status::Installing => Some((1, 1)),
            _ => None,
        };
        let extra = if progress.is_some() { 24. } else { 0. };
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let font = popup::font_named(Some("Microsoft YaHei UI"), 14., self.scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        unsafe {
            font.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
        }
        let mut cards = Vec::new();
        let mut content_bottom = 270. + extra;
        for log in updater.history() {
            let mut rows = Vec::new();
            let mut height = 56.;
            for note in &log.notes {
                let text: Vec<_> = note.encode_utf16().collect();
                let layout = unsafe { factory.CreateTextLayout(&text, &font, (r-x-54.) * self.scale, 4096.)? };
                let mut metrics = DWRITE_TEXT_METRICS::default();
                unsafe { layout.GetMetrics(&mut metrics)? };
                let row_height = metrics.height / self.scale + 10.;
                rows.push((layout, row_height));
                height += row_height;
            }
            cards.push((log, rows, height));
            content_bottom += height + 12.;
        }
        let offset = self.page_scroll(content_bottom);
        let mut y = 70. - offset;
        self.text("版本与更新", [x, y, r, y + 40.], 4, self.c.text);
        y += 54.;
        self.card([x, y, r, y + 84. + extra]);
        self.text(&format!("当前版本  v{VERSION}"), [x+20., y+8., r-150., y+43.], 3, self.c.text);
        self.text(&message, [x+20., y+43., r-135., y+75.], 1, self.c.quiet);
        let action = if matches!(status, Status::Available(_)) { Hit::InstallUpdate } else { Hit::CheckUpdates };
        self.button(button, [r-122., y+25., r-18., y+59.], action, enabled, true);
        if let Some((received, total)) = progress {
            let (left, right) = (x + 20., r - 77.);
            let filled = left + (right - left) * (received as f32 / total as f32);
            self.tile([left, y + 82., right, y + 88.], 3., self.c.control_border);
            self.tile([left, y + 82., filled, y + 88.], 3., self.c.accent);
            let percent = format!("{}%", 100 * received / total);
            self.center(&percent, [right + 6., y + 72., r - 16., y + 98.], 1, self.c.text);
        }
        y += 104. + extra;
        self.text("更新日志", [x, y, r, y+30.], 3, self.c.text);
        y += 42.;
        for (log, rows, height) in cards {
            let bottom = y + height;
            self.card([x, y, r, bottom]);
            self.text(&format!("v{}", log.version), [x+20., y+8., r-140., y+43.], 3, self.c.text);
            self.text(&log.date, [r-112., y+9., r-12., y+42.], 1, self.c.muted);
            y += 44.;
            for (layout, row_height) in rows {
                self.dot(x+23., y+9., self.c.accent);
                self.frame.canvas.text_layout([(x+36.) * self.scale, y * self.scale], &layout, rgba_color(self.c.quiet));
                y += row_height;
            }
            y = bottom + 12.;
        }
        Ok(())
    }

    fn home(&mut self, model: &Model<'_>) {
        let (x, r) = (CONTENT, self.width - 28.);
        let y = 70.;
        let cards_top = y + 56.;
        let status_top = cards_top + 148.;
        let scroll = self.page_scroll(status_top + 108.);
        let y = y - scroll;
        self.text("概览", [x, y, r, y + 40.], 4, self.c.text);
        let top = cards_top - scroll;
        let gap = 14.;
        let col_w = (r - x - gap * 2.) / 3.;
        let widget_count = crate::desktop_clock::layout::Layout::current(&model.settings.preferences).count();
        let cards = [
            (
                "桌面组件",
                if widget_count > 0 { format!("已启用 {widget_count} 个") } else { "未添加".into() },
                "管理组件",
                Hit::Navigate(Feature::Widgets),
                9usize,
                widget_count > 0,
                None,
            ),
            (
                "Dock 栏",
                if model.enabled { "运行中".into() } else { "已关闭".into() },
                "配置 Dock",
                Hit::Navigate(Feature::Dock),
                1usize,
                model.enabled,
                Some(Hit::Dock),
            ),
            (
                "桌面灯光",
                if model.settings.preferences.lighting_enabled { "已启用".into() } else { "已关闭".into() },
                "打开灯光",
                Hit::Navigate(Feature::Lighting),
                2usize,
                model.settings.preferences.lighting_enabled,
                Some(Hit::LightingEnabled),
            ),
        ];
        for (i, (title, badge, btn, nav, icon_idx, on, toggle)) in cards.into_iter().enumerate() {
            let l = x + i as f32 * (col_w + gap);
            let right = l + col_w;
            self.card([l, top, right, top + 132.]);
            self.tile(
                [l + 18., top + 18., l + 52., top + 52.],
                9.,
                if on { self.c.accent_soft } else { self.c.badge },
            );
            if i == 0 {
                self.mark(Mark::Grid, l + 35., top + 35., 17., if on { self.c.accent } else { self.c.quiet });
            } else {
                self.glyph(
                    icon_idx,
                    l + 35.,
                    top + 35.,
                    17.,
                    if on { self.c.accent } else { self.c.quiet },
                    false,
                );
            }
            self.text(title, [l + 62., top + 16., right - 14., top + 40.], 3, self.c.text);
            self.text(
                &badge,
                [l + 62., top + 38., right - 14., top + 56.],
                1,
                if on { self.c.accent } else { self.c.quiet },
            );
            if let Some(t_hit) = toggle {
                self.switch(l + 18., top + 96., on, t_hit, true);
            }
            let btn_l = if toggle.is_some() { right - 96. } else { l + 18. };
            self.button(
                btn,
                [btn_l, top + 80., right - 18., top + 112.],
                nav,
                toggle.is_none() || i != 2 || on,
                false,
            );
        }
        let status = status_top - scroll;
        self.card([x, status, r, status + 103.]);
        self.text(
            "当前状态",
            [x + 20., status + 13., r - 20., status + 37.],
            1,
            self.c.muted,
        );
        let width = (r - x - 40.) / 3.;
        for (i, (name, value)) in [
            (
                "Windows 任务栏",
                if model.taskbar {
                    "已隐藏"
                } else {
                    "正常显示"
                },
            ),
            (
                "登录启动",
                if model.startup {
                    "已开启"
                } else {
                    "未开启"
                },
            ),
            (
                "通知图标",
                if model.settings.preferences.show_notification_bell {
                    "已显示"
                } else {
                    "已隐藏"
                },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let l = x + 20. + i as f32 * width;
            self.text(
                name,
                [l, status + 43., l + width - 7., status + 65.],
                1,
                self.c.quiet,
            );
            self.text(
                value,
                [l, status + 65., l + width - 7., status + 91.],
                2,
                self.c.text,
            );
        }
    }

    fn dock(&mut self, model: &Model<'_>, loading: bool) -> Placements {
        let (x, r) = (CONTENT, self.width - 28.);
        let heading = match self.state.section {
            Section::General => "常规与行为",
            Section::Appearance => "外观与动效",
            Section::Pins => "固定应用",
            Section::Modules=>"搜索与效率",Section::Tools=>"场景与备份",
        };
        self.text(heading, [x, 79., r - 185., 119.], 4, self.c.text);
        if self.state.section == Section::General {
            self.card([r - 166., 79., r, 119.]);
            self.dot(
                r - 151.,
                99.,
                if model.enabled {
                    self.c.accent
                } else {
                    self.c.muted
                },
            );
            self.text(
                if model.enabled {
                    "Dock 已启用"
                } else {
                    "Dock 已关闭"
                },
                [r - 140., 81., r - 56., 116.],
                0,
                self.c.text,
            );
            self.switch(r - 54., 99., model.enabled, Hit::Dock, true);
        }
        if let Some((text, error)) = model.saved {
            self.text(
                text,
                [x + 2., 128., r, 146.],
                1,
                if error { self.c.danger } else { self.c.quiet },
            );
        }
        if matches!(self.state.section,Section::Pins|Section::Appearance) && !model.enabled {
            self.card([x, 152., r, 322.]);
            let middle = (x + r) * 0.5;
            self.box_(
                [middle - 22., 183., middle + 22., 227.],
                11.,
                self.c.elevated,
                self.c.border,
            );
            self.glyph(1, middle, 205., 20., self.c.quiet, false);
            self.center("Dock 当前已关闭", [x, 237., r, 263.], 3, self.c.text);
            self.button(
                "启用 Dock",
                [middle - 54., 271., middle + 54., 304.],
                Hit::Dock,
                true,
                true,
            );
            return Placements::default();
        }
        let top = if self.state.section == Section::Appearance || model.saved.is_some() {
            152.
        } else {
            135.
        };
        self.clip([x, top, r, self.height - 1.]);
        match self.state.section {
            Section::General => self.behavior(x,r,top,model),
            Section::Modules=>self.modules(x,r,top,model),
            Section::Tools=>self.tools(x,r,top,model),
            Section::Appearance => self.appearance(x, r, top, model),
            Section::Pins => {
                let placements = self.pins(x, r, top, model, loading);
                self.unclip();
                return placements;
            }
        }
        self.unclip();
        Placements::default()
    }

    fn appearance(&mut self, x: f32, r: f32, y: f32, model: &Model<'_>) {
        let surface_top = y + 172.;
        let controls_top = surface_top + 84.;
        let wave_top = controls_top + 204.;
        let date_top = wave_top + 184.;
        let scroll = self.page_scroll(date_top + 184.);
        let y = y - scroll;
        let stage = [x, y, r, y + 156.];
        self.frame.stage.set(Some(stage));
        self.card(stage);
        let inner = [x + 1., y + 1., r - 1., y + 155.];
        if let Ok(brush) = self.frame.canvas.gradient(
            y * self.scale,
            (y + 156.) * self.scale,
            &[(0., rgb(0x1a1d25)), (1., rgb(0x121317))],
        ) {
            self.frame
                .canvas
                .fill_gradient(self.scale(inner), 11. * self.scale, &brush);
        }
        self.box_(
            [x + 17., y + 15., x + 85., y + 38.],
            7.,
            rgb(0x22232e),
            rgb(0x333747),
        );
        self.center(
            "实时预览",
            [x + 17., y + 15., x + 85., y + 38.],
            1,
            rgb(0xc8cad4),
        );
        self.text(
            "悬停图标预览放大",
            [x + 95., y + 15., r - 335., y + 38.],
            1,
            rgb(0x9898a4),
        );
        let season = model.settings.preferences.dock_season();
        let effective_season = season.effective();
        let auto_label = match (season, effective_season) {
            (Season::Auto, Season::Spring) => "自动·春",
            (Season::Auto, Season::Summer) => "自动·夏",
            (Season::Auto, Season::Autumn) => "自动·秋",
            (Season::Auto, Season::Winter) => "自动·冬",
            _ => "自动",
        };
        self.text(
            "四季",
            [r - 326., y + 15., r - 295., y + 38.],
            1,
            rgb(0xc8cad4),
        );
        for (index, (choice, label)) in [
            (Season::Auto, auto_label),
            (Season::Off, "关闭"),
            (Season::Spring, "春季"),
            (Season::Summer, "夏季"),
            (Season::Autumn, "秋季"),
            (Season::Winter, "冬季"),
        ]
        .into_iter()
        .enumerate()
        {
            let left = r - 274. + 43. * index as f32;
            let (left, width) = if choice == Season::Auto { (left - 17., 58.) } else { (left, 41.) };
            let bounds = [left, y + 13., left + width, y + 40.];
            let hit = Hit::DockSeason(choice);
            if season == choice {
                self.box_(bounds, 6., rgb(0x204b3f), rgb(0x377661));
            } else if self.active(hit) {
                self.tile(bounds, 6., rgb(0x282c37));
            }
            self.center(label, bounds, 1, rgb(0xd0d3dc));
            self.focus(hit, bounds);
            self.hit(hit, bounds, true);
        }
        let appearance = &model.settings.appearance;
        let available = f64::from(r - x - 40.);
        let capacity = Layout::slot_capacity(appearance, 0.76, available, 0.);
        let pins: Vec<_> = model.settings.pins.iter().take(5.min(capacity.saturating_sub(2))).collect();
        let preview_scale = Layout::drawing_scale(appearance, 0.76, available, 0., pins.len() + 2) as f32;
        let layout = Layout::new(appearance, pins.len() + 2, 0.);
        let dock_width = layout.width as f32 * preview_scale;
        let left = (x + r - dock_width) * 0.5;
        let top = y + 153.
            - (appearance.controls.bottom_gap as f32 * 0.76).max(8.)
            - layout.height as f32 * preview_scale;
        let bounds = [left, top, left + dock_width, top + layout.height as f32 * preview_scale];
        let radius = appearance.corner_radius as f32 * preview_scale;
        self.box_(bounds, radius, rgb(0x1d1e24), rgb(0x464652));
        if season != Season::Off {
            let effects_top = (top - seasonal::BAND_HEIGHT * preview_scale).max(y + 42.);
            let _ = self.frame.seasonal_preview.borrow_mut().draw(
                &self.frame.canvas,
                self.scale([left, effects_top, left + dock_width, top]),
                preview_scale * self.scale,
                effective_season,
            );
        }
        let pointer = f64::from((self.state.preview_x - left) / preview_scale);
        let mut hover = vec![Hover::default(); pins.len() + 2];
        for (i, value) in hover.iter_mut().enumerate() {
            value.advance(layout.target(i, pointer), 1.);
        }
        let mut placements = Vec::new();
        layout.arrange(&hover, &mut placements);
        for (i, area) in placements.iter().enumerate() {
            let l = left + area.left as f32 * preview_scale;
            let t = top + area.top as f32 * preview_scale;
            let size = area.size as f32 * preview_scale;
            let bounds = [l, t, l + size, t + size];
            match i {
                0 => self.glyph(5, l + size * 0.5, t + size * 0.5, size, rgb(0x60a5fa), true),
                1 => self
                    .frame
                    .canvas
                    .bitmap(&self.frame.brand, self.scale(bounds)),
                _ => self.icon(pins[i - 2], bounds),
            }
        }
        let surface = surface_top - scroll;
        self.card([x, surface, r, surface + 68.]);
        self.text(
            "背景样式",
            [x + 20., surface + 11., r - 230., surface + 35.],
            2,
            self.c.text,
        );
        self.text(
            "应用于 Dock 与所有弹窗（朴素模式与桌面组件同色）",
            [x + 20., surface + 36., r - 230., surface + 56.],
            1,
            self.c.quiet,
        );
        let plain = model.settings.preferences.plain_surface;
        self.segment(
            "玻璃模糊",
            [r - 216., surface + 18., r - 122., surface + 50.],
            Hit::PlainSurface(false),
            !plain,
        );
        self.segment(
            "朴素模式",
            [r - 114., surface + 18., r - 20., surface + 50.],
            Hit::PlainSurface(true),
            plain,
        );
        let top = controls_top - scroll;
        self.card([x, top, r, top + 188.]);
        self.text(
            "尺寸与间距",
            [x + 20., top + 9., r - 120., top + 42.],
            2,
            self.c.text,
        );
        self.button(
            "恢复默认",
            [r - 99., top + 10., r - 20., top + 39.],
            Hit::Reset,
            true,
            false,
        );
        let controls = model.settings.appearance.controls;
        let labels = [
            (
                "Dock 大小",
                format!("{:.0}%", controls.dock_scale * 100.),
                controls.dock_scale - 0.5,
            ),
            (
                "悬停放大",
                format!("+{:.0}%", (controls.hover_scale - 1.) * 100.),
                (controls.hover_scale - 1.) / 0.75,
            ),
            (
                "底部间距",
                format!("{:.0} px", controls.bottom_gap),
                controls.bottom_gap / 48.,
            ),
        ];
        for (i, (label, value, position)) in labels.into_iter().enumerate() {
            let t = top + 49. + 46. * i as f32;
            self.tile([x + 19., t, r - 19., t + 1.], 0., self.c.divider);
            self.text(label, [x + 20., t, x + 190., t + 46.], 0, self.c.text);
            let end = r - 95.;
            let start = (end - 240.).max(x + 198.);
            let center = t + 23.;
            let at = start + (end - start) * position.clamp(0., 1.) as f32;
            self.box_(
                [start, center - 4., end, center + 4.],
                4.,
                self.c.track,
                self.c.control_border,
            );
            self.tile([start, center - 3., at, center + 3.], 3., self.c.fill);
            self.tile(
                [at - 7., center - 7., at + 7., center + 7.],
                7.,
                self.c.thumb,
            );
            self.box_(
                [r - 84., t + 8., r - 20., t + 38.],
                6.,
                self.c.elevated,
                self.c.border,
            );
            self.center(&value, [r - 84., t + 8., r - 20., t + 38.], 0, self.c.text);
            let bounds = [start, center - 14., end, center + 14.];
            self.focus(Hit::Slider(i), bounds);
            self.hit(Hit::Slider(i), bounds, true);
        }
        let wave = wave_top - scroll;
        self.card([x, wave, r, wave + 168.]);
        self.text(
            "音乐频谱样式",
            [x + 20., wave + 14., r - 20., wave + 38.],
            2,
            self.c.text,
        );
        let styles = [
            "频谱柱",
            "双层波浪",
            "极光光晕",
            "点阵星光",
            "声波光丝",
            "悬浮音符",
            "光轨流萤",
            "星环脉冲",
        ];
        let active_wave = model.settings.preferences.wave_style.min(7);
        let cols = 4usize;
        let gap = 8.0f32;
        let pill_w = ((r - x - 40. - gap * (cols - 1) as f32) / cols as f32).max(68.);
        for (i, label) in styles.into_iter().enumerate() {
            let row = i / cols;
            let col = i % cols;
            let l = x + 20. + col as f32 * (pill_w + gap);
            let t = wave + 46. + row as f32 * 34.;
            self.segment(
                label,
                [l, t, l + pill_w, t + 28.],
                Hit::WaveStyle(i as u8),
                active_wave == i as u8,
            );
        }
        let color_row = wave + 120.;
        self.tile([x + 19., color_row, r - 19., color_row + 1.], 0., self.c.divider);
        self.text(
            "跟随专辑封面取色",
            [x + 20., color_row, r - 80., color_row + 48.],
            2,
            self.c.text,
        );
        self.switch(
            r - 62.,
            color_row + 24.,
            model.settings.preferences.wave_color_from_cover,
            Hit::WaveColorFromCover,
            true,
        );

        let date_y = date_top - scroll;
        self.card([x, date_y, r, date_y + 184.]);
        let saved_fmt = model.settings.preferences.dock_date_format();
        let active_fmt = self
            .state
            .date_format_draft
            .as_deref()
            .unwrap_or(saved_fmt);
        let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let preview_text = format!(
            "预览：{}",
            crate::appearance::format_dock_date(active_fmt, now)
        );
        self.text(
            "Dock 日期格式",
            [x + 20., date_y + 14., r - 210., date_y + 38.],
            2,
            self.c.text,
        );
        let preview_box = [r - 204., date_y + 13., r - 20., date_y + 38.];
        self.box_(preview_box, 6., self.c.elevated, self.c.border);
        self.center(&preview_text, preview_box, 1, self.c.accent);

        let preset_cols = 3usize;
        let preset_gap = 8.0f32;
        let preset_w =
            ((r - x - 40. - preset_gap * (preset_cols - 1) as f32) / preset_cols as f32).max(90.);
        for (i, &preset) in crate::appearance::DATE_FORMAT_PRESETS.iter().enumerate() {
            let row = i / preset_cols;
            let col = i % preset_cols;
            let l = x + 20. + col as f32 * (preset_w + preset_gap);
            let t = date_y + 48. + row as f32 * 34.;
            let label = crate::appearance::format_dock_date(preset, now);
            self.segment(
                &label,
                [l, t, l + preset_w, t + 28.],
                Hit::DockDatePreset(i),
                active_fmt.trim() == preset
                    || (active_fmt.trim().is_empty()
                        && preset == crate::appearance::DEFAULT_DATE_FORMAT),
            );
        }

        let input_top = date_y + 120.;
        self.text(
            "自定义格式",
            [x + 20., input_top, x + 92., input_top + 32.],
            1,
            self.c.text,
        );
        let input_rect = [x + 96., input_top, r - 104., input_top + 32.];
        let input_hit = Hit::Input(super::Field::DockDateFormat);
        let focused = self.state.input == Some(super::Field::DockDateFormat);
        self.box_(
            input_rect,
            7.,
            self.c.elevated,
            if focused {
                self.c.accent
            } else {
                self.c.control_border
            },
        );
        if !focused {
            self.text(
                active_fmt,
                [
                    input_rect[0] + 10.,
                    input_rect[1],
                    input_rect[2] - 10.,
                    input_rect[3],
                ],
                0,
                self.c.text,
            );
        }
        self.focus(input_hit, input_rect);
        self.hit(input_hit, input_rect, true);
        let dirty = active_fmt.trim() != saved_fmt;
        self.button(
            "应用",
            [r - 94., input_top, r - 20., input_top + 32.],
            Hit::ApplyDateFormat,
            true,
            dirty,
        );
        self.text(
            "占位符：YYYY / YY（年）  MM / M（月）  DD / D（日）  周W / 星期W / EEE（星期）",
            [x + 20., date_y + 156., r - 20., date_y + 178.],
            1,
            self.c.quiet,
        );
    }

    fn pins(&mut self, x: f32, r: f32, y: f32, model: &Model<'_>, loading: bool) -> Placements {
        let bottom = self.height - 22.;
        let all_pinned: Vec<usize> = (0..model.settings.pins.len()).collect();
        let pinned = &all_pinned;
        let selected = self
            .state
            .pinned
            .as_deref()
            .and_then(|id| pinned.iter().position(|&i| model.settings.pins.get(i).is_some_and(|p| p.id == id)));

        // ── Top Card: Visual Horizontal Dock Strip ──
        let inner_w = (r - x - 28.).max(200.);
        let dock_cols = (inner_w / 70.).floor().clamp(4., 9.) as usize;
        let dock_rows = if pinned.is_empty() {
            1
        } else {
            pinned.len().div_ceil(dock_cols).min(2)
        };
        let tile_h = 62.;
        let tile_gap = 6.;
        let dock_h = if pinned.is_empty() {
            94.
        } else {
            46. + dock_rows as f32 * tile_h + (dock_rows - 1) as f32 * tile_gap + 14.
        };
        let dock_bottom = y + dock_h;
        self.frame.pin_strip.set((dock_bottom, dock_cols));
        self.card([x, y, r, dock_bottom]);

        self.text(
            "当前 Dock",
            [x + 16., y + 10., x + 110., y + 40.],
            2,
            self.c.text,
        );
        self.box_(
            [x + 92., y + 14., x + 138., y + 36.],
            8.,
            self.c.badge,
            self.c.border,
        );
        self.center(
            &format!("{} 个", pinned.len()),
            [x + 92., y + 14., x + 138., y + 36.],
            1,
            self.c.quiet,
        );

        if let Some(sel) = selected {
            self.button(
                "左移",
                [r - 208., y + 11., r - 144., y + 38.],
                Hit::Move(-1),
                sel > 0,
                false,
            );
            self.button(
                "右移",
                [r - 138., y + 11., r - 74., y + 38.],
                Hit::Move(1),
                sel + 1 < pinned.len(),
                false,
            );
            self.button(
                "移除",
                [r - 68., y + 11., r - 14., y + 38.],
                Hit::Remove,
                true,
                false,
            );
        } else {
            self.text(
                "点击图标调整顺序 · 悬停点 × 快速移除",
                [x + 150., y + 11., r - 16., y + 39.],
                1,
                self.c.muted,
            );
        }

        if pinned.is_empty() {
            self.center(
                if model.settings.pins.is_empty() { "还没有固定应用，点击下方应用即可添加到 Dock" }
                else if loading { "正在读取应用…" } else { "此分类暂无已固定的应用" },
                [x + 16., y + 46., r - 16., dock_bottom - 10.],
                0,
                self.c.muted,
            );
        } else {
            let tile_w = (inner_w - (dock_cols - 1) as f32 * tile_gap) / dock_cols as f32;
            let max_show = dock_cols * 2;
            let start = self
                .state
                .pinned_offset
                .min(pinned.len().saturating_sub(max_show));
            for (slot, &index) in pinned.iter().skip(start).take(max_show).enumerate() {
                let Some(app) = model.settings.pins.get(index) else { continue };
                let col = slot % dock_cols;
                let row = slot / dock_cols;
                let tl = x + 14. + col as f32 * (tile_w + tile_gap);
                let tt = y + 46. + row as f32 * (tile_h + tile_gap);
                let bounds = [tl, tt, tl + tile_w, tt + tile_h];
                let hit = Hit::Pinned(index);
                let rem_hit = Hit::QuickRemove(index);
                let is_sel = selected == Some(index);
                let is_hover = self.active(hit) || self.active(rem_hit);
                let fill = if is_sel {
                    self.c.selected
                } else if is_hover {
                    self.c.hover
                } else {
                    self.c.elevated
                };
                let border = if is_sel {
                    self.c.accent
                } else if is_hover {
                    self.c.control_border
                } else {
                    self.c.border
                };
                self.box_(bounds, 10., fill, border);
                let icon_x = tl + (tile_w - 28.) * 0.5;
                self.icon(app, [icon_x, tt + 8., icon_x + 28., tt + 36.]);
                if app.in_tray {
                    self.tile([tl + 6., tt + 6., tl + 11., tt + 11.], 2.5, self.c.accent);
                }
                self.center(
                    &app.name,
                    [tl + 4., tt + 38., tl + tile_w - 4., tt + 58.],
                    1,
                    if is_sel || is_hover {
                        self.c.text
                    } else {
                        self.c.quiet
                    },
                );
                self.focus(hit, bounds);
                self.hit(hit, bounds, true);

                if is_hover || is_sel {
                    let close_rect = [tl + tile_w - 20., tt + 3., tl + tile_w - 3., tt + 20.];
                    let close_hover = self.active(rem_hit);
                    self.tile(
                        close_rect,
                        8.5,
                        if close_hover {
                            self.c.danger_soft
                        } else {
                            self.c.badge
                        },
                    );
                    self.mark(
                        Mark::Close, close_rect[0]+8.5, close_rect[1]+8.5, 7.,
                        if close_hover {
                            self.c.danger
                        } else {
                            self.c.quiet
                        },
                    );
                    self.hit(rem_hit, close_rect, true);
                }
            }
        }

        // ── Bottom Card: Search + Compact Filter + 3-Column App Library ──
        let lib_y = dock_bottom + 12.;
        self.card([x, lib_y, r, bottom]);

        let filter_w = 194.;
        let search_right = r - filter_w - 84.;
        let textbox = [x + 14., lib_y + 12., search_right, lib_y + 42.];
        self.box_(textbox, 8., self.c.control, self.c.control_border);
        self.mark(Mark::Search, x + 29., lib_y + 27., 13., self.c.quiet);
        if !self.state.query.is_empty() {
            let rect = [search_right - 24., lib_y + 13., search_right - 2., lib_y + 41.];
            self.mark(Mark::Close, search_right - 13., lib_y + 27., 9.5, self.c.quiet);
            self.hit(Hit::ClearSearch, rect, true);
        }
        let fx = search_right + 8.;
        self.box_([fx, lib_y + 12., fx + filter_w, lib_y + 42.], 8., self.c.elevated, self.c.border);
        for (i, (group, label)) in [(AppGroup::All, "全部"), (AppGroup::Installed, "已装"),
            (AppGroup::System, "系统")].into_iter().enumerate() {
            let l = fx + 3. + i as f32 * 62.5;
            self.segment(label, [l, lib_y + 15., l + 62.5, lib_y + 39.], Hit::AppGroup(group), self.state.group == group);
        }
        let count_rect = [r - 70., lib_y + 15., r - 14., lib_y + 39.];
        self.center(
            &format!("{} 个", self.state.match_indices.len()),
            count_rect,
            1,
            self.c.muted,
        );

        let grid_top = lib_y + 52.;
        let grid_bottom = bottom - 12.;
        let cols = 3usize;
        let card_h = 40.;
        let gap = 7.;
        let visible_rows = (((grid_bottom - grid_top) + gap) / (card_h + gap))
            .floor()
            .max(1.) as usize;
        let total_rows = self.state.match_indices.len().div_ceil(cols);
        self.frame.pin_scroll.set(None);
        let has_scroll = total_rows > visible_rows;
        let grid_right = if has_scroll { r - 22. } else { r - 14. };
        let col_w = ((grid_right - (x + 14.) - (cols - 1) as f32 * gap) / cols as f32).max(120.);

        if self.state.match_indices.is_empty() {
            let message = if loading {
                "正在读取应用…"
            } else if self.state.query.trim().is_empty() {
                "没有可添加的应用"
            } else {
                "没有匹配的应用"
            };
            self.center(
                message,
                [x + 16., grid_top, r - 16., grid_bottom],
                0,
                self.c.muted,
            );
        } else {
            let max_row_start = total_rows.saturating_sub(visible_rows);
            let start_row = (self.state.available_offset / cols).min(max_row_start);
            let start_idx = start_row * cols;
            for (slot, &index) in self
                .state
                .match_indices
                .iter()
                .skip(start_idx)
                .take(visible_rows * cols)
                .enumerate()
            {
                let col = slot % cols;
                let row = slot / cols;
                let cl = x + 14. + col as f32 * (col_w + gap);
                let ct = grid_top + row as f32 * (card_h + gap);
                let bounds = [cl, ct, cl + col_w, ct + card_h];
                let app = &self.state.catalog.apps[index];
                let is_pinned = model.settings.pins.iter().any(|p| crate::shell::identity::same_app_pin(p, app));
                let hit = Hit::Available(index);
                let is_hover = self.active(hit);
                let fill = if is_hover {
                    self.c.hover
                } else if is_pinned {
                    self.c.accent_soft
                } else {
                    self.c.elevated
                };
                let border = if is_pinned {
                    self.c.control_border
                } else if is_hover {
                    self.c.control_border
                } else {
                    self.c.border
                };
                self.box_(bounds, 8., fill, border);
                self.icon(app, [cl + 9., ct + 9., cl + 31., ct + 31.]);
                self.text(
                    &app.name,
                    [cl + 38., ct, cl + col_w - 30., ct + card_h],
                    0,
                    self.c.text,
                );
                let pill = [cl + col_w - 26., ct + 11., cl + col_w - 8., ct + 29.];
                if is_pinned {
                    self.tile(pill, 9., [244, 179, 80, 32]);
                    self.mark(Mark::Check, pill[0] + 9., pill[1] + 9., 9.5, self.c.accent);
                } else {
                    self.tile(
                        pill,
                        9.,
                        if is_hover {
                            self.c.selected
                        } else {
                            self.c.badge
                        },
                    );
                    self.mark(
                        Mark::Plus, pill[0] + 9., pill[1] + 9., 9.,
                        if is_hover { self.c.text } else { self.c.quiet },
                    );
                }
                self.focus(hit, bounds);
                self.hit(hit, bounds, true);
            }

            if has_scroll {
                let track_top = grid_top + 2.;
                let track_h = (grid_bottom - grid_top - 4.).max(24.);
                let thumb_h = (track_h * visible_rows as f32 / total_rows as f32).max(26.);
                let travel = (track_h - thumb_h).max(1.);
                let progress = start_row as f32 / max_row_start.max(1) as f32;
                let thumb_y = track_top + travel * progress;
                let dragging = self.state.pin_scroll_drag.is_some();
                let hover = self.active(Hit::PinScroll);
                let (left_x, right_x, radius, thumb_color) = if dragging {
                    (r - 13., r - 7., 3., self.c.accent)
                } else if hover {
                    (r - 13., r - 7., 3., self.c.quiet)
                } else {
                    (r - 12., r - 8., 2., self.c.control_border)
                };
                self.tile([left_x, thumb_y, right_x, thumb_y + thumb_h], radius, thumb_color);
                self.hit(Hit::PinScroll, [r - 18., grid_top, r - 2., grid_bottom], true);
                self.frame
                    .pin_scroll
                    .set(Some((track_top, thumb_y, thumb_h, travel, max_row_start)));
            }
        }

        Placements {
            search: Some([x + 44., lib_y + 20., search_right - 28., lib_y + 40.]),
            light: None,
            missing_icons: Vec::new(),
        }
    }

    fn lighting(
        &mut self,
        lamp: Option<&Snapshot>,
        preferred_height: Option<f32>,
    ) -> Result<Placements> {
        let (x, r) = (CONTENT, self.width - 28.);
        self.text("灯光", [x, 72., r - 95., 112.], 4, self.c.text);
        self.button(
            "刷新状态",
            [r - 80., 76., r, 108.],
            Hit::RefreshLight,
            true,
            false,
        );
        let split = r - 314.;
        let top = 128.;
        let placements = Placements {
            light: Some([x, top, r, self.height - 24.]),
            search: None,
            missing_icons: Vec::new(),
        };
        if lamp.is_none() {
            return Ok(placements);
        }
        let bottom = (top + preferred_height.unwrap_or(290.) + 88.).min(self.height - 24.);
        self.card([x, top, split, bottom]);
        self.card([split + 14., top, r, top + 422.]);
        let l = split + 34.;
        let rr = r - 20.;
        self.text(
            "实时预览",
            [l, top + 12., rr - 90., top + 46.],
            1,
            self.c.muted,
        );
        let packed = lamp
            .filter(|snapshot| snapshot.number("current-color-mode") == Some(1))
            .and_then(|snapshot| snapshot.number("color"));
        let temperature = lamp.and_then(|snapshot| snapshot.number("color-temperature"));
        let color = packed
            .map(rgb)
            .or_else(|| temperature.map(kelvin))
            .unwrap_or(rgb(0xffe2b3));
        let on = lamp.and_then(Snapshot::power) == Some(true);
        let state = match lamp.and_then(Snapshot::power) {
            Some(true) => "已开启",
            Some(false) => "已关闭",
            None if lamp.is_some() => "离线",
            None => "未连接",
        };
        let chip = [rr - 62., top + 17., rr, top + 38.];
        self.tile(
            chip,
            9.,
            if on {
                self.c.accent_soft
            } else {
                rgb(0x25252c)
            },
        );
        self.dot(
            chip[0] + 12.,
            top + 27.5,
            if on { self.c.accent } else { self.c.muted },
        );
        self.center(
            state,
            [chip[0] + 9., chip[1], chip[2], chip[3]],
            1,
            if on { self.c.accent } else { self.c.muted },
        );
        let stage = [l, top + 50., rr, top + 274.];
        self.box_(stage, 12., rgb(0x0f1014), self.c.divider);
        let center = [(l + rr) * 0.5, top + 154.];
        self.frame
            .canvas
            .clip(self.scale([l + 2., top + 52., rr - 2., top + 272.]));
        let alpha = |a| [color[0], color[1], color[2], a];
        let point = [center[0] * self.scale, center[1] * self.scale];
        let radius = |n: f32| n * self.scale;
        self.frame.canvas.radial(
            point,
            [radius(125.), radius(125.)],
            [0., 0.],
            &[
                (0., alpha(if on { 176 } else { 14 })),
                (0.45, alpha(if on { 66 } else { 7 })),
                (1., alpha(0)),
            ],
        )?;
        self.frame.canvas.radial(
            point,
            [radius(64.), radius(64.)],
            [0., 0.],
            &[
                (0., [255, 255, 255, 0]),
                (0.975, [255, 255, 255, 0]),
                (0.99, [255, 255, 255, 24]),
                (1., [255, 255, 255, 0]),
            ],
        )?;
        self.frame.canvas.radial(
            point,
            [radius(51.), radius(51.)],
            [-radius(13.), -radius(14.)],
            &[
                (
                    0.,
                    if on {
                        color.map(|value| {
                            (f32::from(value) + (255. - f32::from(value)) * 0.45) as u8
                        })
                    } else {
                        rgb(0x3f424c)
                    },
                ),
                (0.52, if on { color } else { rgb(0x262830) }),
                (
                    1.,
                    if on {
                        [
                            (u16::from(color[0]) * 42 / 100) as u8,
                            (u16::from(color[1]) * 42 / 100) as u8,
                            (u16::from(color[2]) * 42 / 100) as u8,
                            255,
                        ]
                    } else {
                        rgb(0x16171c)
                    },
                ),
            ],
        )?;
        self.frame.canvas.radial(
            [point[0], point[1] - radius(25.)],
            [radius(29.), radius(17.)],
            [0., -radius(8.)],
            &[(0., [255, 255, 255, 65]), (1., [255, 255, 255, 0])],
        )?;
        self.frame.canvas.unclip();
        let orb = if on {
            format!(
                "{}%",
                lamp.and_then(|lamp| lamp.number("brightness")).unwrap_or(0)
            )
        } else {
            "OFF".to_string()
        };
        self.center(
            &orb,
            [l, center[1] - 20., rr, center[1] + 20.],
            5,
            if on { rgb(0xf5f5fa) } else { rgb(0x7e8290) },
        );
        self.text(
            lamp.map_or("等待连接", |lamp| lamp.device.display_name()),
            [l, top + 280., rr, top + 309.],
            3,
            self.c.text,
        );
        let summary = lamp.map_or_else(
            || "连接后显示灯光状态".into(),
            |lamp| {
                if lamp.power().is_some() {
                    format!("型号 {} · {}", lamp.device.model, lamp.connection_label())
                } else {
                    "暂时无法读取状态".into()
                }
            },
        );
        self.text(&summary, [l, top + 309., rr, top + 335.], 0, self.c.quiet);
        let halfway = (l + rr) * 0.5;
        for (label, value, left, right) in [
            (
                "当前亮度",
                lamp.and_then(|lamp| lamp.number("brightness"))
                    .map(|n| format!("{n}%")),
                l,
                halfway - 5.,
            ),
            (
                if lamp.is_some_and(|s| s.writable("color").is_none()) {
                    "色温"
                } else {
                    "色彩 / 色温"
                },
                packed
                    .map(|n| format!("#{n:06X}"))
                    .or_else(|| temperature.map(|n| format!("{n} K"))),
                halfway + 5.,
                rr,
            ),
        ] {
            self.box_(
                [left, top + 346., right, top + 401.],
                9.,
                self.c.elevated,
                self.c.border,
            );
            self.text(
                label,
                [left + 12., top + 350., right - 6., top + 373.],
                1,
                self.c.muted,
            );
            let metric_offset = if left > l && lamp.is_some() {
                self.dot(left + 16., top + 385., color);
                14.
            } else {
                0.
            };
            self.text(
                value.as_deref().unwrap_or("—"),
                [
                    left + 12. + metric_offset,
                    top + 373.,
                    right - 6.,
                    top + 396.,
                ],
                2,
                self.c.text,
            );
        }
        Ok(placements)
    }
}

fn kelvin(temperature: u32) -> Color {
    let temperature = (temperature as f64 / 100.).clamp(10., 400.);
    let red = if temperature <= 66. {
        255.
    } else {
        329.698727446 * (temperature - 60.).powf(-0.1332047592)
    };
    let green = if temperature <= 66. {
        99.4708025861 * temperature.ln() - 161.1195681661
    } else {
        288.1221695283 * (temperature - 60.).powf(-0.0755148492)
    };
    let blue = if temperature >= 66. {
        255.
    } else if temperature <= 19. {
        0.
    } else {
        138.5177312231 * (temperature - 10.).ln() - 305.0447927307
    };
    [
        red.clamp(0., 255.) as u8,
        green.clamp(0., 255.) as u8,
        blue.clamp(0., 255.) as u8,
        255,
    ]
}
