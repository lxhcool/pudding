pub mod board;
pub mod cards;
pub mod layout;
use crate::{
    desktop::Window,
    graphics::{Drawing, color},
    shell,
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, POINT, RECT, SYSTEMTIME, WPARAM},
        Graphics::Gdi::ScreenToClient,
        System::SystemInformation::GetLocalTime,
        UI::WindowsAndMessaging::*,
    },
    core::{Result, w},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct ClockConfig {
    pub enabled: bool,
    pub size: u8,
    pub x: u16,
    pub y: u16,
}

impl Default for ClockConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            size: 1,
            x: 500,
            y: 500,
        }
    }
}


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

pub(crate) fn mini_glyph(ch: u8) -> (u8, [u8; 5]) {
    match ch {
        b'0' => (4, [6, 9, 9, 9, 6]),
        b'1' => (4, [2, 6, 2, 2, 7]),
        b'2' => (4, [14, 1, 6, 8, 15]),
        b'3' => (4, [14, 1, 6, 1, 14]),
        b'4' => (4, [9, 9, 15, 1, 1]),
        b'5' => (4, [15, 8, 14, 1, 14]),
        b'6' => (4, [6, 8, 14, 9, 6]),
        b'7' => (4, [15, 1, 2, 4, 4]),
        b'8' => (4, [6, 9, 6, 9, 6]),
        b'9' => (4, [6, 9, 7, 1, 6]),
        b'A' => (4, [6, 9, 15, 9, 9]),
        b'B' => (4, [14, 9, 14, 9, 14]),
        b'C' => (4, [7, 8, 8, 8, 7]),
        b'D' => (4, [14, 9, 9, 9, 14]),
        b'E' => (4, [15, 8, 14, 8, 15]),
        b'F' => (4, [15, 8, 14, 8, 8]),
        b'H' => (4, [9, 9, 15, 9, 9]),
        b'I' => (3, [7, 2, 2, 2, 7]),
        b'M' => (5, [17, 27, 21, 17, 17]),
        b'N' => (4, [9, 13, 11, 9, 9]),
        b'O' => (4, [6, 9, 9, 9, 6]),
        b'P' => (4, [14, 9, 14, 8, 8]),
        b'R' => (4, [14, 9, 14, 10, 9]),
        b'S' => (4, [7, 8, 6, 1, 14]),
        b'T' => (5, [31, 4, 4, 4, 4]),
        b'U' => (4, [9, 9, 9, 9, 6]),
        b'W' => (5, [17, 17, 21, 27, 17]),
        b'%' => (5, [25, 26, 4, 11, 19]),
        b'.' => (1, [0, 0, 1, 0, 0]),
        _ => (3, [0; 5]),
    }
}

pub(crate) fn mini_text_cols(text: &str) -> f32 {
    let bytes = text.as_bytes();
    bytes
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            let w = f32::from(mini_glyph(b).0);
            let gap = if i + 1 < bytes.len() { 1. } else { 0. };
            w + gap
        })
        .sum()
}

pub(crate) fn draw_mini_text(
    canvas: &Drawing,
    origin_x: f32,
    origin_y: f32,
    sub: f32,
    text: &str,
    fill: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    accent: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    shadow: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) {
    let sub_r = (sub * 0.39).max(0.65);
    let sub_shadow_off = (sub * 0.14).max(0.4);
    let mut cursor = 0.;
    for &b in text.as_bytes() {
        let (gw, rows) = mini_glyph(b);
        let dot_fill = if b == b'.' { accent } else { fill };
        let mask_top = 1u8 << (gw - 1);
        for (row, &bits) in rows.iter().enumerate() {
            for col in 0..gw {
                if bits & (mask_top >> col) != 0 {
                    let px = origin_x + (cursor + f32::from(col) + 0.5) * sub;
                    let py = origin_y + (row as f32 + 0.5) * sub;
                    canvas.tile(
                        [
                            px - sub_r,
                            py - sub_r + sub_shadow_off,
                            px + sub_r,
                            py + sub_r + sub_shadow_off,
                        ],
                        sub_r,
                        shadow,
                    );
                    canvas.tile(
                        [px - sub_r, py - sub_r, px + sub_r, py + sub_r],
                        sub_r,
                        dot_fill,
                    );
                }
            }
        }
        cursor += f32::from(gw) + 1.;
    }
}

pub fn draw(canvas: &Drawing, x: f32, y: f32, unit: f32, clock: SYSTEMTIME) -> Result<()> {
    let origin_x = x + unit;
    let origin_y = y + 2.0 * unit;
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
            [
                px - dot_r,
                py - dot_r + shadow_off,
                px + dot_r,
                py + dot_r + shadow_off,
            ],
            dot_r,
            shadow,
        );
        canvas.tile(
            [px - dot_r, py - dot_r, px + dot_r, py + dot_r],
            dot_r,
            fill,
        );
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

    // Mini dot-matrix date row: "MM.DD  DAY" centered under the time
    let weekday =
        ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"][usize::from(clock.wDayOfWeek.min(6))];
    let text = format!("{:02}.{:02} {}", clock.wMonth, clock.wDay, weekday);
    let total_cols = mini_text_cols(&text);
    let sub = unit * 0.56;
    let sub_lit = color(242, 245, 248, 224);
    let sub_shadow = color(10, 12, 16, 108);
    let sub_origin_x = x + (WIDTH * unit - total_cols * sub) * 0.5;
    let sub_origin_y = y + 11.2 * unit;
    draw_mini_text(
        canvas,
        sub_origin_x,
        sub_origin_y,
        sub,
        &text,
        sub_lit,
        accent,
        sub_shadow,
    );
    Ok(())
}

pub const WIDTH: f32 = 29.;
pub const HEIGHT: f32 = 16.;
#[derive(Clone, Copy, PartialEq)]
struct Host {
    parent: HWND,
    after: HWND,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previous_styles_keep_the_saved_size_and_position() {
        for style in 0..3 {
            let config: ClockConfig = serde_json::from_value(serde_json::json!({
                "Enabled": true, "Style": style, "Size": 2, "X": 310, "Y": 675,
            }))
            .unwrap();
            assert_eq!(
                config,
                ClockConfig {
                    enabled: true,
                    size: 2,
                    x: 310,
                    y: 675
                }
            );
            assert!(serde_json::to_value(config).unwrap().get("Style").is_none());
        }
    }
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
