use crate::{
    desktop::{self, Window},
    graphics::{self, Drawing, Glass},
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, POINT, RECT},
        Graphics::{
            DirectWrite::*,
            Dwm::{DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE},
            Gdi::{GetDC, ReleaseDC, ScreenToClient, ValidateRect},
        },
        UI::{Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
    },
    core::{PCWSTR, Result, w},
};

pub const POPUP_GAP: f64 = 8.;
pub const DARK_SURFACE_TINT: [u8; 4] = [14, 18, 22, 132];
pub const SPOTLIGHT_SURFACE_TINT: [u8; 4] = [24, 27, 35, 174];
pub const PLAIN_DARK_TOP: [u8; 4] = [26, 31, 37, 244];
pub const PLAIN_DARK_BOTTOM: [u8; 4] = [16, 20, 25, 244];
pub const PLAIN_DARK_BORDER: [u8; 4] = [212, 232, 228, 36];
pub const PLAIN_LIGHT_TOP: [u8; 4] = [248, 250, 253, 246];
pub const PLAIN_LIGHT_BOTTOM: [u8; 4] = [238, 241, 247, 246];
pub const PLAIN_LIGHT_BORDER: [u8; 4] = [0, 0, 0, 20];
const MENU_TINT: [u8; 4] = DARK_SURFACE_TINT;

static PLAIN_MODE: AtomicBool = AtomicBool::new(false);

pub fn set_plain_mode(plain: bool) {
    PLAIN_MODE.store(plain, Ordering::Relaxed);
}

pub fn plain_mode() -> bool {
    PLAIN_MODE.load(Ordering::Relaxed)
}
pub const OPEN_DURATION: Duration = Duration::from_millis(185);
pub const CLOSE_DURATION: Duration = Duration::from_millis(130);
const OPEN_OFFSET_UP: f32 = 12.;
const CLOSE_OFFSET_UP: f32 = 9.;

#[derive(Clone, Copy)]
enum MotionPhase {
    Unshown,
    Opening {
        started: Instant,
    },
    Open,
    Closing {
        started: Instant,
        from_offset: f32,
        from_alpha: f32,
    },
    Closed,
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let u = 1. - t.clamp(0., 1.);
    1. - u * u * u
}

pub fn ease_out_quad(t: f32) -> f32 {
    let u = 1. - t.clamp(0., 1.);
    1. - u * u
}

pub struct Popup {
    glass: Option<Glass>,
    background: Option<Window>,
    foreground: Window,
    pub canvas: Drawing,
    pub scale: f32,
    pub width: f32,
    pub height: f32,
    pub origin: POINT,
    pub light: bool,
    status_tint: Option<[u8; 4]>,
    embedded: bool,
    frameless: bool,
    glass_cards: Vec<([f32; 4], f32)>,
    slide_factor: f32,
    custom_radius: Option<f32>,
    motion: MotionPhase,
    shown: bool,
}

impl Popup {
    pub fn new(
        instance: HINSTANCE,
        title: PCWSTR,
        width: f32,
        height: f32,
        scale: f32,
        status_tint: Option<[u8; 4]>,
    ) -> Result<Self> {
        let (w, h) = pixels(width, height, scale);
        let radius = if status_tint.is_some() { 14. } else { 12. };
        let tint = status_tint.unwrap_or(MENU_TINT);
        let (background, glass) = if plain_mode() {
            (None, None)
        } else {
            let background = Window::new(
                instance,
                w!("Pudding Rust Popup Glass"),
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT,
            )?;
            let glass = Glass::styled(background.0, w, h, radius * scale, tint).ok();
            if glass.is_some() {
                desktop::set_u32(background.0, DWMWA_WINDOW_CORNER_PREFERENCE, 1);
                desktop::set_u32(background.0, DWMWA_BORDER_COLOR, 0xffff_fffe);
            }
            (Some(background), glass)
        };
        let foreground = Window::new(instance, title, WS_EX_LAYERED)?;
        Ok(Self {
            glass,
            background,
            foreground,
            canvas: Drawing::new(w, h)?,
            scale,
            width,
            height,
            origin: POINT::default(),
            light: false,
            status_tint,
            embedded: false,
            frameless: false,
            glass_cards: Vec::new(),
            slide_factor: 1.,
            custom_radius: None,
            motion: MotionPhase::Unshown,
            shown: false,
        })
    }

