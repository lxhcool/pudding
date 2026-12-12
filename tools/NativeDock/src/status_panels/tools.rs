use super::*;
use crate::{
    glyphs::Glyph,
    graphics::rgba_color,
    workspace::{Config, Module, TEXT, Tool, info::Info},
};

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
        62. + self
            .config
            .popup_slots()
            .filter(|(_, s)| s.enabled)
            .map(|(_, s)| height(s.kind, self.config.gpu))
            .sum::<f32>()
    }
}

fn height(kind: Module, gpu: bool) -> f32 {
    match kind {
        Module::Search => 0.,
        Module::Load => {
            if gpu {
                106.
            } else {
                86.
            }
        }
        Module::Text => 62.,
        Module::Scene => 76.,
        _ => 44.,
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
        let [_title, text, _, normal, bold, arrow, medium] = &self.fonts;
        let c = &self.content;
        let cfg = c.config;
        let light = p.light;
        let ink = p.ink();
        let muted = p.muted();
        let card_bg = if light { [0, 0, 0, 9] } else { [255, 255, 255, 11] };
        let card_stroke = if light { [0, 0, 0, 16] } else { [255, 255, 255, 18] };
        let hover_bg = if light { [0, 0, 0, 15] } else { [255, 255, 255, 20] };
        let press_bg = if light { [0, 0, 0, 24] } else { [255, 255, 255, 32] };
        let track_bg = if light { [0, 0, 0, 20] } else { [255, 255, 255, 22] };
        let divider = if light { [0, 0, 0, 14] } else { [255, 255, 255, 16] };
        let seg_track = if light { [0, 0, 0, 13] } else { [0, 0, 0, 44] };
        let seg_active = if light { [255, 255, 255, 225] } else { [255, 255, 255, 28] };
        let seg_stroke = if light { [0, 0, 0, 20] } else { [255, 255, 255, 34] };
        let mint_ink = if light { [18, 138, 102, 255] } else { MINT };
        let sky_ink = if light { [30, 118, 210, 255] } else { SKY };

        let Some(symbols) = self.symbols.as_ref() else {
            return Ok(());
        };
        let icon = |i: usize, x: f32, y: f32, size: f32, shade: [u8; 4], stroke: f32| {
            symbols.0[i].draw(
                &p.canvas,
                p.point([x, y]),
                p.pixel(size),
                rgba_color(shade),
                p.pixel(stroke),
            )
        };
        let mut row = |hit: Hit, bounds: [f32; 4], r: f32, framed: bool| {
            if framed {
                p.tile(bounds, r, card_bg);
            }
            if self.pressed == Some(hit) {
                p.tile(bounds, r, press_bg);
            } else if self.hovered == Some(hit) {
                p.tile(bounds, r, hover_bg);
            }
            if framed {
                p.stroke(bounds, r, card_stroke);
            }
            self.rows.push((bounds, hit));
        };

        // Compact refined header
        p.text("快捷工具", [18., 14., 220., 38.], ink, medium);
        let edit = [260., 14., 312., 38.];
        row(Hit::Tool(Tool::ShowModules), edit, 12., true);
        p.text("编辑", edit, muted, normal);

        let mut y = 48.;
        for (_, s) in cfg.popup_slots().filter(|(_, v)| v.enabled) {
            let h = height(s.kind, cfg.gpu);
            let hit = Hit::Module(s.kind);
            match s.kind {
                Module::Search => continue,
                Module::Load => {
                    let bounds = [16., y + 2., 312., y + h - 6.];
                    row(hit, bounds, 11., true);
                    // Subtle vertical divider between CPU & Memory columns
                    p.tile([164., y + 12., 165., y + 68.], 0., divider);
                    for (x, label, value, color) in [
                        (26., "CPU", c.load.cpu, mint_ink),
                        (176., "内存", c.load.memory, sky_ink),
                    ] {
                        let fraction = value.unwrap_or_default() as f32 / 100.;
                        let v = value.map_or_else(|| "—".into(), |pct| format!("{pct}%"));
                        p.text(label, [x, y + 10., x + 70., y + 30.], muted, text);
                        p.text(&v, [x + 76., y + 10., x + 124., y + 30.], ink, bold);
                        p.tile([x, y + 34., x + 122., y + 38.], 2., track_bg);
                        if fraction > 0. {
                            p.tile(
                                [x, y + 34., x + (122. * fraction).max(4.), y + 38.],
                                2.,
                                color,
                            );
                        }
                    }
                    for (i, x, shade, label) in [(0, 26., mint_ink, "↑"), (1, 176., sky_ink, "↓")] {
                        p.text(label, [x, y + 48., x + 18., y + 68.], shade, text);
                        let v = if c.load.network[i].is_empty() {
                            "—"
                        } else {
                            &c.load.network[i]
                        };
                        p.text(v, [x + 17., y + 48., x + 124., y + 68.], ink, text);
                    }
                    if cfg.gpu {
                        p.tile([26., y + 73., 302., y + 74.], 0., divider);
                        p.text(&c.gpu, [26., y + 76., 302., y + 96.], muted, text);
                    }
                }
                Module::Text => {
                    let bounds = [16., y + 2., 312., y + h - 5.];
                    let mid = (bounds[1] + bounds[3]) * 0.5;
                    row(hit, bounds, 11., true);
                    icon(
                        2 + cfg.text as usize,
                        35.,
                        mid,
                        15.,
                        mint_ink,
                        if cfg.text == 0 { 0. } else { 1.4 },
                    );
                    p.text(
                        TEXT[cfg.text as usize],
                        [54., bounds[1] + 8., 300., bounds[1] + 25.],
                        muted,
                        text,
                    );
                    p.text(
                        &c.text,
                        [54., bounds[1] + 26., 300., bounds[3] - 7.],
                        ink,
                        text,
                    );
                }
                Module::Clipboard | Module::Shelf => {
                    let bounds = [16., y + 2., 312., y + h - 4.];
                    let mid = (bounds[1] + bounds[3]) * 0.5;
                    row(hit, bounds, 10., true);
                    let is_clip = s.kind == Module::Clipboard;
                    icon(
                        if is_clip { 0 } else { 1 },
                        35.,
                        mid,
                        15.,
                        if is_clip { mint_ink } else { sky_ink },
                        1.4,
                    );
                    p.text(
                        if is_clip { "剪贴板历史" } else { "文件暂存" },
                        [54., bounds[1], 278., bounds[3]],
                        ink,
                        text,
                    );
                    p.text("›", [282., bounds[1] - 2., 308., bounds[3] - 2.], muted, arrow);
                }
                Module::Scene => {
                    let label = [16., y + 4., 104., y + 28.];
                    row(hit, label, 7., false);
                    p.text("场景", [20., y + 4., 90., y + 28.], muted, text);
                    let gear = [244., y + 4., 312., y + 28.];
                    row(Hit::Tool(Tool::ShowScenes), gear, 7., false);
                    p.text("场景设置", gear, muted, normal);
                    let top = y + 34.;
                    let track = [16., top, 312., top + 34.];
                    p.tile(track, 10., seg_track);
                    p.stroke(track, 10., card_stroke);
                    for (i, name) in crate::workspace::SCENE.iter().enumerate() {
                        let x = 19. + 58. * i as f32;
                        let b = [x, top + 3., x + 58., top + 31.];
                        let active = c.scene == i as u8;
                        if active {
                            p.tile(b, 7.5, seg_active);
                            p.stroke(b, 7.5, seg_stroke);
                        }
                        row(Hit::Tool(Tool::Scene(i as u8)), b, 7.5, false);
                        p.text(
                            name,
                            b,
                            if active { ink } else { muted },
                            if active { bold } else { normal },
                        );
                    }
                }
            }
            y += h;
        }
        p.canvas.finish()?;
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
        assert_eq!(before - c.height(), 86.);
        assert_eq!(c.config.button_width(), 34.);
    }
}
