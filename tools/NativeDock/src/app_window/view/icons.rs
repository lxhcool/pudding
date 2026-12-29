use super::*;
use crate::desktop_clock::layout::{GALLERY, Widget};

#[derive(Clone, Copy)]
pub(super) enum Mark {
    Search,
    Plus,
    Close,
    Check,
    Back,
    Next,
    Remove,
    Grid,
    Shop,
    Undo,
    Copy,
    Refresh,
    Save,
    Minus,
    Up,
    Down,
}

impl Mark {
    fn path(self) -> &'static str {
        match self {
            Self::Search => crate::glyphs::SEARCH,
            Self::Plus => "M 12 4 V 20 M 4 12 H 20",
            Self::Minus => "M 4 12 H 20",
            Self::Up => "M 5 11 L 12 4 L 19 11 M 12 4 V 20",
            Self::Down => "M 5 13 L 12 20 L 19 13 M 12 20 V 4",
            Self::Close => "M 5 5 L 19 19 M 19 5 L 5 19",
            Self::Check => "M 4 12 L 10 18 L 21 6",
            Self::Back => "M 16 4 L 8 12 L 16 20",
            Self::Next => "M 8 4 L 16 12 L 8 20",
            Self::Remove => {
                "M 3 6 H 21 M 9 5 V 3 H 15 V 5 M 5 6 L 6 20 Q 6 21 8 21 H 16 Q 18 21 18 20 L 19 6 M 10 10 V 17 M 14 10 V 17"
            }
            Self::Grid => {
                "M 3 3 H 10 V 12 H 3 Z M 3 16 H 10 V 21 H 3 Z M 14 3 H 21 V 8 H 14 Z M 14 12 H 21 V 21 H 14 Z"
            }
            Self::Shop => {
                "M 4 7 H 20 L 21 19 Q 21 21 19 21 H 5 Q 3 21 3 19 Z M 8 10 V 7 A 4 4 0 0 1 16 7 V 10"
            }
            Self::Undo => "M 8 4 L 3 9 L 8 14 M 4 9 H 15 A 5 5 0 0 1 15 19 H 11",
            Self::Copy => {
                "M 10 8 H 19 Q 21 8 21 10 V 19 Q 21 21 19 21 H 10 Q 8 21 8 19 V 10 Q 8 8 10 8 Z M 4 16 Q 3 16 3 14 V 5 Q 3 3 5 3 H 14 Q 16 3 16 4"
            }
            Self::Refresh => {
                "M 21 4 V 10 H 15 M 3 20 V 14 H 9 M 20 9 A 8.5 8.5 0 0 0 4 8 M 4 15 A 8.5 8.5 0 0 0 20 16"
            }
            Self::Save => {
                "M 5 3 H 16 L 21 8 V 19 Q 21 21 19 21 H 5 Q 3 21 3 19 V 5 Q 3 3 5 3 Z M 8 3 V 9 H 15 V 3 M 8 21 V 14 H 16 V 21"
            }
        }
    }
}