    pub fn embedded(
        instance: HINSTANCE,
        parent: HWND,
        bounds: [f32; 4],
        [width, height]: [f32; 2],
        dpi: f32,
        zoom: f32,
        light: bool,
    ) -> Result<Self> {
        let scale = dpi * ((bounds[2] - bounds[0]) / width).min(zoom);
        let (w, h) = pixels(width, height - 38., scale);
        let origin = POINT {
            x: (bounds[0] * dpi).round() as i32,
            y: (bounds[1] * dpi).round() as i32,
        };
        let foreground = Window::child(instance, parent, w!("Pudding Lighting Controls"))?;
        unsafe {
            SetWindowPos(
                foreground.0,
                None,
                origin.x,
                origin.y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
        }
        Ok(Self {
            glass: None,
            background: None,
            foreground,
            canvas: Drawing::opaque(w, h)?,
            scale,
            width,
            height,
            origin,
            light,
            status_tint: None,
            embedded: true,
            frameless: false,
            glass_cards: Vec::new(),
            slide_factor: 1.,
            custom_radius: None,
            motion: MotionPhase::Open,
            shown: true,
        })
    }

    pub fn fade_in_place(&mut self, origin: POINT) {
        self.origin = origin;
        self.slide_factor = 0.;
    }

    pub fn place_spotlight(&mut self, origin: POINT, radius: f32) -> Result<()> {
        self.origin = origin;
        self.slide_factor = -0.65;
        self.custom_radius = Some(radius);
        if let Some(glass) = &self.glass {
            let (w, h) = pixels(self.width, self.height, self.scale);
            glass.update(
                w,
                h,
                radius * self.scale,
                self.status_tint.unwrap_or(MENU_TINT),
            )?;
        }
        Ok(())
    }

    pub fn bounds(&self) -> RECT {
        let (width, height) = pixels(self.width, self.height, self.scale);
        RECT {
            left: self.origin.x, top: self.origin.y,
            right: self.origin.x + width, bottom: self.origin.y + height,
        }
    }

    pub fn place_above(&mut self, anchor: POINT, work: RECT, align_right: bool) {
        let (width, height) = pixels(self.width, self.height, self.scale);
        let desired_x = if align_right {
            anchor.x - width
        } else {
            anchor.x
        };
        self.origin = POINT {
            x: desired_x.clamp(work.left, (work.right - width).max(work.left)),
            y: (anchor.y - height).clamp(work.top, (work.bottom - height).max(work.top)),
        };
    }

    pub fn resize(&mut self, height: f32) -> Result<()> {
        let (width, pixels_high) = pixels(self.width, height, self.scale);
        self.canvas.resize(width, pixels_high)?;
        if let Some(glass) = &self.glass {
            if self.frameless {
                self.glass_cards.clear();
            } else {
                let radius = self.radius();
                glass.update(
                    width,
                    pixels_high,
                    radius * self.scale,
                    self.status_tint.unwrap_or(MENU_TINT),
                )?;
            }
        }
        self.height = height;
        Ok(())
    }

    pub fn show(&mut self) -> Result<()> {
        if self.embedded {
            let (width, height) = pixels(self.width, self.height - 38., self.scale);
            let hwnd = self.hwnd();
            unsafe {
                let dc = GetDC(Some(hwnd));
                if dc.is_invalid() {
                    return Ok(());
                }
                let result = self.canvas.blit(
                    dc,
                    RECT {
                        left: 0,
                        top: 0,
                        right: width,
                        bottom: height,
                    },
                );
                let _ = ReleaseDC(Some(hwnd), dc);
                let _ = ValidateRect(Some(hwnd), None);
                return result;
            }
        }
        let now = Instant::now();
        if matches!(self.motion, MotionPhase::Unshown) {
            self.motion = MotionPhase::Opening { started: now };
        }
        self.present(now)
    }

    pub fn begin_close(&mut self) {
        if self.embedded || matches!(self.motion, MotionPhase::Closed) {
            self.motion = MotionPhase::Closed;
            return;
        }
        if matches!(self.motion, MotionPhase::Closing { .. }) {
            return;
        }
        let now = Instant::now();
        let (from_offset, from_alpha) = self.motion_state(now);
        self.motion = MotionPhase::Closing {
            started: now,
            from_offset,
            from_alpha,
        };
        unsafe {
            let style = GetWindowLongPtrW(self.foreground.0, GWL_EXSTYLE);
            SetWindowLongPtrW(
                self.foreground.0,
                GWL_EXSTYLE,
                style | WS_EX_TRANSPARENT.0 as isize,
            );
        }
    }

    pub fn is_closed(&self) -> bool {
        matches!(self.motion, MotionPhase::Closed)
    }

    pub fn hide_for_reopen(&mut self) {
        if self.embedded {
            return;
        }
        unsafe {
            let _ = ShowWindow(self.foreground.0, SW_HIDE);
            if let Some(background) = &self.background {
                let _ = ShowWindow(background.0, SW_HIDE);
            }
        }
        self.motion = MotionPhase::Unshown;
        self.shown = false;
    }

    pub fn tick(&mut self, now: Instant) -> Result<bool> {
        if self.embedded {
            return Ok(false);
        }
        match self.motion {
            MotionPhase::Opening { .. } | MotionPhase::Closing { .. } => {
                self.present(now)?;
                Ok(matches!(
                    self.motion,
                    MotionPhase::Opening { .. } | MotionPhase::Closing { .. }
                ))
            }
            _ => Ok(false),
        }
    }

    fn motion_state(&self, now: Instant) -> (f32, f32) {
        match self.motion {
            MotionPhase::Unshown => (OPEN_OFFSET_UP, 0.),
            MotionPhase::Opening { started } => {
                let t = (now.saturating_duration_since(started).as_secs_f32()
                    / OPEN_DURATION.as_secs_f32())
                .clamp(0., 1.);
                let offset = OPEN_OFFSET_UP * (1. - ease_out_cubic(t));
                let alpha = ease_out_cubic((t / 0.72).min(1.));
                (offset, alpha)
            }
            MotionPhase::Open => (0., 1.),
            MotionPhase::Closing {
                started,
                from_offset,
                from_alpha,
            } => {
                let t = (now.saturating_duration_since(started).as_secs_f32()
                    / CLOSE_DURATION.as_secs_f32())
                .clamp(0., 1.);
                let eased = ease_out_quad(t);
                let offset = from_offset + (CLOSE_OFFSET_UP - from_offset) * eased;
                let alpha = from_alpha * (1. - eased);
                (offset, alpha)
            }
            MotionPhase::Closed => (0., 0.),
        }
    }

    fn present(&mut self, now: Instant) -> Result<()> {
        let (offset, alpha) = self.motion_state(now);
        match self.motion {
            MotionPhase::Opening { started } if now.saturating_duration_since(started) >= OPEN_DURATION => {
                self.motion = MotionPhase::Open;
            }
            MotionPhase::Closing { started, .. } if now.saturating_duration_since(started) >= CLOSE_DURATION => {
                self.motion = MotionPhase::Closed;
                if let Some(glass) = &self.glass {
                    let _ = glass.set_opacity(0.);
                }
                unsafe {
                    let _ = ShowWindow(self.foreground.0, SW_HIDE);
                    if let Some(background) = &self.background {
                        let _ = ShowWindow(background.0, SW_HIDE);
                    }
                }
                return Ok(());
            }
            MotionPhase::Closed => return Ok(()),
            _ => {}
        }

        let (offset, alpha) = if matches!(self.motion, MotionPhase::Open) {
            (0., 1.)
        } else {
            (offset, alpha)
        };
        let mut origin = self.origin;
        if self.slide_factor != 0. {
            origin.y += (offset * self.slide_factor * self.scale).round() as i32;
        }
        let alpha_byte = (alpha * 255.).round().clamp(1., 255.) as u8;
        let (width, height) = pixels(self.width, self.height, self.scale);
        if let Some(glass) = &self.glass {
            let _ = glass.set_opacity(alpha);
        }
        self.canvas
            .show_alpha(self.foreground.0, origin, None, alpha_byte)?;
        if self.glass.is_some()
            && let Some(background) = &self.background
        {
            let first = !self.shown;
            self.shown = true;
            let fg_flags = SWP_NOACTIVATE | if first { SWP_SHOWWINDOW } else { SWP_NOZORDER };
            let bg_flags = SWP_NOACTIVATE | if first { SWP_SHOWWINDOW } else { SET_WINDOW_POS_FLAGS(0) };
            unsafe {
                let mut batch = BeginDeferWindowPos(2)?;
                batch = DeferWindowPos(
                    batch,
                    self.foreground.0,
                    if first { Some(HWND_TOPMOST) } else { None },
                    origin.x,
                    origin.y,
                    width,
                    height,
                    fg_flags,
                )?;
                batch = DeferWindowPos(
                    batch,
                    background.0,
                    Some(self.foreground.0),
                    origin.x,
                    origin.y,
                    width,
                    height,
                    bg_flags,
                )?;
                return EndDeferWindowPos(batch);
            }
        }
        self.shown = true;
        self.foreground.place(origin, width, height, HWND_TOPMOST)
    }

    pub fn hwnd(&self) -> HWND {
        self.foreground.0
    }

    pub fn focus_text(&self) -> HWND {
        unsafe {
            let hwnd = self.hwnd();
            if self.embedded {
                let _ = SetFocus(Some(hwnd));
                return GetForegroundWindow();
            }
            let previous = GetForegroundWindow();
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style & !(WS_EX_NOACTIVATE.0 as isize));
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
            previous
        }
    }

