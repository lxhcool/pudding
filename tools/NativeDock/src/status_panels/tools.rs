use super::*;
use crate::{
    glyphs::Glyph,
    graphics::rgba_color,
    workspace::{Config, Module, TEXT, Tool, info::Info},
};

const WIDTH: f32 = 336.;
const GAP: f32 = 10.;
const MINT: [u8; 4] = [112, 229, 189, 255];
const SKY: [u8; 4] = [131, 194, 255, 255];
const COPY: &str = "M 8 5 H 6 Q 4 5 4 7 V 19 Q 4 21 6 21 H 18 Q 20 21 20 19 V 7 Q 20 5 18 5 H 16 M 8 3 H 16 V 7 H 8 Z M 8 12 H 16 M 8 16 H 13";
const FILES: &str = "M 2 8 V 6 Q 2 4 4 4 H 9 L 12 7 H 20 Q 22 7 22 9 V 18 Q 22 20 20 20 H 4 Q 2 20 2 18 Z M 2 10 H 22";
const QUOTE: &str =
    "M 3 18 L 7 13 H 3 V 6 H 10 V 12 L 5 18 Z M 14 18 L 18 13 H 14 V 6 H 21 V 12 L 16 18 Z";
const TIME: &str = "M 22 12 A 10 10 0 1 1 2 12 A 10 10 0 1 1 22 12 M 12 6 V 12 L 16 14";

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Content {
    pub config: Config,
    load: crate::workspace::monitor::Sample,
    text: String,
    gpu: String,
    scene: u8,
}
impl Content {
    pub fn read(config: Config, info: &Info, scene: u8) -> Self {
        Self {
            config,
            load: info.load.clone(),
            text: info.text.clone(),
            gpu: info.gpu.clone(),
            scene,
        }
    }
    pub(super) fn height(&self) -> f32 {
        let cfg = self.config;
        let mut h: f32 = 0.;
        let mut paired_quick = false;
        let has_clip = cfg.contains(Module::Clipboard);
        let has_shelf = cfg.contains(Module::Shelf);
        for (_, s) in cfg.popup_slots().filter(|(_, s)| s.enabled) {
            match s.kind {
                Module::Search => continue,
                Module::Clipboard | Module::Shelf if has_clip && has_shelf => {
                    if paired_quick {
                        continue;
                    }
                    paired_quick = true;
                    if h > 0. {
                        h += GAP;
                    }
                    h += 58.;
                }
                kind => {
                    if h > 0. {
                        h += GAP;
                    }
                    h += height(kind, cfg.gpu);
                }
            }
        }
        h.max(54.)
    }
}

fn height(kind: Module, gpu: bool) -> f32 {
    match kind {
        Module::Search => 0.,
        Module::Load => {
            if gpu {
                104.
            } else {
                80.
            }
        }
        Module::Text => 58.,
        Module::Scene => 76.,
        _ => 56.,
    }
}

pub(super) struct Symbols([Glyph; 5]);
impl Symbols {
    pub(super) fn new(p: &Popup) -> Result<Self> {
        let icon = |path| Glyph::new(&p.canvas, path);
        Ok(Self([
            icon(COPY)?,
            icon(FILES)?,
            icon(QUOTE)?,
            icon(TIME)?,
            icon(crate::glyphs::NOTE)?,
        ]))
    }
}