fn widget_icon(kind: Widget) -> (&'static str, u32) {
    use Widget::*;
    match kind {
        Clock => (
            "M 12 2 A 10 10 0 1 0 12 22 A 10 10 0 1 0 12 2 M 12 6 V 12 L 16 14",
            0x9baafc,
        ),
        Weather => (
            "M 3 11 A 7 7 0 0 1 16 6 M 9 20 A 4 4 0 0 1 9 12 A 5 5 0 0 1 19 13 A 3.5 3.5 0 0 1 19 20 Z",
            0x70c7fb,
        ),
        Date => (
            "M 5 5 H 19 Q 21 5 21 7 V 19 Q 21 21 19 21 H 5 Q 3 21 3 19 V 7 Q 3 5 5 5 Z M 7 3 V 7 M 17 3 V 7 M 3 10 H 21 M 10 15 L 12 14 V 18",
            0xff957f,
        ),
        Work => (
            "M 5 7 H 19 Q 21 7 21 9 V 19 Q 21 21 19 21 H 5 Q 3 21 3 19 V 9 Q 3 7 5 7 Z M 8 7 V 5 Q 8 3 10 3 H 14 Q 16 3 16 5 V 7 M 3 12 Q 12 16 21 12 M 12 13 V 16",
            0xf6c36f,
        ),
        Sticker => (
            "M 4 12 L 12 4 A 5.66 5.66 0 0 1 20 12 L 12 20 A 5.66 5.66 0 0 1 4 12 Z M 8 8 L 16 16",
            0xff879f,
        ),
        Quote => (
            "M 4 6 H 10 V 13 Q 10 18 4 19 L 4 16 Q 7 15 7 12 H 4 Z M 14 6 H 20 V 13 Q 20 18 14 19 L 14 16 Q 17 15 17 12 H 14 Z",
            0xc7a4ff,
        ),
        Countdown => (
            "M 5 3 H 19 M 5 21 H 19 M 7 3 V 6 Q 7 9 12 12 Q 17 15 17 18 V 21 M 17 3 V 6 Q 17 9 12 12 Q 7 15 7 18 V 21 M 8 6 H 16",
            0xffb076,
        ),
        Music => (crate::glyphs::NOTE, 0xf18ac3),
        Monitor => ("M 2 12 H 7 L 10 4 L 14 20 L 17 12 H 22", 0x65dfc7),
        Calendar => (
            "M 3 5 H 21 V 21 H 3 Z M 7 3 V 7 M 17 3 V 7 M 3 10 H 21 M 8 14 H 8.2 M 12 14 H 12.2 M 16 14 H 16.2 M 8 17 H 8.2 M 12 17 H 12.2",
            0x8ab8ff,
        ),
        Task => (
            "M 12 5 A 8.5 8.5 0 1 0 12 22 A 8.5 8.5 0 1 0 12 5 M 10 2 H 14 M 18 7 L 20 5 M 12 13 L 15 10",
            0xbaa5ff,
        ),
        Todo => (
            "M 2 6 L 4 8 L 8 4 M 2 13 L 4 15 L 8 11 M 12 6 H 22 M 12 13 H 22 M 12 20 H 22 M 4 20 H 6",
            0x66dbad,
        ),
        Note => (
            "M 5 3 H 19 Q 21 3 21 5 V 14 L 14 21 H 5 Q 3 21 3 19 V 5 Q 3 3 5 3 Z M 14 21 V 14 H 21 M 7 8 H 17 M 7 12 H 11",
            0xf4cf74,
        ),
        Hotboard => (
            "M 12 22 C 2 22 1 12 7 7 Q 7 12 10 11 Q 12 9 11 2 C 24 10 22 22 12 22 Z M 11 21 Q 7 18 13 14 Q 17 19 13 22",
            0xff8b73,
        ),
        Github => (
            "M 5 5 A 2 2 0 1 0 5 9 A 2 2 0 1 0 5 5 M 5 9 V 17 M 5 17 A 2 2 0 1 0 5 21 A 2 2 0 1 0 5 17 M 18 3 A 2 2 0 1 0 18 7 A 2 2 0 1 0 18 3 M 18 7 Q 18 13 12 13 Q 5 13 5 17",
            0x91d7a2,
        ),
        Moment => (
            "M 3 4 H 21 V 20 H 3 Z M 3 17 L 9 11 L 14 16 L 17 13 L 21 17 M 16 7 A 1.5 1.5 0 1 0 16 10 A 1.5 1.5 0 1 0 16 7",
            0x82d4da,
        ),
        Snippet => (Mark::Copy.path(), 0xc6a4fb),
        Devtools => (
            "M 7 6 L 1 12 L 7 18 M 17 6 L 23 12 L 17 18 M 14 3 L 10 21",
            0x84bcff,
        ),
        Translate => (
            "M 2 5 H 14 M 8 2 V 5 M 12 5 Q 11 13 3 16 M 5 9 L 11 15 M 12 21 L 17 10 L 22 21 M 14 18 H 20",
            0x99acff,
        ),
        Bookmark => (
            "M 5 5 Q 5 3 7 3 H 17 Q 19 3 19 5 V 21 L 12 16 L 5 21 Z",
            0xffb56f,
        ),
        _ => (Mark::Grid.path(), 0x9aa2b8),
    }
}

