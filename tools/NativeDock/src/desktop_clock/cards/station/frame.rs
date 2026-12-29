use super::{Action, Hover, Shape};
use crate::{
    desktop_clock::cards::Ink,
    glyphs::Glyph,
    graphics::{Drawing, rgba_color},
    popup,
};
use windows::{Win32::Graphics::DirectWrite::*, core::Result};

pub(super) const LINE_HEIGHT: f32 = 19.;
pub(super) const LEFT: DWRITE_TEXT_ALIGNMENT = DWRITE_TEXT_ALIGNMENT_LEADING;
pub(super) const RIGHT: DWRITE_TEXT_ALIGNMENT = DWRITE_TEXT_ALIGNMENT_TRAILING;
pub(super) const CENTER: DWRITE_TEXT_ALIGNMENT = DWRITE_TEXT_ALIGNMENT_CENTER;

type Rect = [f32; 4];

// Scale each stroke with the artwork instead of relying on the user's font.
pub(super) mod icon {
    #[derive(Clone, Copy)]
    pub struct Icon(pub &'static str, pub f32);

    pub const NOTE: Icon = Icon(
        "M 4,7 Q 4,3 8,3 H 16 Q 20,3 20,7 V 14 L 13,21 H 8 Q 4,21 4,17 Z M 13,21 V 17 Q 13,14 16,14 H 20 M 8,8 H 16 M 8,12 H 11",
        2.,
    );
    pub const TASK: Icon = Icon(
        "M 3,5 L 5,7 L 8,3 M 12,5 H 21 M 3,12 L 5,14 L 8,10 M 12,12 H 21 M 3,19 L 5,21 L 8,17 M 12,19 H 21",
        2.3,
    );
    pub const COPY: Icon = Icon(
        "M 7,11 Q 7,7 11,7 H 17 Q 21,7 21,11 V 17 Q 21,21 17,21 H 11 Q 7,21 7,17 Z M 3,15 V 7 Q 3,3 7,3 H 15",
        2.,
    );
    pub const CHECK: Icon = Icon("M 4,12 L 9,17 L 20,6", 3.4);
    pub const ADD: Icon = Icon("M 4,12 H 20 M 12,4 V 20", 3.1);
    pub const DELETE: Icon = Icon(
        "M 3,6 H 21 M 9,6 V 4 Q 9,3 10,3 H 14 Q 15,3 15,4 V 6 M 5,6 L 6,18 Q 6,21 9,21 H 15 Q 18,21 18,18 L 19,6 M 10,10 V 17 M 14,10 V 17",
        2.,
    );
    pub const CLOCK: Icon = Icon(
        "M 12,2 A 10,10 0 1 1 12,22 A 10,10 0 1 1 12,2 Z M 12,6 V 12 L 16,14",
        2.1,
    );
    pub const FLASH: Icon = Icon("M 14,2 L 4,14 H 11 L 10,22 L 20,10 H 13 Z", 2.1);
    pub const KEY: Icon = Icon(
        "M 13,14 L 10,17 H 7 V 20 H 3 V 16 L 10,9 A 6,6 0 1 1 13,14 Z M 17,7 L 17.3,7.3",
        2.2,
    );
    pub const FIRE: Icon = Icon(
        "M 10,2 C 16,5 18,9 16,12 Q 19,11 19,8 C 24,16 18,22 12,22 C 4,22 1,15 6,9 Q 6,12 8,12 Q 12,8 10,2 Z M 12,14 C 8,18 9,21 12,21 C 16,21 15,17 12,14 Z",
        0.,
    );
    pub const REFRESH: Icon = Icon(
        "M 21,9 A 9,9 0 0 0 4,8 M 21,4 V 9 H 16 M 3,15 A 9,9 0 0 0 20,16 M 3,20 V 15 H 8",
        2.3,
    );
    pub const PIN: Icon = Icon(
        "M 12,22 Q 4,16 4,10 A 8,8 0 1 1 20,10 Q 20,16 12,22 Z M 12,7 A 3,3 0 1 1 12,13 A 3,3 0 1 1 12,7 Z",
        2.1,
    );
    pub const CAMERA: Icon = Icon(
        "M 2,10 Q 2,7 5,7 H 7 L 9,4 H 15 L 17,7 H 19 Q 22,7 22,10 V 17 Q 22,20 19,20 H 5 Q 2,20 2,17 Z M 12,10 A 3.5,3.5 0 1 0 12,17 A 3.5,3.5 0 1 0 12,10 Z",
        1.8,
    );
    pub const HEART: Icon = Icon(
        "M 12,21 C 8,18 2,14 2,9 A 5.6,5.6 0 0 1 12,5.5 A 5.6,5.6 0 0 1 22,9 C 22,14 16,18 12,21 Z",
        2.,
    );
    pub const LIKED: Icon = Icon(HEART.0, 0.);
    pub const GLOBE: Icon = Icon(crate::glyphs::OFFLINE, 2.);
    pub const GITHUB: Icon = Icon(
        "M 12,1 C 6,1 1,6 1,12 C 1,17 4,21 8.5,22.5 Q 9.5,23 9.5,22 V 20 C 6,21 6,18 4.5,17 Q 5.5,16.5 6.5,18 Q 7.5,19 9.5,18.5 Q 9.5,17 10.5,16.5 C 7,16 5,15 5,11 Q 5,9 6.5,7.5 Q 6,6 6.5,4.5 Q 8,4.5 9.5,5.5 Q 12,5 14.5,5.5 Q 16,4.5 17.5,4.5 Q 18,6 17.5,7.5 Q 19,9 19,11 C 19,15 17,16 13.5,16.5 Q 14.5,17 14.5,19 V 22 Q 14.5,23 15.5,22.5 C 20,21 23,17 23,12 C 23,6 18,1 12,1 Z",
        0.,
    );
    pub const SETTINGS: Icon = Icon(
        "M 10,2 H 14 L 15,5 L 18,6 L 21,6 L 23,10 L 20,12 L 20,14 L 22,17 L 19,20 L 16,19 L 14,20 L 13,23 H 9 L 8,20 L 6,19 L 3,20 L 1,16 L 3,14 V 11 L 1,9 L 3,5 L 6,6 L 9,5 Z M 12,9 A 3.5,3.5 0 1 1 12,16 A 3.5,3.5 0 1 1 12,9 Z",
        2.,
    );
    pub const COMMIT: Icon = Icon(
        "M 2,12 H 7 M 17,12 H 22 M 12,7 A 5,5 0 1 0 12,17 A 5,5 0 1 0 12,7 Z",
        2.5,
    );
}

fn ui_font(custom: Option<&str>) -> Option<&str> {
    Some(custom.unwrap_or("Microsoft YaHei UI"))
}

pub(super) struct Frame<'a> {
    pub canvas: Option<&'a Drawing>,
    pub font: Option<&'a str>,
    pub radius: f32,
    pub shape: Option<Shape>,
    pub width: f32,
    pub height: f32,
    pub cursor: Option<[f32; 2]>,
    pub hover: Hover,
    pub hit: Action,
    origin: [f32; 2],
    sx: f32,
    sy: f32,
}

