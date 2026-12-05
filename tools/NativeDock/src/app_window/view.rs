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
    collections::HashMap,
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
const LEFT: f32 = 216.;
const HEADER: f32 = 48.;
const CONTENT: f32 = 244.;

const fn rgb(n: u32) -> Color {
    [(n >> 16) as u8, (n >> 8) as u8, n as u8, 255]
}

pub struct Frame {
    pub geometry: (i32, i32, f32),
    pub canvas: Drawing,
    pub edit_pos: Cell<Option<Rect>>,
    pub stage: Cell<Option<Rect>>,
    pub pin_scroll: Cell<Option<(f32, f32, f32, f32, usize)>>,
    pub pin_strip: Cell<(f32, usize)>,
    brand: ID2D1Bitmap,
    fonts: [IDWriteTextFormat; 7],
    symbols: [Glyph; 10],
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
        let brand = canvas.pudding_bitmap()?;
        let font = |size, weight| popup::font(size, scale, weight);
        let normal = DWRITE_FONT_WEIGHT_NORMAL;
        let medium = DWRITE_FONT_WEIGHT_MEDIUM;
        let bold = DWRITE_FONT_WEIGHT_SEMI_BOLD;
        let description = font(13., normal)?;
        unsafe {
            description.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        }
        let fonts = [
            font(13., normal)?,
            font(11.5, normal)?,
            font(14., medium)?,
            font(16., bold)?,
            font(24., bold)?,
            description,
            font(20., bold)?,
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
        ];
        Ok(Self {
            geometry,
            canvas,
            edit_pos: Cell::new(None),
            stage: Cell::new(None),
            pin_scroll: Cell::new(None),
            pin_strip: Cell::new((0., 0)),
            brand,
            fonts,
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
        areas.clear();
        if cache.len() > 512 {
            cache.clear();
        }
        let (mut places, gdi, missing) = {
            let mut p = Paint {
                frame: self,
                scale,
                width,
                height,
                c: palette,
                areas,
                state,
                icons: cache,
                gdi: Vec::new(),
                missing: Vec::new(),
                clip: None,
            };
            p.shell(model);
            p.clip([LEFT + 1., HEADER + 1., width - 1., height - 1.]);
            let places = match state.feature {
                Feature::Home => {
                    p.home(model);
                    Placements::default()
                }
                Feature::Dock => p.dock(model, loading),
                Feature::Widgets => {
                    p.widgets(model)?;
                    Placements::default()
                }
                Feature::Lighting => p.lighting(lamp, light_height)?,
            };
            p.unclip();
            (places, p.gdi, p.missing)
        };
        places.missing_icons = missing;
        self.canvas.finish()?;
        for (icon, [left, top, right, _]) in gdi {
            let px = |number: f32| (number * scale).round() as i32;
            self.canvas.icon(icon, px(left), px(top), px(right - left));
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
    fn new(light: bool) -> Self {
        let pick = |dark, day| rgb(if light { day } else { dark });
        Self {
            bg: pick(0x141416, 0xf5f6f8),
            sidebar: pick(0x18181b, 0xeceef2),
            surface: pick(0x1e1e22, 0xffffff),
            elevated: pick(0x25252b, 0xf0f2f6),
            hover: pick(0x2c2c34, 0xe6e9f0),
            selected: pick(0x32323c, 0xdde2ec),
            border: pick(0x2b2b33, 0xe0e4ec),
            divider: pick(0x26262d, 0xe6e9f0),
            text: pick(0xf4f4f6, 0x181a1f),
            quiet: pick(0x9898a4, 0x525866),
            muted: pick(0x6d6d79, 0x7b8294),
            accent: pick(0x34d399, 0x059669),
            fill: pick(0x10b981, 0x059669),
            accent_soft: pick(0x133329, 0xdcfce7),
            danger: pick(0xf87171, 0xdc2626),
            danger_soft: pick(0x351c20, 0xfee2e2),
            control: pick(0x27272e, 0xffffff),
            control_border: pick(0x363640, 0xd5dae4),
            track: pick(0x35353f, 0xd5dae4),
            thumb: pick(0xd4d4dc, 0xffffff),
            light_badge: pick(0x2e261a, 0xfef3c7),
            badge: pick(0x23232b, 0xe4e8f0),
        }
    }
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
        self.box_(bounds, 12., self.c.surface, self.c.border);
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
        let fill = if primary && enabled {
            self.c.fill
        } else if self.active(hit) && enabled {
            self.c.hover
        } else {
            self.c.control
        };
        self.box_(
            bounds,
            7.,
            fill,
            if primary && enabled {
                self.c.fill
            } else {
                self.c.control_border
            },
        );
        self.center(
            label,
            bounds,
            0,
            if !enabled {
                self.c.muted
            } else if primary {
                rgb(0xffffff)
            } else {
                self.c.text
            },
        );
        self.focus(hit, bounds);
        self.hit(hit, bounds, enabled);
    }
    fn segment(&mut self, label: &str, bounds: Rect, hit: Hit, selected: bool) {
        if selected {
            self.box_(bounds, 6., self.c.selected, self.c.control_border);
        } else if self.active(hit) {
            self.tile(bounds, 6., self.c.hover);
        }
        self.center(
            label,
            bounds,
            0,
            if selected { self.c.text } else { self.c.quiet },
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
            if fill { 0. } else { 1.7 },
        );
    }
    fn dot(&self, x: f32, y: f32, color: Color) {
        self.tile([x - 3.5, y - 3.5, x + 3.5, y + 3.5], 3.5, color);
    }
    fn icon(&mut self, app: &App, bounds: Rect) {
        let source = self.state.catalog.icon_source(app);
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
            .bitmap(&self.frame.brand, self.scale([18., 12., 42., 36.]));
        self.text("Pudding", [52., 8., 122., 40.], 3, self.c.text);
        self.box_(
            [123., 15., 183., 33.],
            5.,
            self.c.badge,
            self.c.control_border,
        );
        self.center(
            concat!("v", env!("CARGO_PKG_VERSION")),
            [123., 15., 183., 33.],
            1,
            self.c.muted,
        );
        self.text("工作区", [24., 62., 180., 83.], 1, self.c.muted);
        let nav_items: [(Hit, &str, usize, bool, bool); 6] = [
            (
                Hit::Navigate(Feature::Home),
                "概览",
                0,
                self.state.feature == Feature::Home,
                false,
            ),
            (
                Hit::Section(Section::General),
                "常规与行为",
                1,
                self.state.feature == Feature::Dock && self.state.section == Section::General,
                true,
            ),
            (
                Hit::Section(Section::Appearance),
                "外观与动效",
                1,
                self.state.feature == Feature::Dock && self.state.section == Section::Appearance,
                false,
            ),
            (
                Hit::Section(Section::Pins),
                "固定应用",
                1,
                self.state.feature == Feature::Dock && self.state.section == Section::Pins,
                false,
            ),
            (
                Hit::Navigate(Feature::Widgets),
                "桌面组件",
                9,
                self.state.feature == Feature::Widgets,
                false,
            ),
            (
                Hit::Navigate(Feature::Lighting),
                "桌面灯光",
                2,
                self.state.feature == Feature::Lighting,
                false,
            ),
        ];
        for (i, (hit, name, icon_idx, selected, show_dot)) in nav_items.into_iter().enumerate() {
            if hit == Hit::Navigate(Feature::Lighting) && !model.settings.preferences.lighting_enabled
            {
                continue;
            }
            let y = 88. + 42. * i as f32;
            if selected {
                self.box_(
                    [12., y, 204., y + 38.],
                    8.,
                    self.c.elevated,
                    self.c.control_border,
                );
                self.tile([12., y + 11., 15., y + 27.], 1.5, self.c.accent);
            } else if self.active(hit) {
                self.tile([12., y, 204., y + 38.], 8., self.c.hover);
            }
            let shade = if selected { self.c.text } else { self.c.quiet };
            self.glyph(icon_idx, 32., y + 19., 15., shade, false);
            self.text(name, [50., y, 184., y + 38.], 0, shade);
            if show_dot {
                self.dot(
                    184.,
                    y + 19.,
                    if model.enabled {
                        self.c.accent
                    } else {
                        self.c.muted
                    },
                );
            }
            self.focus(hit, [12., y, 204., y + 38.]);
            self.hit(hit, [12., y, 204., y + 38.], true);
        }
        self.tile([18., h - 107., 198., h - 106.], 0., self.c.divider);
        self.text(
            "关闭窗口后，Pudding 会在托盘继续运行。",
            [22., h - 99., 196., h - 55.],
            5,
            self.c.muted,
        );
        let exit = [12., h - 49., 142., h - 16.];
        if self.active(Hit::Exit) {
            self.tile(exit, 6., self.c.danger_soft);
        }
        let exit_color = if self.active(Hit::Exit) {
            self.c.danger
        } else {
            self.c.quiet
        };
        self.glyph(3, 32., h - 33., 12., exit_color, false);
        self.text("退出 Pudding", [45., h - 48., 142., h - 17.], 0, exit_color);
        self.focus(Hit::Exit, exit);
        self.hit(Hit::Exit, exit, true);
        let title = match self.state.feature {
            Feature::Home => "概览",
            Feature::Dock => match self.state.section {
                Section::General => "设置 / 常规与行为",
                Section::Appearance => "设置 / 外观与动效",
                Section::Pins => "设置 / 固定应用",
            },
            Feature::Lighting => "设置 / 桌面灯光",
            Feature::Widgets => "桌面组件",
        };
        self.text(title, [CONTENT, 7., w - 154., 42.], 1, self.c.muted);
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

    fn heading(&self, title: &str, description: &str, x: f32, y: f32, r: f32) {
        self.text(title, [x, y, r, y + 32.], 4, self.c.text);
        self.text(description, [x, y + 36., r, y + 57.], 0, self.c.quiet);
    }

    fn widgets(&mut self, model: &Model<'_>) -> Result<()> {
        use crate::desktop_clock;
        let config = model.settings.preferences.desktop_clock;
        let x = CONTENT;
        let right = self.width - 28.;
        self.text("桌面时钟", [x, 72., right - 66., 112.], 4, self.c.text);
        self.switch(right - 44., 92., config.enabled, Hit::ClockEnabled, true);
        self.text("拖动预览中的时钟，调整它在主屏桌面的位置。", [x, 119., right, 149.], 0, self.c.quiet);

        let (work, _, dpi) = crate::appearance_preview::display_info();
        let w = ((work.right - work.left) as f32 / dpi as f32).max(1.);
        let h = ((work.bottom - work.top) as f32 / dpi as f32).max(1.);
        let scale = ((right-x)/w).min(240./h);
        let left = (x+right-w*scale)*0.5;
        let top = 166.;
        let stage = [left, top, left+w*scale, top+h*scale];
        self.box_(stage, 9., rgb(0x293432), self.c.control_border);
        self.focus(Hit::ClockPosition, stage);
        let unit = config.unit()*scale;
        let cw = desktop_clock::WIDTH*unit;
        let ch = desktop_clock::HEIGHT*unit;
        let (px,py) = self.state.clock_position.unwrap_or((config.x,config.y));
        let time = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        desktop_clock::draw(&self.frame.canvas,
            (left+(w*scale-cw)*f32::from(px.min(1000))/1000.)*self.scale,
            (top+(h*scale-ch)*f32::from(py.min(1000))/1000.)*self.scale,
            unit*self.scale, config.style, time)?;
        self.hit(Hit::ClockPosition, [left+cw/2., top+ch/2., stage[2]-cw/2., stage[3]-ch/2.], true);

        let style_row = stage[3] + 24.;
        self.text("时钟风格", [x, style_row, right - 180., style_row + 34.], 2, self.c.text);
        for (i, label) in ["极简", "玻璃", "点阵"].into_iter().enumerate() {
            let l = right - 162. + 54. * i as f32;
            self.segment(
                label,
                [l, style_row, l + 50., style_row + 34.],
                Hit::ClockStyle(i as u8),
                config.style.min(2) == i as u8,
            );
        }

        let row = style_row + 46.;
        self.text("时钟大小", [x,row,right-180.,row+34.], 2, self.c.text);
        for (i,label) in ["小","中","大"].into_iter().enumerate() {
            let l = right-162.+54.*i as f32;
            self.segment(label, [l,row,l+50.,row+34.], Hit::ClockSize(i as u8), config.size.min(2)==i as u8);
        }
        Ok(())
    }

    fn home(&mut self, model: &Model<'_>) {
        let (x, r) = (CONTENT, self.width - 28.);
        let y = 70. - self.state.scroll;
        self.heading("概览", "管理 Dock、桌面组件与智能灯光。", x, y, r);
        let top = y + 79.;
        let middle = (x + r) * 0.5;
        for (i, (l, right, title, desc, feature)) in [
            (
                x,
                middle - 8.,
                "Dock",
                "自定义底部停靠栏的图标尺寸、悬停放大、固定应用以及 Windows 任务栏行为。",
                Feature::Dock,
            ),
            (
                middle + 8.,
                r,
                "米家灯光",
                "连接米家灯具，实时调节颜色、亮度、色温与动态灯效，也可从 Dock 快速设置打开。",
                Feature::Lighting,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let (enabled, toggle) = if i == 0 {
                (model.enabled, Hit::Dock)
            } else {
                (model.settings.preferences.lighting_enabled, Hit::LightingEnabled)
            };
            self.card([l, top, right, top + 187.]);
            self.tile(
                [l + 20., top + 20., l + 56., top + 56.],
                9.,
                if i == 0 {
                    self.c.accent_soft
                } else {
                    self.c.light_badge
                },
            );
            self.glyph(
                i + 1,
                l + 38.,
                top + 38.,
                18.,
                if i == 0 { self.c.accent } else { rgb(0xfbbf24) },
                false,
            );
            self.text(
                title,
                [l + 68., top + 18., right - 107., top + 58.],
                3,
                self.c.text,
            );
            let chip = [right - 109., top + 25., right - 19., top + 51.];
            self.box_(
                chip,
                11.,
                if enabled {
                    self.c.accent_soft
                } else {
                    self.c.badge
                },
                self.c.border,
            );
            self.center(
                if !enabled {
                    "已关闭"
                } else if i == 0 {
                    "运行中"
                } else {
                    "已启用"
                },
                chip,
                1,
                if enabled {
                    self.c.accent
                } else {
                    self.c.quiet
                },
            );
            self.text(
                desc,
                [l + 20., top + 64., right - 20., top + 122.],
                5,
                self.c.quiet,
            );
            self.button(
                if i == 0 {
                    "配置 Dock"
                } else {
                    "打开灯光"
                },
                [right - 106., top + 126., right - 19., top + 158.],
                Hit::Navigate(feature),
                i == 0 || enabled,
                false,
            );
            self.switch(l + 20., top + 142., enabled, toggle, true);
            self.text(
                "启用",
                [l + 72., top + 128., right - 109., top + 156.],
                1,
                self.c.quiet,
            );
        }
        let theme = top + 203.;
        self.card([x, theme, r, theme + 77.]);
        self.text(
            "外观主题",
            [x + 20., theme + 12., r - 260., theme + 40.],
            2,
            self.c.text,
        );
        self.text(
            match model.settings.preferences.theme {
                1 => "固定使用深色黑夜主题",
                2 => "固定使用明亮白天主题",
                _ if model.light => "跟随系统（当前：白天）",
                _ => "跟随系统（当前：黑夜）",
            },
            [x + 20., theme + 39., r - 252., theme + 66.],
            1,
            self.c.quiet,
        );
        self.box_(
            [r - 232., theme + 20., r - 20., theme + 56.],
            9.,
            self.c.elevated,
            self.c.border,
        );
        for (i, label) in ["跟随系统", "黑夜", "白天"].into_iter().enumerate() {
            let l = r - 228. + (i as f32) * 68.;
            self.segment(
                label,
                [l, theme + 24., l + 68., theme + 52.],
                Hit::Theme(i as u8),
                model.settings.preferences.theme == i as u8,
            );
        }
        let status = theme + 93.;
        self.card([x, status, r, status + 125.]);
        self.text(
            "当前状态",
            [x + 20., status + 13., r - 20., status + 37.],
            1,
            self.c.muted,
        );
        let width = (r - x - 40.) / 3.;
        for (i, (name, value, hint)) in [
            (
                "Windows 任务栏",
                if model.taskbar {
                    "已隐藏"
                } else {
                    "正常显示"
                },
                "恢复快捷键 Ctrl + Alt + Shift + F10",
            ),
            (
                "登录启动",
                if model.startup {
                    "已开启"
                } else {
                    "未开启"
                },
                "随 Windows 自动运行",
            ),
            (
                "通知图标",
                if model.settings.preferences.show_notification_bell {
                    "已显示"
                } else {
                    "已隐藏"
                },
                "Dock 栏通知中心入口",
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
            self.text(
                hint,
                [l, status + 91., l + width - 7., status + 114.],
                1,
                self.c.muted,
            );
        }
    }

    fn dock(&mut self, model: &Model<'_>, loading: bool) -> Placements {
        let (x, r) = (CONTENT, self.width - 28.);
        let (heading, subtitle) = match self.state.section {
            Section::General => ("常规与行为", "配置任务栏隐藏、开机自启、主题与通知入口。"),
            Section::Appearance => ("外观与动效", "调整图标尺寸、放大动效、底边距与音乐律动样式。"),
            Section::Pins => ("固定应用", "管理 Dock 常驻应用与后台显示项。"),
        };
        self.heading(heading, subtitle, x, 70., r - 185.);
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
        if let Some((text, error)) = model.saved {
            self.text(
                text,
                [x + 2., 128., r, 146.],
                1,
                if error { self.c.danger } else { self.c.quiet },
            );
        }
        if self.state.section != Section::General && !model.enabled {
            self.card([x, 152., r, 353.]);
            let middle = (x + r) * 0.5;
            self.box_(
                [middle - 22., 183., middle + 22., 227.],
                11.,
                self.c.elevated,
                self.c.border,
            );
            self.glyph(1, middle, 205., 20., self.c.quiet, false);
            self.center("Dock 当前已关闭", [x, 237., r, 263.], 3, self.c.text);
            self.center(
                "启用 Dock 后，即可实时预览外观并管理固定应用。",
                [x, 266., r, 293.],
                0,
                self.c.quiet,
            );
            self.button(
                "启用 Dock",
                [middle - 54., 302., middle + 54., 335.],
                Hit::Dock,
                true,
                true,
            );
            return Placements::default();
        }
        let top = 152. - self.state.scroll;
        match self.state.section {
            Section::General => self.general(x, r, top, model),
            Section::Appearance => self.appearance(x, r, top, model),
            Section::Pins => return self.pins(x, r, top, model, loading),
        }
        Placements::default()
    }

    fn general(&mut self, x: f32, r: f32, y: f32, model: &Model<'_>) {
        self.text("桌面集成", [x + 2., y, r, y + 22.], 1, self.c.muted);
        self.card([x, y + 29., r, y + 161.]);
        self.tile([x + 20., y + 95., r - 20., y + 96.], 0., self.c.divider);
        self.text("系统启动", [x + 2., y + 179., r, y + 201.], 1, self.c.muted);
        self.card([x, y + 208., r, y + 274.]);
        for (offset, title, desc, on, hit, enabled) in [
            (
                29.,
                "隐藏 Windows 任务栏",
                "启用 Dock 时隐藏系统原生任务栏，按 Ctrl + Alt + Shift + F10 可随时恢复",
                model.taskbar,
                Hit::Taskbar,
                model.enabled,
            ),
            (
                96.,
                "显示通知图标",
                "在 Dock 右侧显示通知铃铛与新消息提示点",
                model.settings.preferences.show_notification_bell,
                Hit::Bell,
                true,
            ),
            (
                208.,
                "随 Windows 登录启动",
                "登录系统后自动在后台启动 Pudding 并恢复 Dock",
                model.startup,
                Hit::Startup,
                true,
            ),
        ] {
            let top = y + offset;
            self.text(
                title,
                [x + 20., top + 10., r - 80., top + 35.],
                2,
                self.c.text,
            );
            self.text(
                desc,
                [x + 20., top + 37., r - 80., top + 57.],
                1,
                self.c.quiet,
            );
            self.switch(r - 62., top + 33., on, hit, enabled);
        }
    }

    fn appearance(&mut self, x: f32, r: f32, y: f32, model: &Model<'_>) {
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
        let pins: Vec<_> = model.settings.pins.iter().take(5).collect();
        let layout = Layout::new(
            appearance,
            pins.len() + 2,
            f64::from((r - x - 40.) / 0.76),
            0.,
        );
        let dock_width = layout.width as f32 * 0.76;
        let left = (x + r - dock_width) * 0.5;
        let top = y + 153.
            - (appearance.controls.bottom_gap as f32 * 0.76).max(8.)
            - layout.height as f32 * 0.76;
        let bounds = [left, top, left + dock_width, top + layout.height as f32 * 0.76];
        let radius = appearance.corner_radius as f32 * 0.76;
        self.box_(bounds, radius, rgb(0x1d1e24), rgb(0x464652));
        if season != Season::Off {
            let effects_top = (top - seasonal::BAND_HEIGHT * 0.76).max(y + 42.);
            let _ = self.frame.seasonal_preview.borrow_mut().draw(
                &self.frame.canvas,
                self.scale([left, effects_top, left + dock_width, top]),
                0.76 * self.scale,
                effective_season,
            );
        }
        let pointer = f64::from((self.state.preview_x - left) / 0.76);
        let mut hover = vec![Hover::default(); pins.len() + 2];
        for (i, value) in hover.iter_mut().enumerate() {
            value.advance(layout.target(i, pointer), 1.);
        }
        let mut placements = Vec::new();
        layout.arrange(&hover, &mut placements);
        for (i, area) in placements.iter().enumerate() {
            let l = left + area.left as f32 * 0.76;
            let t = top + area.top as f32 * 0.76;
            let size = area.size as f32 * 0.76;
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
        let top = y + 172.;
        self.card([x, top, r, top + 228.]);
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
                "图标大小",
                "控制 Dock 图标的基础显示尺寸",
                format!("{:.0} px", controls.icon_size),
                (controls.icon_size - 16.) / 32.,
            ),
            (
                "悬停放大",
                "鼠标经过图标时的缩放增强幅度",
                format!("+{:.0}%", (controls.hover_scale - 1.) * 100.),
                (controls.hover_scale - 1.) / 0.75,
            ),
            (
                "底部间距",
                "Dock 距离屏幕可用区域底边的像素",
                format!("{:.0} px", controls.bottom_gap),
                controls.bottom_gap / 48.,
            ),
        ];
        for (i, (label, desc, value, position)) in labels.into_iter().enumerate() {
            let t = top + 61. + 58. * i as f32;
            self.tile([x + 19., t, r - 19., t + 1.], 0., self.c.divider);
            self.text(label, [x + 20., t + 4., x + 220., t + 30.], 0, self.c.text);
            self.text(desc, [x + 20., t + 25., x + 226., t + 48.], 1, self.c.quiet);
            let end = r - 95.;
            let start = (end - 240.).max(x + 198.);
            let center = t + 28.;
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
                [r - 84., t + 12., r - 20., t + 42.],
                6.,
                self.c.elevated,
                self.c.border,
            );
            self.center(&value, [r - 84., t + 12., r - 20., t + 42.], 0, self.c.text);
            let bounds = [start, center - 14., end, center + 14.];
            self.focus(Hit::Slider(i), bounds);
            self.hit(Hit::Slider(i), bounds, true);
        }
        let wave = top + 244.;
        self.card([x, wave, r, wave + 204.]);
        self.text(
            "音乐频谱样式",
            [x + 20., wave + 14., r - 20., wave + 38.],
            2,
            self.c.text,
        );
        self.text(
            match model.settings.preferences.wave_style {
                1 => "双层波浪：前景实时波浪叠加后景余韵光雾",
                2 => "极光光晕：柔和呼吸氛围光，极度克制耐看",
                3 => "点阵星光：32 列 Hi-Fi 点阵微光，轻盈通透",
                4 => "声波光丝：三条交织流动的纤细半透明光丝",
                5 => "悬浮音符：极细胶囊悬浮轻跳，兼具空气感与节奏",
                6 => "光轨流萤：星尘萤火沿 Dock 上缘飘动，随鼓点起舞",
                7 => "星环脉冲：以中心向外荡开的同心玻璃光纹涟漪",
                _ => "频谱柱：32 根磨砂竖条随音乐节奏实时跳动",
            },
            [x + 20., wave + 39., r - 20., wave + 60.],
            1,
            self.c.quiet,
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
            let t = wave + 68. + row as f32 * 34.;
            self.segment(
                label,
                [l, t, l + pill_w, t + 28.],
                Hit::WaveStyle(i as u8),
                active_wave == i as u8,
            );
        }
        let color_row = wave + 142.;
        self.tile([x + 19., color_row, r - 19., color_row + 1.], 0., self.c.divider);
        self.text(
            "跟随专辑封面取色",
            [x + 20., color_row + 10., r - 80., color_row + 34.],
            2,
            self.c.text,
        );
        self.text(
            "自动提取当前歌曲封面柔化主色，关闭时使用通用磨砂玻璃色",
            [x + 20., color_row + 35., r - 80., color_row + 55.],
            1,
            self.c.quiet,
        );
        self.switch(
            r - 62.,
            color_row + 31.,
            model.settings.preferences.wave_color_from_cover,
            Hit::WaveColorFromCover,
            true,
        );
    }

    fn pins(&mut self, x: f32, r: f32, y: f32, model: &Model<'_>, loading: bool) -> Placements {
        let bottom = self.height - 22.;
        for (i, (group, label)) in [(AppGroup::All, "全部"), (AppGroup::Installed, "自行安装"),
            (AppGroup::System, "系统应用")].into_iter().enumerate() {
            let left = x + i as f32 * 82.;
            self.segment(label, [left, y, left + 78., y + 30.], Hit::AppGroup(group), self.state.group == group);
        }
        let y = y + 40.;
        let pinned = &self.state.pinned_indices;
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
                "← 左移",
                [r - 208., y + 11., r - 144., y + 38.],
                Hit::Move(-1),
                sel > 0,
                false,
            );
            self.button(
                "右移 →",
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
                    self.center(
                        "×",
                        close_rect,
                        1,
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

        // ── Bottom Card: Full-Width Search + 3-Column Visual App Library ──
        let lib_y = dock_bottom + 12.;
        self.card([x, lib_y, r, bottom]);

        let search_right = r - 92.;
        let textbox = [x + 14., lib_y + 12., search_right, lib_y + 46.];
        self.box_(textbox, 9., self.c.control, self.c.control_border);
        self.text(
            "⌕",
            [x + 22., lib_y + 12., x + 41., lib_y + 46.],
            3,
            self.c.quiet,
        );
        if !self.state.query.is_empty() {
            let rect = [search_right - 26., lib_y + 14., search_right - 2., lib_y + 44.];
            self.center("×", rect, 2, self.c.quiet);
            self.hit(Hit::ClearSearch, rect, true);
        }
        let count_rect = [r - 84., lib_y + 17., r - 14., lib_y + 41.];
        self.box_(count_rect, 8., self.c.badge, self.c.border);
        self.center(
            &format!("{} 个应用", self.state.match_indices.len()),
            count_rect,
            1,
            self.c.quiet,
        );

        let grid_top = lib_y + 56.;
        let grid_bottom = bottom - 12.;
        let cols = 3usize;
        let card_h = 48.;
        let gap = 8.;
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
                let is_pinned = model.settings.pins.iter().any(|p| p.id.eq_ignore_ascii_case(&app.id));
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
                    self.c.accent
                } else if is_hover {
                    self.c.control_border
                } else {
                    self.c.border
                };
                self.box_(bounds, 9., fill, border);
                self.icon(app, [cl + 10., ct + 11., cl + 36., ct + 37.]);
                self.text(
                    &app.name,
                    [cl + 44., ct, cl + col_w - 36., ct + card_h],
                    0,
                    self.c.text,
                );
                let pill = [cl + col_w - 30., ct + 13., cl + col_w - 8., ct + 35.];
                if is_pinned {
                    self.tile(pill, 11., self.c.accent);
                    self.center("✓", pill, 1, rgb(0xffffff));
                } else {
                    self.tile(
                        pill,
                        11.,
                        if is_hover {
                            self.c.selected
                        } else {
                            self.c.badge
                        },
                    );
                    self.center(
                        "+",
                        pill,
                        2,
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
        self.heading(
            "灯光",
            "调节颜色、亮度与色温，实时同步米家灯具状态。",
            x,
            70.,
            r - 135.,
        );
        self.box_(
            [r - 198., 83., r - 90., 113.],
            8.,
            self.c.surface,
            self.c.border,
        );
        self.dot(r - 185., 98., self.c.accent);
        self.text(
            "状态实时同步",
            [r - 174., 83., r - 91., 113.],
            1,
            self.c.quiet,
        );
        self.button(
            "刷新状态",
            [r - 80., 83., r, 114.],
            Hit::RefreshLight,
            true,
            false,
        );
        let split = r - 314.;
        let top = 148.;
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
            6,
            if on { rgb(0xf5f5fa) } else { rgb(0x7e8290) },
        );
        self.text(
            lamp.map_or("等待连接", |lamp| {
                if lamp.device.model == "xiaomi.light.bed3" {
                    "米家床头灯 3"
                } else {
                    lamp.device.name.as_str()
                }
            }),
            [l, top + 280., rr, top + 309.],
            3,
            self.c.text,
        );
        let summary = lamp.map_or_else(
            || "连接后显示灯光状态".into(),
            |lamp| {
                if lamp.power().is_some() {
                    format!("{} · 每 4 秒自动同步", lamp.connection_label())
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
                "色彩 / 色温",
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
            let metric_offset = if label == "色彩 / 色温" && lamp.is_some() {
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
        Ok(Placements {
            light: Some([x + 12., top + 24., split - 12., self.height - 24.]),
            search: None,
            missing_icons: Vec::new(),
        })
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