fn floating_card(
    p: &Popup,
    bounds: [f32; 4],
    hover: bool,
    pressed: bool,
    cards: &mut Vec<([f32; 4], f32)>,
) {
    let radius = ((bounds[3] - bounds[1]) * 0.5).min(16.);
    cards.push((bounds, radius));
    let shade = if p.light { 0 } else { 255 };
    if p.has_glass() {
        let fill = if pressed {
            [shade, shade, shade, if p.light { 24 } else { 28 }]
        } else if hover {
            [shade, shade, shade, if p.light { 14 } else { 16 }]
        } else {
            [0, 0, 0, 1]
        };
        p.tile(bounds, radius, fill);
        let sheen_stops = if p.light {
            [
                (0., [255, 255, 255, 48]),
                (0.4, [255, 255, 255, 16]),
                (1., [255, 255, 255, 6]),
            ]
        } else {
            [
                (0., [255, 255, 255, 20]),
                (0.32, [255, 255, 255, 6]),
                (1., [0, 0, 0, 18]),
            ]
        };
        let rect = p.rect(bounds);
        if let Ok(sheen) = p.canvas.gradient(rect[1], rect[3], &sheen_stops) {
            p.canvas.fill_gradient(rect, p.pixel(radius), &sheen);
        }
        let border_stops = if p.light {
            [
                (0., [255, 255, 255, 76]),
                (0.5, [255, 255, 255, 36]),
                (1., [255, 255, 255, 48]),
            ]
        } else {
            [
                (0., [255, 255, 255, if hover { 58 } else { 42 }]),
                (0.5, [255, 255, 255, if hover { 28 } else { 18 }]),
                (1., [255, 255, 255, if hover { 34 } else { 24 }]),
            ]
        };
        if let Ok(border) = p.canvas.gradient(rect[1], rect[3], &border_stops) {
            p.canvas.outline(
                [rect[0] + 0.5, rect[1] + 0.5, rect[2] - 0.5, rect[3] - 0.5],
                (p.pixel(radius) - 0.5).max(0.),
                1.,
                &border,
            );
        }
    } else {
        let fill = if p.light {
            [246, 248, 252, 244]
        } else {
            [28, 31, 39, 242]
        };
        p.tile(bounds, radius, fill);
        p.stroke(bounds, radius, [shade, shade, shade, 24]);
    }
}

