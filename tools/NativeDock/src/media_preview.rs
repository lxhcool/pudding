use crate::{
    glyphs::{self, Glyph},
    graphics::rgba_color,
    media_control::Command,
    popup::{self, Popup},
};
use std::{sync::Arc, time::Instant};
use windows::{
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::{
            Direct2D::ID2D1Bitmap,
            DirectWrite::{
                DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, IDWriteTextFormat,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
            WindowsAndMessaging::{
                GetWindowRect, HICON, MSG, WM_CANCELMODE, WM_CAPTURECHANGED, WM_LBUTTONDOWN,
                WM_LBUTTONUP, WM_MOUSEMOVE,
            },
        },
    },
    core::{Result, w},
};

const WIDTH: f32 = 286.;
const HEIGHT: f32 = 112.;
const APP_ICON: [f32; 4] = [14., 16., 33., 35.];
const COVER: [f32; 4] = [188., 14., 272., 98.];
const BUTTONS: [(Command, [f32; 4]); 3] = [
    (Command::Previous, [27., 64., 59., 96.]),
    (Command::Toggle, [73., 61., 111., 99.]),
    (Command::Next, [125., 64., 157., 96.]),
];

pub struct Content<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub cover: Option<&'a Arc<[u8]>>,
    pub playing: bool,
    pub icon: Option<HICON>,
}

struct Icons {
    note: Glyph,
    previous: Glyph,
    play: Glyph,
    pause: Glyph,
    next: Glyph,
}

impl Icons {
    fn load(popup: &Popup) -> Result<Self> {
        let canvas = &popup.canvas;
        Ok(Self {
            note: Glyph::new(canvas, glyphs::NOTE)?,
            previous: Glyph::new(canvas, glyphs::PREVIOUS)?,
            play: Glyph::new(canvas, glyphs::PLAY)?,
            pause: Glyph::new(canvas, glyphs::PAUSE)?,
            next: Glyph::new(canvas, glyphs::NEXT)?,
        })
    }
}

pub struct MediaPreview {
    popup: Popup,
    title_font: IDWriteTextFormat,
    artist_font: IDWriteTextFormat,
    icons: Icons,
    title: String,
    artist: String,
    playing: bool,
    cover_source: Option<Arc<[u8]>>,
    cover: Option<ID2D1Bitmap>,
    icon_source: Option<HICON>,
    app_icon: Option<ID2D1Bitmap>,
    hovered: Option<Command>,
    pressed: Option<Command>,
}