pub(super) struct Icons {
    actions: Vec<Glyph>,
    widgets: Vec<(Widget, Glyph, Color)>,
}

impl Icons {
    pub fn new(canvas: &Drawing) -> Result<Self> {
        use Mark::*;
        let actions = [
            Search, Plus, Close, Check, Back, Next, Remove, Grid, Shop, Undo, Copy, Refresh, Save,
            Minus, Up, Down,
        ]
        .map(|action| Glyph::new(canvas, action.path()))
        .into_iter()
        .collect::<Result<_>>()?;
        let widgets = GALLERY
            .into_iter()
            .map(|k| {
                let (path, color) = widget_icon(k);
                Ok((k, Glyph::new(canvas, path)?, rgb(color)))
            })
            .collect::<Result<_>>()?;
        Ok(Self { actions, widgets })
    }
}

impl Paint<'_> {
    pub(super) fn control_label(
        &self,
        label: &str,
        bounds: Rect,
        hit: Hit,
        font: usize,
        color: Color,
    ) {
        use crate::app_window::FormAction as Cmd;
        let [l, t, r, b] = bounds;
        let (x, y) = ((l + r) * 0.5, (t + b) * 0.5);
        let icon = match hit {
            Hit::Move(step) => {
                if step < 0 {
                    Mark::Back
                } else {
                    Mark::Next
                }
            }
            Hit::SizeStep(step) => {
                return self.mark(
                    if step < 0 { Mark::Minus } else { Mark::Plus },
                    x,
                    y,
                    12.,
                    color,
                );
            }
            Hit::Form(Cmd::ClearFilter) => return self.mark(Mark::Close, x, y, 10., color),
            Hit::Form(Cmd::Remove(_)) => {
                return self.mark(
                    Mark::Remove,
                    x,
                    y,
                    14.,
                    if self.active(hit) {
                        self.c.danger
                    } else {
                        self.c.quiet
                    },
                );
            }
            Hit::Form(Cmd::Page(_)) => {
                return self.mark(
                    if label == "‹" {
                        Mark::Back
                    } else {
                        Mark::Next
                    },
                    x,
                    y,
                    11.,
                    color,
                );
            }
            Hit::Form(Cmd::Add | Cmd::Save(true)) => Mark::Plus,
            Hit::Form(Cmd::Save(false)) => Mark::Save,
            Hit::Form(Cmd::Refresh) => Mark::Refresh,
            Hit::Form(Cmd::Reset) => Mark::Undo,
            Hit::Form(Cmd::Copy) => Mark::Copy,
            Hit::WidgetTab(0) => Mark::Grid,
            Hit::WidgetTab(1) if label == "组件商店" => Mark::Shop,
            Hit::WidgetTab(1) | Hit::PickApps(None) => Mark::Plus,
            _ => return self.center(label, bounds, font, color),
        };
        let text_width = label.chars().count() as f32 * if font == 2 { 14. } else { 13. };
        if r - l < text_width + 28. {
            return self.center(label, bounds, font, color);
        }
        self.mark(icon, x - text_width * 0.5 - 3., y, 13., color);
        self.center(label, [l + 20., t, r, b], font, color);
    }

    pub(super) fn mark(&self, icon: Mark, x: f32, y: f32, size: f32, color: Color) {
        self.frame.icons.actions[icon as usize].draw(
            &self.frame.canvas,
            [x * self.scale, y * self.scale],
            size * self.scale,
            rgba_color(color),
            1.55 * self.scale,
        );
    }

    pub(super) fn widget_badge(&self, kind: Widget, x: f32, y: f32) {
        if let Some((_, icon, color)) = self.frame.icons.widgets.iter().find(|v| v.0 == kind) {
            let [r, g, b, _] = *color;
            self.tile([x - 17., y - 17., x + 17., y + 17.], 10., [r, g, b, 32]);
            icon.draw(
                &self.frame.canvas,
                [x * self.scale, y * self.scale],
                16. * self.scale,
                rgba_color(*color),
                1.55 * self.scale,
            );
        }
    }
}