    pub fn end_text_focus(&self, previous: HWND) {
        unsafe {
            let hwnd = self.hwnd();
            if self.embedded {
                if let Ok(parent) = GetParent(hwnd) {
                    let _ = SetFocus(Some(parent));
                }
                return;
            }
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as isize);
            if GetForegroundWindow() == hwnd && IsWindow(Some(previous)).as_bool() {
                let _ = SetForegroundWindow(previous);
            }
        }
    }

    pub fn local(&self, point: POINT) -> Option<(f32, f32)> {
        let (x, y) = self.client(point);
        ((0. ..self.width).contains(&x) && (self.top()..self.height).contains(&y)).then_some((x, y))
    }

    pub fn client(&self, mut point: POINT) -> (f32, f32) {
        if self.embedded {
            unsafe {
                let _ = ScreenToClient(self.hwnd(), &mut point);
            }
        } else {
            point.x -= self.origin.x;
            point.y -= self.origin.y;
        }
        (
            point.x as f32 / self.scale,
            point.y as f32 / self.scale + self.top(),
        )
    }

    pub fn pixel(&self, v: f32) -> f32 {
        v * self.scale
    }

    pub fn rect(&self, bounds: [f32; 4]) -> [f32; 4] {
        [
            self.pixel(bounds[0]),
            self.pixel(bounds[1] - self.top()),
            self.pixel(bounds[2]),
            self.pixel(bounds[3] - self.top()),
        ]
    }

    pub fn top(&self) -> f32 {
        if self.embedded { 38. } else { 0. }
    }
    pub fn is_embedded(&self) -> bool {
        self.embedded
    }
    pub fn point(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [self.pixel(x), self.pixel(y - self.top())]
    }

    fn radius(&self) -> f32 {
        self.custom_radius
            .unwrap_or(if self.status_tint.is_some() { 14. } else { 12. })
    }

    pub fn set_radius(&mut self, radius: f32) {
        self.custom_radius = Some(radius);
        if !self.frameless
            && let Some(glass) = &self.glass
        {
            let (width, height) = pixels(self.width, self.height, self.scale);
            let _ = glass.update(
                width,
                height,
                radius * self.scale,
                self.status_tint.unwrap_or(MENU_TINT),
            );
        }
    }

    pub fn has_glass(&self) -> bool {
        self.glass.is_some()
    }

    pub fn set_frameless(&mut self, frameless: bool) {
        if self.frameless != frameless {
            self.frameless = frameless;
            self.glass_cards.clear();
            if !frameless
                && let Some(glass) = &self.glass
            {
                let (width, height) = pixels(self.width, self.height, self.scale);
                let _ = glass.update(
                    width,
                    height,
                    self.radius() * self.scale,
                    self.status_tint.unwrap_or(MENU_TINT),
                );
            }
        }
    }

    pub fn set_glass_cards(&mut self, cards: &[([f32; 4], f32)], tint: [u8; 4]) {
        if !self.frameless {
            return;
        }
        let px: Vec<([f32; 4], f32)> = cards
            .iter()
            .map(|&(bounds, radius)| (self.rect(bounds), self.pixel(radius)))
            .collect();
        if self.glass_cards == px {
            return;
        }
        if let Some(glass) = &self.glass {
            let (width, height) = pixels(self.width, self.height, self.scale);
            let _ = glass.update_cards(width, height, &px, tint);
        }
        self.glass_cards = px;
    }

    pub fn surface(&mut self) -> Result<()> {
        self.canvas.begin(None, graphics::color(0, 0, 0, 0))?;
        if self.frameless {
            return Ok(());
        }
        let radius = self.radius();
        let w = self.pixel(self.width);
        let h = self.pixel(self.height);
        let r = self.pixel(radius);
        if self.glass.is_none() {
            let (top, bottom) = if self.light {
                (PLAIN_LIGHT_TOP, PLAIN_LIGHT_BOTTOM)
            } else {
                (PLAIN_DARK_TOP, PLAIN_DARK_BOTTOM)
            };
            let brush = self.canvas.gradient(0., h, &[(0., top), (1., bottom)])?;
            self.canvas.fill_gradient([0., 0., w, h], r, &brush);
            let sheen_stops = if self.light {
                [
                    (0., [255, 255, 255, 46]),
                    (0.32, [255, 255, 255, 10]),
                    (1., [0, 0, 0, 4]),
                ]
            } else {
                [
                    (0., [228, 248, 238, 12]),
                    (0.35, [228, 248, 238, 2]),
                    (1., [0, 0, 0, 14]),
                ]
            };
            let sheen = self.canvas.gradient(0., h, &sheen_stops)?;
            self.canvas.fill_gradient([0., 0., w, h], r, &sheen);
            let border_stops = if self.light {
                [
                    (0., [255, 255, 255, 120]),
                    (0.45, PLAIN_LIGHT_BORDER),
                    (1., [0, 0, 0, 26]),
                ]
            } else {
                [
                    (0., [243, 255, 249, 58]),
                    (0.45, [191, 212, 213, 34]),
                    (1., [230, 250, 240, 24]),
                ]
            };
            let border = self.canvas.gradient(0., h, &border_stops)?;
            self.canvas.outline(
                [0.5, 0.5, w - 0.5, h - 0.5],
                (r - 0.5).max(0.),
                1.,
                &border,
            );
            return Ok(());
        }
        self.canvas.tile(
            self.rect([0., 0., self.width, self.height]),
            r,
            graphics::rgba_color([0, 0, 0, 1]),
        );
        let sheen_stops = if self.light {
            [
                (0., [255, 255, 255, 54]),
                (0.38, [255, 255, 255, 16]),
                (1., [255, 255, 255, 6]),
            ]
        } else {
            [
                (0., [228, 248, 238, 12]),
                (0.35, [228, 248, 238, 2]),
                (1., [0, 0, 0, 14]),
            ]
        };
        let sheen = self.canvas.gradient(0., h, &sheen_stops)?;
        self.canvas.fill_gradient([0., 0., w, h], r, &sheen);
        let stops = if self.light {
            [
                (0., [255, 255, 255, 92]),
                (0.45, [255, 255, 255, 42]),
                (1., [255, 255, 255, 54]),
            ]
        } else {
            [
                (0., [243, 255, 249, 58]),
                (0.45, [191, 212, 213, 34]),
                (1., [230, 250, 240, 24]),
            ]
        };
        let border = self.canvas.gradient(0., h, &stops)?;
        self.canvas.outline(
            [0.5, 0.5, w - 0.5, h - 0.5],
            (r - 0.5).max(0.),
            1.,
            &border,
        );
        Ok(())
    }

    pub fn tile(&self, bounds: [f32; 4], radius: f32, rgba: [u8; 4]) {
        self.canvas.tile(
            self.rect(bounds),
            self.pixel(radius),
            graphics::rgba_color(rgba),
        );
    }

    pub fn stroke(&self, bounds: [f32; 4], radius: f32, rgba: [u8; 4]) {
        let [left, top, right, bottom] = bounds;
        self.canvas.stroke(
            self.rect([left + 0.5, top + 0.5, right - 0.5, bottom - 0.5]),
            self.pixel((radius - 0.5).max(0.)),
            self.scale,
            graphics::rgba_color(rgba),
        );
    }

    pub fn text(&self, value: &str, bounds: [f32; 4], rgba: [u8; 4], font: &IDWriteTextFormat) {
        let text: Vec<_> = value.encode_utf16().collect();
        self.canvas
            .formatted_text(&text, self.rect(bounds), graphics::rgba_color(rgba), font);
    }

    pub fn ink(&self) -> [u8; 4] {
        if self.light {
            [32, 36, 44, 255]
        } else {
            [244, 245, 247, 255]
        }
    }

    pub fn muted(&self) -> [u8; 4] {
        if self.light {
            [85, 93, 108, 255]
        } else {
            [168, 172, 181, 255]
        }
    }

    pub fn hover(&self) -> [u8; 4] {
        if self.light {
            [0, 0, 0, 20]
        } else {
            [255, 255, 255, 28]
        }
    }
}