pub(super) fn line_count(text: &str, width: f32, size: f32, family: Option<&str>) -> Option<usize> {
    let format = popup::font_named(ui_font(family), size, 1., DWRITE_FONT_WEIGHT_NORMAL).ok()?;
    unsafe {
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP).ok()?;
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let layout = factory
            .CreateTextLayout(
                &text.encode_utf16().collect::<Vec<_>>(),
                &format,
                width,
                1_000_000.,
            )
            .ok()?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics).ok()?;
        Some(metrics.lineCount as usize)
    }
}

impl Frame<'_> {
    pub fn new(shape: Option<Shape>, [x, y, r, b]: Rect) -> Self {
        let (width, height) = match shape {
            Some(Shape::Wide) => (158., 72.),
            Some(Shape::Banner) => (330., 158.),
            Some(Shape::Large) => (330., 330.),
            _ => (158., 158.),
        };
        Self {
            canvas: None,
            font: None,
            radius: 0.,
            shape,
            width,
            height,
            cursor: None,
            hover: Hover::None,
            hit: Action::Edit,
            origin: [x, y],
            sx: (r - x) / width,
            sy: (b - y) / height,
        }
    }

    pub fn scale(&self) -> f32 {
        self.sx.min(self.sy)
    }

    pub fn rect(&self, [l, t, r, b]: Rect) -> Rect {
        let [x, y] = self.origin;
        [
            x + l * self.sx,
            y + t * self.sy,
            x + r * self.sx,
            y + b * self.sy,
        ]
    }

    pub fn bind(&mut self, area: Rect, action: Action) -> bool {
        if let Some([x, y]) = self.cursor {
            let [l, t, r, b] = self.rect(area);
            if x >= l && x < r && y >= t && y < b {
                self.hit = action;
            }
        }
        self.hover == Hover::Station(action)
    }

    pub fn tile(&self, area: Rect, radius: f32, ink: Ink) {
        if let Some(c) = self.canvas {
            c.tile(self.rect(area), radius * self.scale(), rgba_color(ink));
        }
    }

    pub fn outline(&self, area: Rect, radius: f32, ink: Ink) {
        if let Some(c) = self.canvas {
            c.stroke(
                self.rect(area),
                radius * self.scale(),
                self.scale(),
                rgba_color(ink),
            );
        }
    }

    pub fn line(&self, [x, y, u, v]: Rect, ink: Ink) {
        if let Some(c) = self.canvas {
            let [x, y, u, v] = self.rect([x, y, u, v]);
            c.line([x, y], [u, v], self.scale(), rgba_color(ink));
        }
    }

    pub fn text(
        &self,
        label: &str,
        area: Rect,
        size: f32,
        ink: Ink,
        align: DWRITE_TEXT_ALIGNMENT,
        bold: bool,
    ) -> Result<()> {
        let Some(c) = self.canvas else { return Ok(()) };
        let weight = if bold && size >= 20. {
            DWRITE_FONT_WEIGHT_BOLD
        } else if bold {
            DWRITE_FONT_WEIGHT_SEMI_BOLD
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        };
        let numeric = label
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'/' | b'%'));
        let family = if numeric {
            self.font.or(Some("Consolas"))
        } else {
            ui_font(self.font)
        };
        let format = popup::font_named(family, size, self.scale(), weight)?;
        unsafe {
            format.SetTextAlignment(align)?;
        }
        c.formatted_text(
            &label.encode_utf16().collect::<Vec<_>>(),
            self.rect(area),
            rgba_color(ink),
            &format,
        );
        Ok(())
    }

    pub fn icon(&self, symbol: icon::Icon, area: Rect, size: f32, ink: Ink) -> Result<()> {
        let Some(c) = self.canvas else { return Ok(()) };
        let [l, t, r, b] = self.rect(area);
        let px = size * self.scale();
        Glyph::new(c, symbol.0)?.draw(
            c,
            [(l + r) * 0.5, (t + b) * 0.5],
            px * 0.90,
            rgba_color(ink),
            px * symbol.1 / 24.,
        );
        Ok(())
    }

    pub fn completed(&self, label: &str, area: Rect, size: f32, ink: Ink) -> Result<()> {
        let Some(c) = self.canvas else { return Ok(()) };
        let text = label.encode_utf16().collect::<Vec<_>>();
        let format = popup::font_named(
            ui_font(self.font),
            size,
            self.scale(),
            DWRITE_FONT_WEIGHT_NORMAL,
        )?;
        let [l, t, r, b] = self.rect(area);
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let layout = factory.CreateTextLayout(&text, &format, r - l, b - t)?;
            layout.SetStrikethrough(
                true,
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: text.len() as u32,
                },
            )?;
            c.text_layout([l, t], &layout, rgba_color(ink));
        }
        Ok(())
    }

    pub fn paragraph(
        &self,
        label: &str,
        area: Rect,
        size: f32,
        ink: Ink,
        offset: usize,
    ) -> Result<()> {
        let Some(c) = self.canvas else { return Ok(()) };
        let format = popup::font_named(
            ui_font(self.font),
            size,
            self.scale(),
            DWRITE_FONT_WEIGHT_NORMAL,
        )?;
        unsafe {
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            format.SetLineSpacing(
                DWRITE_LINE_SPACING_METHOD_UNIFORM,
                LINE_HEIGHT * self.sy,
                14. * self.sy,
            )?;
        }
        let mut rect = self.rect(area);
        c.clip(rect);
        rect[1] -= offset as f32 * LINE_HEIGHT * self.sy;
        c.formatted_text(
            &label.encode_utf16().collect::<Vec<_>>(),
            rect,
            rgba_color(ink),
            &format,
        );
        c.unclip();
        Ok(())
    }
}