impl Panel {
    pub(crate) fn update_tools(&mut self, content: Content) -> Result<()> {
        if self.kind != Kind::Tools || self.content == content {
            return Ok(());
        }
        if self.content.height() != content.height() {
            self.popup.resize(content.height())?;
            self.popup.place_above(self.anchor, self.work, true);
        }
        self.content = content;
        self.paint()
    }
    pub(crate) fn calendar_tools_hit(&self) -> bool {
        let p = &self.popup;
        self.kind == Kind::Calendar
            && self.hit(POINT {
                x: p.origin.x + p.pixel(164.) as i32,
                y: p.origin.y + p.pixel(342.) as i32,
            }) == Some(Hit::Tools)
    }
    pub(crate) fn capture(&self, path: &std::path::Path) -> std::io::Result<()> {
        self.popup.canvas.preview_bmp(path)
    }
    pub(super) fn paint_tools(&mut self) -> Result<()> {
        let p = &self.popup;
        let [_title, text, _, normal, bold, arrow, _medium] = &self.fonts;
        let c = &self.content;
        let cfg = c.config;
        let light = p.light;
        let ink = p.ink();
        let muted = p.muted();
        let shade = if light { 0 } else { 255 };
        let track_bg = if light { [0, 0, 0, 22] } else { [255, 255, 255, 22] };
        let divider = if light { [0, 0, 0, 14] } else { [255, 255, 255, 16] };
        let seg_track = if light { [0, 0, 0, 14] } else { [0, 0, 0, 48] };
        let seg_active = if light { [255, 255, 255, 225] } else { [255, 255, 255, 32] };
        let seg_stroke = if light { [0, 0, 0, 22] } else { [255, 255, 255, 38] };
        let mint_ink = if light { [18, 138, 102, 255] } else { MINT };
        let sky_ink = if light { [30, 118, 210, 255] } else { SKY };

        let Some(symbols) = self.symbols.as_ref() else {
            return Ok(());
        };
        let icon = |i: usize, x: f32, y: f32, size: f32, color: [u8; 4], stroke: f32| {
            symbols.0[i].draw(
                &p.canvas,
                p.point([x, y]),
                p.pixel(size),
                rgba_color(color),
                p.pixel(stroke),
            )
        };

        let mut glass_cards: Vec<([f32; 4], f32)> = Vec::new();
        let col_w = (WIDTH - GAP) / 2.;
        let has_clip = cfg.contains(Module::Clipboard);
        let has_shelf = cfg.contains(Module::Shelf);
        let mut paired_quick = false;
        let mut y: f32 = 0.;

        for (_, s) in cfg.popup_slots().filter(|(_, v)| v.enabled) {
            let hit = Hit::Module(s.kind);
            match s.kind {
                Module::Search => continue,
                Module::Load => {
                    if y > 0. {
                        y += GAP;
                    }
                    let h = height(Module::Load, cfg.gpu);
                    let card_h = if cfg.gpu { 76. } else { h };
                    // Two separate floating cards side by side: CPU (left) & Memory (right)
                    for (col, label, value, color, net_idx, arrow_sym) in [
                        (0, "CPU", c.load.cpu, mint_ink, 0usize, "↑"),
                        (1, "内存", c.load.memory, sky_ink, 1usize, "↓"),
                    ] {
                        let x0 = if col == 0 { 0. } else { col_w + GAP };
                        let bounds = [x0, y, x0 + col_w, y + card_h];
                        floating_card(
                            p,
                            bounds,
                            self.hovered == Some(hit),
                            self.pressed == Some(hit),
                            &mut glass_cards,
                        );
                        self.rows.push((bounds, hit));
                        let ix = x0 + 14.;
                        let iw = col_w - 28.;
                        let fraction = value.unwrap_or_default() as f32 / 100.;
                        let v = value.map_or_else(|| "—".into(), |pct| format!("{pct}%"));
                        p.text(label, [ix, y + 11., ix + 72., y + 31.], muted, text);
                        p.text(&v, [ix + iw - 48., y + 11., ix + iw, y + 31.], ink, bold);
                        p.tile([ix, y + 36., ix + iw, y + 40.], 2., track_bg);
                        if fraction > 0. {
                            p.tile(
                                [ix, y + 36., ix + (iw * fraction).max(4.), y + 40.],
                                2.,
                                color,
                            );
                        }
                        p.text(arrow_sym, [ix, y + 49., ix + 18., y + 69.], color, text);
                        let net = if c.load.network[net_idx].is_empty() {
                            "—"
                        } else {
                            &c.load.network[net_idx]
                        };
                        p.text(net, [ix + 16., y + 49., ix + iw, y + 69.], ink, text);
                    }
                    if cfg.gpu {
                        let gpu_rect = [0., y + card_h + 6., WIDTH, y + h];
                        floating_card(
                            p,
                            gpu_rect,
                            self.hovered == Some(hit),
                            self.pressed == Some(hit),
                            &mut glass_cards,
                        );
                        self.rows.push((gpu_rect, hit));
                        p.text(&c.gpu, [14., gpu_rect[1] + 2., WIDTH - 14., gpu_rect[3] - 2.], muted, text);
                    }
                    y += h;
                }
                Module::Text => {
                    if y > 0. {
                        y += GAP;
                    }
                    let h = height(Module::Text, cfg.gpu);
                    let bounds = [0., y, WIDTH, y + h];
                    let mid = (bounds[1] + bounds[3]) * 0.5;
                    floating_card(
                        p,
                        bounds,
                        self.hovered == Some(hit),
                        self.pressed == Some(hit),
                        &mut glass_cards,
                    );
                    self.rows.push((bounds, hit));
                    let cx = 27.;
                    p.tile([cx - 16., mid - 16., cx + 16., mid + 16.], 16., [shade, shade, shade, 24]);
                    icon(
                        2 + cfg.text as usize,
                        cx,
                        mid,
                        15.,
                        mint_ink,
                        if cfg.text == 0 { 0. } else { 1.4 },
                    );
                    p.text(
                        TEXT[cfg.text as usize],
                        [52., bounds[1] + 9., WIDTH - 14., bounds[1] + 26.],
                        muted,
                        text,
                    );
                    p.text(
                        &c.text,
                        [52., bounds[1] + 28., WIDTH - 14., bounds[3] - 8.],
                        ink,
                        text,
                    );
                    y += h;
                }
                Module::Clipboard | Module::Shelf if has_clip && has_shelf => {
                    if paired_quick {
                        continue;
                    }
                    paired_quick = true;
                    if y > 0. {
                        y += GAP;
                    }
                    let h = 58.;
                    for (col, module, idx, label, color) in [
                        (0, Module::Clipboard, 0usize, "剪贴板历史", mint_ink),
                        (1, Module::Shelf, 1usize, "文件暂存", sky_ink),
                    ] {
                        let x0 = if col == 0 { 0. } else { col_w + GAP };
                        let bounds = [x0, y, x0 + col_w, y + h];
                        let item_hit = Hit::Module(module);
                        let mid = y + h * 0.5;
                        let cx = x0 + 27.;
                        floating_card(
                            p,
                            bounds,
                            self.hovered == Some(item_hit),
                            self.pressed == Some(item_hit),
                            &mut glass_cards,
                        );
                        self.rows.push((bounds, item_hit));
                        p.tile([cx - 16., mid - 16., cx + 16., mid + 16.], 16., [shade, shade, shade, 24]);
                        icon(idx, cx, mid, 15., color, 1.4);
                        p.text(label, [cx + 24., bounds[1], bounds[2] - 10., bounds[3]], ink, text);
                    }
                    y += h;
                }
                Module::Clipboard | Module::Shelf => {
                    if y > 0. {
                        y += GAP;
                    }
                    let h = height(s.kind, cfg.gpu);
                    let bounds = [0., y, WIDTH, y + h];
                    let mid = (bounds[1] + bounds[3]) * 0.5;
                    let cx = 27.;
                    floating_card(
                        p,
                        bounds,
                        self.hovered == Some(hit),
                        self.pressed == Some(hit),
                        &mut glass_cards,
                    );
                    self.rows.push((bounds, hit));
                    let is_clip = s.kind == Module::Clipboard;
                    p.tile([cx - 16., mid - 16., cx + 16., mid + 16.], 16., [shade, shade, shade, 24]);
                    icon(
                        if is_clip { 0 } else { 1 },
                        cx,
                        mid,
                        15.,
                        if is_clip { mint_ink } else { sky_ink },
                        1.4,
                    );
                    p.text(
                        if is_clip { "剪贴板历史" } else { "文件暂存" },
                        [52., bounds[1], WIDTH - 32., bounds[3]],
                        ink,
                        text,
                    );
                    p.text("›", [WIDTH - 28., bounds[1] - 2., WIDTH - 6., bounds[3] - 2.], muted, arrow);
                    y += h;
                }
                Module::Scene => {
                    if y > 0. {
                        y += GAP;
                    }
                    let h = height(Module::Scene, cfg.gpu);
                    let bounds = [0., y, WIDTH, y + h];
                    floating_card(p, bounds, false, false, &mut glass_cards);
                    let label = [12., y + 6., 96., y + 28.];
                    self.rows.push((label, hit));
                    p.text("场景", [16., y + 6., 90., y + 28.], muted, text);
                    let gear = [WIDTH - 78., y + 6., WIDTH - 10., y + 28.];
                    if self.hovered == Some(Hit::Tool(Tool::ShowScenes)) {
                        p.tile(gear, 8., [shade, shade, shade, 18]);
                    }
                    self.rows.push((gear, Hit::Tool(Tool::ShowScenes)));
                    p.text("场景设置", gear, muted, normal);
                    let top = y + 34.;
                    let track = [10., top, WIDTH - 10., top + 34.];
                    p.tile(track, 10., seg_track);
                    p.stroke(track, 10., divider);
                    let seg_w = (WIDTH - 26.) / crate::workspace::SCENE.len() as f32;
                    for (i, name) in crate::workspace::SCENE.iter().enumerate() {
                        let x = 13. + seg_w * i as f32;
                        let b = [x, top + 3., x + seg_w, top + 31.];
                        let seg_hit = Hit::Tool(Tool::Scene(i as u8));
                        let active = c.scene == i as u8;
                        if active {
                            p.tile(b, 8., seg_active);
                            p.stroke(b, 8., seg_stroke);
                        } else if self.hovered == Some(seg_hit) {
                            p.tile(b, 8., [shade, shade, shade, 16]);
                        }
                        self.rows.push((b, seg_hit));
                        p.text(
                            name,
                            b,
                            if active { ink } else { muted },
                            if active { bold } else { normal },
                        );
                    }
                    y += h;
                }
            }
        }
        p.canvas.finish()?;
        self.popup.set_glass_cards(&glass_cards, self.dock_tint);
        self.popup.show()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hiding_a_tool_only_changes_popup_height() {
        let mut c = Content::default();
        let before = c.height();
        c.config.change(Tool::SearchButton);
        assert_eq!(c.height(), before);
        c.config.change(Tool::Toggle(1));
        assert!(c.height() < before);
        assert_eq!(c.config.button_width(), 0.);
    }
}