impl MediaPreview {
    /// `anchor` gives the horizontal center and bottom edge of the card.
    pub fn show(
        anchor: POINT,
        work: RECT,
        scale: f64,
        light: bool,
        content: &Content<'_>,
        cached: Option<Self>,
    ) -> Result<Self> {
        let scale = (scale as f32)
            .min((work.right - work.left).max(1) as f32 / WIDTH)
            .min((anchor.y.min(work.bottom) - work.top).max(1) as f32 / HEIGHT);
        let origin = POINT {
            x: anchor.x - (WIDTH * scale / 2.).round() as i32,
            y: anchor.y,
        };
        if let Some(mut preview) = cached.filter(|preview| {
            (preview.popup.scale - scale).abs() < 0.001 && preview.popup.light == light
        }) {
            preview.popup.place_above(origin, work, false);
            preview.refresh_content(content, false);
            preview.paint()?;
            return Ok(preview);
        }
        let instance = unsafe { GetModuleHandleW(None)? }.into();
        let mut popup = Popup::new(
            instance,
            w!("Pudding 音乐播放"),
            WIDTH,
            HEIGHT,
            scale,
            light,
            None,
        )?;
        popup.place_above(origin, work, false);
        let mut preview = Self {
            title_font: popup::font(14., scale, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
            artist_font: popup::font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?,
            icons: Icons::load(&popup)?,
            popup,
            title: String::new(),
            artist: String::new(),
            playing: false,
            cover_source: None,
            cover: None,
            icon_source: None,
            app_icon: None,
            hovered: None,
            pressed: None,
        };
        preview.refresh_content(content, false);
        preview.paint()?;
        Ok(preview)
    }

    pub fn hwnd(&self) -> HWND {
        self.popup.hwnd()
    }

    pub fn hide(&mut self) {
        self.release_capture();
        self.hovered = None;
        self.pressed = None;
        self.popup.hide_for_reopen();
    }

    fn local_point(&self, screen: POINT) -> Option<(f32, f32)> {
        // The window moves slightly during Popup's reveal. Hit-test the drawn position.
        let mut bounds = RECT::default();
        unsafe { GetWindowRect(self.hwnd(), &mut bounds) }.ok()?;
        ((bounds.left..bounds.right).contains(&screen.x)
            && (bounds.top..bounds.bottom).contains(&screen.y))
        .then(|| {
            (
                (screen.x - bounds.left) as f32 / self.popup.scale,
                (screen.y - bounds.top) as f32 / self.popup.scale,
            )
        })
    }

    fn hit((x, y): (f32, f32)) -> Option<Command> {
        BUTTONS
            .into_iter()
            .find_map(|(command, [left, top, right, bottom])| {
                ((left..right).contains(&x) && (top..bottom).contains(&y)).then_some(command)
            })
    }

    pub fn update(&mut self, light: bool, content: &Content<'_>) -> Result<()> {
        let theme_changed = self.popup.light != light;
        if theme_changed {
            self.popup.light = light;
            self.popup.resize(HEIGHT)?;
            self.icons = Icons::load(&self.popup)?;
        }
        if self.refresh_content(content, theme_changed) {
            self.paint()?;
        }
        Ok(())
    }

    fn refresh_content(&mut self, content: &Content<'_>, rebuild_bitmaps: bool) -> bool {
        let title = content.title.trim();
        let artist = content.artist.trim();
        let mut changed = rebuild_bitmaps || self.playing != content.playing;
        self.playing = content.playing;
        if self.title != title {
            self.title.clear();
            self.title.push_str(title);
            changed = true;
        }
        if self.artist != artist {
            self.artist.clear();
            self.artist.push_str(artist);
            changed = true;
        }
        let cover_changed = match (&self.cover_source, content.cover) {
            (Some(current), Some(next)) => !Arc::ptr_eq(current, next),
            (None, None) => false,
            _ => true,
        };
        if cover_changed {
            self.cover_source = content.cover.cloned();
            changed = true;
            self.cover = self.decode_cover();
        } else if rebuild_bitmaps {
            self.cover = self.decode_cover();
        }
        if self.icon_source != content.icon || rebuild_bitmaps {
            self.icon_source = content.icon;
            self.app_icon = content.icon.and_then(|icon| {
                self.popup
                    .canvas
                    .cropped_icon_bitmap(icon)
                    .map(|image| image.bitmap)
                    .or_else(|_| {
                        self.popup
                            .canvas
                            .bitmap_from_icon_classified(icon)
                            .map(|(image, _)| image)
                    })
                    .ok()
            });
            changed = true;
        }
        changed
    }

    fn decode_cover(&self) -> Option<ID2D1Bitmap> {
        let cover = self.cover_source.as_ref().filter(|cover| !cover.is_empty())?;
        self.popup.canvas.bitmap_from_bytes(cover).ok()
    }

    pub fn hover(&mut self, screen: POINT) -> Result<bool> {
        let point = self.local_point(screen);
        let next = point.and_then(Self::hit);
        if next != self.hovered {
            self.hovered = next;
            self.paint()?;
        } else {
            self.popup.tick(Instant::now())?;
        }
        Ok(point.is_some())
    }

    pub fn message(&mut self, msg: &MSG, screen: POINT) -> Result<Option<Command>> {
        match msg.message {
            WM_MOUSEMOVE => {
                self.hover(screen)?;
            }
            WM_LBUTTONDOWN => {
                let hit = self.local_point(screen).and_then(Self::hit);
                self.hovered = hit;
                self.pressed = hit;
                if hit.is_some() {
                    unsafe { SetCapture(self.hwnd()) };
                }
                self.paint()?;
            }
            WM_LBUTTONUP => {
                let hit = self.local_point(screen).and_then(Self::hit);
                let clicked = self.pressed.take().filter(|pressed| Some(*pressed) == hit);
                self.hovered = hit;
                self.release_capture();
                self.paint()?;
                return Ok(clicked);
            }
            WM_CANCELMODE | WM_CAPTURECHANGED => {
                if self.pressed.take().is_some() {
                    self.release_capture();
                    self.paint()?;
                }
            }
            _ => {}
        }
        Ok(None)
    }

    fn release_capture(&self) {
        if unsafe { GetCapture() } == self.hwnd() {
            let _ = unsafe { ReleaseCapture() };
        }
    }

    fn paint(&mut self) -> Result<()> {
        self.popup.surface()?;
        let popup = &self.popup;
        let ink = popup.ink();
        let muted = popup.muted();
        let shade = if popup.light { 0 } else { 255 };
        if let Some(icon) = &self.app_icon {
            fit_bitmap(popup, icon, APP_ICON, 4.);
        } else {
            self.icons.note.draw(
                &popup.canvas,
                popup.point([23.5, 25.5]),
                popup.pixel(13.),
                rgba_color(muted),
                popup.pixel(1.15),
            );
        }
        let title = if self.title.is_empty() {
            "暂无曲目信息"
        } else {
            &self.title
        };
        let title_bounds = if self.artist.is_empty() {
            [41., 16., 174., 35.]
        } else {
            [41., 15., 174., 36.]
        };
        popup.text(title, title_bounds, ink, &self.title_font);
        if !self.artist.is_empty() {
            popup.text(
                &self.artist,
                [41., 37., 174., 54.],
                muted,
                &self.artist_font,
            );
        }

        popup.tile(
            COVER,
            9.,
            [shade, shade, shade, if popup.light { 12 } else { 19 }],
        );
        if let Some(cover) = &self.cover {
            fit_bitmap(popup, cover, COVER, 9.);
        } else {
            self.icons.note.draw(
                &popup.canvas,
                popup.point([230., 56.]),
                popup.pixel(25.),
                rgba_color(muted),
                popup.pixel(1.6),
            );
        }

        for (command, bounds) in BUTTONS {
            let [left, top, right, bottom] = bounds;
            let center = [(left + right) / 2., (top + bottom) / 2.];
            let hovered = self.hovered == Some(command);
            let opacity = if hovered && self.pressed == Some(command) {
                if popup.light { 36 } else { 44 }
            } else if hovered {
                if popup.light { 23 } else { 30 }
            } else if command == Command::Toggle {
                if popup.light { 13 } else { 19 }
            } else {
                0
            };
            if opacity > 0 {
                popup.tile(bounds, (bottom - top) / 2., [shade, shade, shade, opacity]);
            }
            let (glyph, size) = match command {
                Command::Previous => (&self.icons.previous, 14.),
                Command::Toggle if self.playing => (&self.icons.pause, 16.),
                Command::Toggle => (&self.icons.play, 16.),
                Command::Next => (&self.icons.next, 14.),
            };
            glyph.draw(
                &popup.canvas,
                popup.point(center),
                popup.pixel(size),
                rgba_color(ink),
                0.,
            );
        }
        popup.canvas.finish()?;
        self.popup.show()
    }
}

fn fit_bitmap(
    popup: &Popup,
    image: &ID2D1Bitmap,
    [left, top, right, bottom]: [f32; 4],
    radius: f32,
) {
    let size = unsafe { image.GetPixelSize() };
    let (width, height) = (size.width.max(1) as f32, size.height.max(1) as f32);
    let scale = ((right - left) / width).min((bottom - top) / height);
    let dx = (right - left - width * scale) / 2.;
    let dy = (bottom - top - height * scale) / 2.;
    popup.canvas.rounded_bitmap(
        image,
        popup.rect([left + dx, top + dy, right - dx, bottom - dy]),
        popup.pixel(radius),
    );
}
