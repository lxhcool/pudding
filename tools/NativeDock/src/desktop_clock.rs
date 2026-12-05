use crate::{
    desktop::Window,
    graphics::{Drawing, color},
    popup, shell,
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, POINT, RECT, SYSTEMTIME, WPARAM},
        Graphics::{
            DirectWrite::{
                DWRITE_FONT_WEIGHT_LIGHT, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            },
            Gdi::ScreenToClient,
        },
        System::SystemInformation::GetLocalTime,
        UI::WindowsAndMessaging::*,
    },
    core::{Result, w},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct ClockConfig {
    pub enabled: bool,
    pub style: u8,
    pub size: u8,
    pub x: u16,
    pub y: u16,
}

impl Default for ClockConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            style: 0,
            size: 1,
            x: 500,
            y: 180,
        }
    }
}

impl ClockConfig {
    pub fn unit(self) -> f32 {
        [7.5, 10., 14.][usize::from(self.size.min(2))]
    }
}

// Each stroke cell is itself a 3-by-3 matrix of individual square dots.
const DIGITS: [[u8; 7]; 10] = [
    [14, 17, 19, 21, 25, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
    [14, 17, 1, 2, 4, 8, 31],
    [30, 1, 1, 14, 1, 1, 30],
    [2, 6, 10, 18, 31, 2, 2],
    [31, 16, 16, 30, 1, 1, 30],
    [6, 8, 16, 30, 17, 17, 14],
    [31, 1, 2, 4, 8, 8, 8],
    [14, 17, 17, 14, 17, 17, 14],
    [14, 17, 17, 15, 1, 2, 12],
];

fn draw_soft_text(
    canvas: &Drawing,
    text: &[u16],
    bounds: [f32; 4],
    font: &windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
    unit: f32,
    ink: [u8; 4],
) {
    let s1 = (unit * 0.22).max(0.8);
    let s2 = (unit * 0.11).max(0.45);
    for (dx, dy, alpha) in [
        (0., s1, 38u8),
        (s2, s2, 62u8),
        (-s2 * 0.5, s2, 42u8),
    ] {
        canvas.formatted_text(
            text,
            [bounds[0] + dx, bounds[1] + dy, bounds[2] + dx, bounds[3] + dy],
            color(8, 10, 14, alpha),
            font,
        );
    }
    canvas.formatted_text(text, bounds, crate::graphics::rgba_color(ink), font);
}

fn draw_colon(canvas: &Drawing, cx: f32, cy: f32, spacing: f32, radius: f32, ink: [u8; 4], shadow: bool) {
    for dy in [-spacing, spacing] {
        let y = cy + dy;
        if shadow {
            let off = (radius * 0.35).max(0.6);
            canvas.tile(
                [cx - radius, y - radius + off, cx + radius, y + radius + off],
                radius,
                color(8, 10, 14, 96),
            );
        }
        canvas.tile(
            [cx - radius, y - radius, cx + radius, y + radius],
            radius,
            crate::graphics::rgba_color(ink),
        );
    }
}

fn date_text(clock: SYSTEMTIME, full_weekday: bool) -> Vec<u16> {
    let weekday = ["日", "一", "二", "三", "四", "五", "六"][usize::from(clock.wDayOfWeek)];
    let text = if full_weekday {
        format!("{}月{}日 · 星期{}", clock.wMonth, clock.wDay, weekday)
    } else {
        format!("{}月{}日 · 周{}", clock.wMonth, clock.wDay, weekday)
    };
    text.encode_utf16().collect()
}

fn draw_minimal(canvas: &Drawing, x: f32, y: f32, unit: f32, clock: SYSTEMTIME) -> Result<()> {
    let w = WIDTH * unit;
    let cx = x + w * 0.5;
    let date = date_text(clock, false);
    let date_font = popup::font(2.15 * unit, 1., DWRITE_FONT_WEIGHT_MEDIUM)?;
    unsafe { date_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
    draw_soft_text(
        canvas,
        &date,
        [x, y + 1.0 * unit, x + w, y + 4.1 * unit],
        &date_font,
        unit,
        [248, 249, 251, 224],
    );

    let hour: Vec<_> = format!("{:02}", clock.wHour).encode_utf16().collect();
    let minute: Vec<_> = format!("{:02}", clock.wMinute).encode_utf16().collect();
    let time_font_l = popup::font(9.6 * unit, 1., DWRITE_FONT_WEIGHT_LIGHT)?;
    let time_font_r = popup::font(9.6 * unit, 1., DWRITE_FONT_WEIGHT_LIGHT)?;
    unsafe {
        time_font_l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
        time_font_r.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
    }
    let gap = 1.35 * unit;
    let top = y + 3.6 * unit;
    let bottom = y + 14.8 * unit;
    draw_soft_text(
        canvas,
        &hour,
        [x, top, cx - gap, bottom],
        &time_font_l,
        unit,
        [253, 253, 252, 252],
    );
    draw_soft_text(
        canvas,
        &minute,
        [cx + gap, top, x + w, bottom],
        &time_font_r,
        unit,
        [253, 253, 252, 252],
    );
    draw_colon(
        canvas,
        cx,
        (top + bottom) * 0.5 + 0.15 * unit,
        1.75 * unit,
        0.46 * unit,
        [252, 252, 250, 212],
        true,
    );
    Ok(())
}

fn draw_glass(canvas: &Drawing, x: f32, y: f32, unit: f32, clock: SYSTEMTIME) -> Result<()> {
    let card = [
        x + 0.8 * unit,
        y + 0.9 * unit,
        x + (WIDTH - 0.8) * unit,
        y + (HEIGHT - 0.9) * unit,
    ];
    let radius = 2.6 * unit;
    let shadow_off = (unit * 0.35).max(1.);
    canvas.tile(
        [
            card[0],
            card[1] + shadow_off,
            card[2],
            card[3] + shadow_off,
        ],
        radius,
        color(0, 0, 0, 62),
    );
    canvas.tile(card, radius, color(20, 24, 28, 168));

    let sheen = canvas.gradient_between(
        [card[0], card[1]],
        [card[0], card[3]],
        &[
            (0., [255, 255, 255, 34]),
            (0.38, [255, 255, 255, 8]),
            (1., [0, 0, 0, 24]),
        ],
    )?;
    canvas.fill_gradient(card, radius, &sheen);

    let border = canvas.gradient_between(
        [card[0], card[1]],
        [card[0], card[3]],
        &[
            (0., [255, 255, 255, 76]),
            (0.5, [255, 255, 255, 24]),
            (1., [255, 255, 255, 36]),
        ],
    )?;
    let stroke_w = (unit * 0.1).max(0.8);
    canvas.outline(
        [
            card[0] + stroke_w * 0.5,
            card[1] + stroke_w * 0.5,
            card[2] - stroke_w * 0.5,
            card[3] - stroke_w * 0.5,
        ],
        (radius - stroke_w * 0.5).max(0.),
        stroke_w,
        &border,
    );

    let cx = (card[0] + card[2]) * 0.5;
    let hour: Vec<_> = format!("{:02}", clock.wHour).encode_utf16().collect();
    let minute: Vec<_> = format!("{:02}", clock.wMinute).encode_utf16().collect();
    let time_font_l = popup::font(7.8 * unit, 1., DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
    let time_font_r = popup::font(7.8 * unit, 1., DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
    unsafe {
        time_font_l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
        time_font_r.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
    }
    let gap = 1.15 * unit;
    let top = card[1] + 0.6 * unit;
    let bottom = card[1] + 9.8 * unit;
    canvas.formatted_text(&hour, [card[0], top, cx - gap, bottom], color(250, 251, 252, 252), &time_font_l);
    canvas.formatted_text(&minute, [cx + gap, top, card[2], bottom], color(250, 251, 252, 252), &time_font_r);
    draw_colon(
        canvas,
        cx,
        (top + bottom) * 0.5 + 0.1 * unit,
        1.45 * unit,
        0.4 * unit,
        [52, 211, 153, 245],
        false,
    );

    let div_y = card[1] + 10.1 * unit;
    canvas.tile(
        [
            card[0] + 2.4 * unit,
            div_y,
            card[2] - 2.4 * unit,
            div_y + (unit * 0.08).max(0.6),
        ],
        0.,
        color(255, 255, 255, 22),
    );

    let date = date_text(clock, true);
    let date_font = popup::font(1.95 * unit, 1., DWRITE_FONT_WEIGHT_MEDIUM)?;
    unsafe { date_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
    canvas.formatted_text(
        &date,
        [card[0] + 1.2 * unit, div_y + 0.5 * unit, card[2] - 1.2 * unit, card[3] - 0.5 * unit],
        color(228, 233, 240, 225),
        &date_font,
    );
    Ok(())
}

fn draw_matrix(canvas: &Drawing, x: f32, y: f32, unit: f32, clock: SYSTEMTIME) -> Result<()> {
    let origin_x = x + unit;
    let origin_y = y + 1.2 * unit;
    let dot_r = (unit * 0.38).max(0.9);
    let shadow_off = (unit * 0.12).max(0.5);
    let unlit = color(255, 255, 255, 22);
    let unlit_shadow = color(0, 0, 0, 26);
    let lit = color(252, 252, 250, 255);
    let lit_shadow = color(10, 12, 16, 118);
    let accent = color(52, 211, 153, 242);

    let dot = |cx: f32, cy: f32, fill, shadow| {
        let px = origin_x + (cx + 0.5) * unit;
        let py = origin_y + (cy + 0.5) * unit;
        canvas.tile(
            [px - dot_r, py - dot_r + shadow_off, px + dot_r, py + dot_r + shadow_off],
            dot_r,
            shadow,
        );
        canvas.tile([px - dot_r, py - dot_r, px + dot_r, py + dot_r], dot_r, fill);
    };

    for (offset, digit) in [
        (0., clock.wHour / 10),
        (6.5, clock.wHour % 10),
        (15.5, clock.wMinute / 10),
        (22., clock.wMinute % 10),
    ] {
        for (row, bits) in DIGITS[digit as usize].iter().enumerate() {
            for col in 0..5 {
                let on = bits & (16 >> col) != 0;
                dot(
                    offset + col as f32,
                    row as f32,
                    if on { lit } else { unlit },
                    if on { lit_shadow } else { unlit_shadow },
                );
            }
        }
    }
    for row in [2., 4.] {
        dot(13., row, accent, lit_shadow);
    }

    let pill = [
        x + 5.2 * unit,
        y + 10.6 * unit,
        x + (WIDTH - 5.2) * unit,
        y + 14.3 * unit,
    ];
    let pill_r = (pill[3] - pill[1]) * 0.5;
    canvas.tile(pill, pill_r, color(18, 22, 26, 124));
    canvas.stroke(
        pill,
        pill_r,
        (unit * 0.08).max(0.6),
        color(255, 255, 255, 32),
    );
    let date = date_text(clock, false);
    let font = popup::font(1.95 * unit, 1., DWRITE_FONT_WEIGHT_MEDIUM)?;
    unsafe { font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
    canvas.formatted_text(&date, pill, color(245, 247, 250, 236), &font);
    Ok(())
}

pub const WIDTH: f32 = 29.;
pub const HEIGHT: f32 = 16.;

pub fn draw(canvas: &Drawing, x: f32, y: f32, unit: f32, style: u8, clock: SYSTEMTIME) -> Result<()> {
    match style {
        1 => draw_glass(canvas, x, y, unit, clock),
        2 => draw_matrix(canvas, x, y, unit, clock),
        _ => draw_minimal(canvas, x, y, unit, clock),
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Host {
    parent: HWND,
    after: HWND,
}

fn desktop_host(shell_request: &mut HWND, screen: RECT) -> Option<Host> {
    unsafe {
        let shell_window = GetShellWindow();
        let pid = shell::window_owner(shell_window);
        if pid == 0 {
            return None;
        }
        let view = |h| FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).ok();
        let mut root = shell_window;
        let icons = if let Some(v) = view(root) {
            v
        } else {
            let mut next = None;
            loop {
                root = FindWindowExW(None, next, w!("WorkerW"), None).ok()?;
                if shell::window_owner(root) == pid
                    && let Some(v) = view(root)
                {
                    break v;
                }
                next = Some(root);
            }
        };
        // Raised desktop: wallpaper and icons are sibling children of Progman.
        if FindWindowExW(Some(root), None, w!("WorkerW"), None).is_ok() {
            return Some(Host {
                parent: root,
                after: icons,
            });
        }
        // Classic desktop: the wallpaper has a separate Explorer window below the icon host.
        let mut after = Some(root);
        while let Ok(worker) = FindWindowExW(None, after, w!("WorkerW"), None) {
            let mut r = RECT::default();
            if IsWindowVisible(worker).as_bool()
                && shell::window_owner(worker) == pid
                && GetWindowRect(worker, &mut r).is_ok()
                && r.left <= screen.left
                && r.top <= screen.top
                && r.right >= screen.right
                && r.bottom >= screen.bottom
            {
                return Some(Host {
                    parent: worker,
                    after: HWND_TOP,
                });
            }
            after = Some(worker);
        }
        if *shell_request != shell_window {
            *shell_request = shell_window;
            // Ask Explorer to create its wallpaper layer if no wallpaper app has done so.
            let _ = SendMessageTimeoutW(
                shell_window,
                0x052c,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                120,
                None,
            );
        }
        Some(Host {
            parent: root,
            after: icons,
        })
    }
}

#[derive(PartialEq)]
struct Frame {
    config: ClockConfig,
    bounds: RECT,
    minute: [u16; 5],
}

#[derive(Default)]
pub struct DesktopClock {
    window: Option<(Window, Host)>,
    last: Option<Frame>,
    next_check: Option<Instant>,
    requested_shell: HWND,
}

impl DesktopClock {
    pub fn poll(&mut self, instance: HINSTANCE, config: ClockConfig, now: Instant) {
        if !config.enabled {
            self.window = None;
            self.last = None;
            self.next_check = None;
            return;
        }
        if self.next_check.is_some_and(|next| now < next)
            && self
                .last
                .as_ref()
                .is_none_or(|frame| frame.config == config)
        {
            return;
        }
        self.next_check = Some(now + Duration::from_secs(1));
        if self.update(instance, config).is_err() {
            self.window = None;
            self.last = None;
        }
    }

    fn update(&mut self, instance: HINSTANCE, config: ClockConfig) -> Result<()> {
        let (work, screen, scale) = crate::appearance_preview::display_info();
        let Some(host) = desktop_host(&mut self.requested_shell, screen) else {
            self.window = None;
            self.last = None;
            return Ok(());
        };
        if !self
            .window
            .as_ref()
            .is_some_and(|(w, h)| *h == host && unsafe { IsWindow(Some(w.0)).as_bool() })
        {
            let window = Window::child_with_style(
                instance,
                host.parent,
                w!("Pudding Desktop Clock"),
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW,
            )?;
            self.window = Some((window, host));
            self.last = None;
        }
        let hwnd = self.window.as_ref().unwrap().0.0;
        let unit = config.unit() * scale as f32;
        let (width, height) = (
            (WIDTH * unit).round() as i32,
            (HEIGHT * unit).round() as i32,
        );
        let position = |start: i32, end: i32, size: i32, ratio: u16| {
            start
                + (i64::from((end - start - size).max(0)) * i64::from(ratio.min(1000)) / 1000)
                    as i32
        };
        let mut origin = POINT {
            x: position(work.left, work.right, width, config.x),
            y: position(work.top, work.bottom, height, config.y),
        };
        unsafe { ScreenToClient(host.parent, &mut origin).ok()? };
        let bounds = RECT {
            left: origin.x,
            top: origin.y,
            right: origin.x + width,
            bottom: origin.y + height,
        };
        let clock = unsafe { GetLocalTime() };
        let frame = Frame {
            config,
            bounds,
            minute: [
                clock.wYear,
                clock.wMonth,
                clock.wDay,
                clock.wHour,
                clock.wMinute,
            ],
        };
        if self.last.as_ref() == Some(&frame) {
            return Ok(());
        }

        let mut canvas = Drawing::new(width, height)?;
        canvas.begin(None, color(0, 0, 0, 0))?;
        draw(&canvas, 0., 0., unit, config.style, clock)?;
        canvas.finish()?;
        canvas.show(hwnd, origin, None)?;
        if self
            .last
            .as_ref()
            .is_none_or(|previous| previous.bounds != bounds)
        {
            let order = if self.last.is_some() {
                SWP_NOZORDER
            } else {
                SWP_SHOWWINDOW
            };
            unsafe {
                SetWindowPos(
                    hwnd,
                    Some(host.after),
                    origin.x,
                    origin.y,
                    width,
                    height,
                    SWP_NOACTIVATE | order,
                )?
            };
        }
        self.last = Some(frame);
        Ok(())
    }
}