pub fn font(size: f32, scale: f32, weight: DWRITE_FONT_WEIGHT) -> Result<IDWriteTextFormat> {
    font_named(None, size, scale, weight)
}

pub fn ui_font(size: f32, scale: f32, weight: DWRITE_FONT_WEIGHT) -> Result<IDWriteTextFormat> {
    font_named(Some("Microsoft YaHei UI"), size, scale, weight)
}

pub fn font_named(
    family: Option<&str>,
    size: f32,
    scale: f32,
    weight: DWRITE_FONT_WEIGHT,
) -> Result<IDWriteTextFormat> {
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let custom = family.map(str::trim).filter(|s| !s.is_empty()).map(windows::core::HSTRING::from);
        let format = factory.CreateTextFormat(
            custom.as_ref().map_or(w!("Segoe UI"), |s| PCWSTR(s.as_ptr())),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size * scale,
            w!("zh-CN"),
        )?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let ellipsis = factory.CreateEllipsisTrimmingSign(&format)?;
        format.SetTrimming(
            &DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            },
            &ellipsis,
        )?;
        Ok(format)
    }
}

fn pixels(width: f32, height: f32, scale: f32) -> (i32, i32) {
    (
        (width * scale).round().max(1.) as i32,
        (height * scale).round().max(1.) as i32,
    )
}
