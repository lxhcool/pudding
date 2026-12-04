use crate::{
    popup::{self, Popup},
    shell::{self, Indicator, Tile},
    status_panels::{NoticeKey, NoticeStatus},
    unread_badge::{self, WeChatBadge},
};
use std::{collections::HashSet, time::Instant};
use windows::{
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::{
            Direct2D::ID2D1Bitmap,
            DirectWrite::{
                DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER, IDWriteTextFormat,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
            WindowsAndMessaging::{
                HICON, WM_CANCELMODE, WM_CAPTURECHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP,
            },
        },
    },
    core::{Result, w},
};

const WIDTH: f32 = 286.;
const HEIGHT: f32 = 96.;
const ICON: [f32; 4] = [14., 14., 50., 50.];
const MESSAGE: [f32; 4] = [6., 6., 280., 60.];
const OPEN_HINT: [f32; 4] = [14., 67., 184., 89.];
const OPEN_FOOTER: [f32; 4] = [6., 65., 190., 90.];
const LATER: [f32; 4] = [198., 67., 274., 89.];
const UNREAD_DOT_COLOR: [u8; 4] = [249, 75, 93, 255];
const UNREAD_BADGE_COLOR: [u8; 4] = [249, 75, 93, 236];

#[derive(Clone, Copy)]
pub struct Attention<'a> {
    title: Option<&'a str>,
    notification_count: Option<usize>,
}

pub fn attention<'a>(
    tile: &Tile,
    notices: &'a NoticeStatus,
    seen: &HashSet<NoticeKey>,
    wechat: &WeChatBadge,
    flashing: &HashSet<usize>,
) -> Option<Attention<'a>> {
    if matches!(
        tile.app.id.as_str(),
        shell::SETTINGS_ID | shell::RECYCLE_ID | shell::OVERFLOW_ID
    ) {
        return None;
    }
    let messenger = unread_badge::is_messenger(tile);
    let (count, title) = notices.for_tile(tile, messenger, seen);
    let wechat_unread = wechat.unread_for(tile);
    if wechat_unread == Some(true) {
        return Some(Attention {
            title,
            notification_count: None,
        });
    }
    if count > 0 {
        return Some(Attention {
            title,
            notification_count: Some(count),
        });
    }
    (messenger
        && wechat_unread != Some(false)
        && tile.indicator != Indicator::Active
        && tile
            .windows
            .iter()
            .any(|win| flashing.contains(&(win.handle.0 as usize))))
    .then_some(Attention {
        title: None,
        notification_count: None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Later,
    Open,
}

pub struct NoticePreview {
    pub app_id: String,
    popup: Popup,
    name: String,
    icon: Option<ID2D1Bitmap>,
    heading: IDWriteTextFormat,
    detail: IDWriteTextFormat,
    hint: IDWriteTextFormat,
    action_font: IDWriteTextFormat,
    badge_font: IDWriteTextFormat,
    title: String,
    count: Option<usize>,
    hovered: Option<Action>,
    pressed: Option<Action>,
}

impl NoticePreview {
    pub fn show(
        anchor: POINT,
        work: RECT,
        scale: f64,
        light: bool,
        tile: &Tile,
        icon: Option<HICON>,
        unread: Attention<'_>,
    ) -> Result<Self> {
        let scale = (scale as f32)
            .min((work.right - work.left).max(1) as f32 / WIDTH)
            .min((anchor.y.min(work.bottom) - work.top).max(1) as f32 / HEIGHT);
        let origin = POINT {
            x: anchor.x - (WIDTH * scale / 2.).round() as i32,
            y: anchor.y,
        };
        let instance = unsafe { GetModuleHandleW(None)? }.into();
        let mut popup = Popup::new(
            instance,
            w!("Pudding 消息预览"),
            WIDTH,
            HEIGHT,
            scale,
            light,
            None,
        )?;
        popup.place_above(origin, work, false);
        let icon = icon.and_then(|icon| {
            popup
                .canvas
                .cropped_icon_bitmap(icon)
                .map(|image| image.bitmap)
                .or_else(|_| {
                    popup
                        .canvas
                        .bitmap_from_icon_classified(icon)
                        .map(|(image, _)| image)
                })
                .ok()
        });
        let action_font = popup::font(11., scale, DWRITE_FONT_WEIGHT_MEDIUM)?;
        unsafe { action_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
        let badge_font = popup::font(10.5, scale, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        unsafe { badge_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
        let mut panel = Self {
            app_id: tile.app.id.clone(),
            popup,
            name: tile.app.name.clone(),
            icon,
            heading: popup::font(13.5, scale, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
            detail: popup::font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?,
            hint: popup::font(11., scale, DWRITE_FONT_WEIGHT_NORMAL)?,
            action_font,
            badge_font,
            title: Self::subtitle(unread).into(),
            count: unread.notification_count,
            hovered: None,
            pressed: None,
        };
        panel.paint()?;
        Ok(panel)
    }

    fn subtitle(unread: Attention<'_>) -> &str {
        unread
            .title
            .filter(|title| !title.trim().is_empty())
            .unwrap_or(if unread.notification_count.is_some() {
                "有新通知"
            } else {
                "有未读消息"
            })
    }

    pub fn update(&mut self, unread: Attention<'_>) -> Result<()> {
        let title = Self::subtitle(unread);
        if self.title != title || self.count != unread.notification_count {
            self.title = title.into();
            self.count = unread.notification_count;
            self.paint()?;
        }
        Ok(())
    }

    pub fn hwnd(&self) -> HWND {
        self.popup.hwnd()
    }

    fn target((x, y): (f32, f32)) -> Option<Action> {
        [
            (MESSAGE, Action::Open),
            (OPEN_FOOTER, Action::Open),
            (LATER, Action::Later),
        ]
        .into_iter()
        .find_map(|([left, top, right, bottom], action)| {
            ((left..right).contains(&x) && (top..bottom).contains(&y)).then_some(action)
        })
    }

    pub fn hover(&mut self, point: POINT, now: Instant) -> Result<bool> {
        self.popup.tick(now)?;
        let local = self.popup.local(point);
        let hovered = local.and_then(Self::target);
        if self.hovered != hovered {
            self.hovered = hovered;
            self.paint()?;
        }
        Ok(local.is_some())
    }

    pub fn action(&mut self, message: u32, point: POINT) -> Result<Option<Action>> {
        match message {
            WM_LBUTTONDOWN => {
                self.pressed = self.popup.local(point).and_then(Self::target);
                if self.pressed.is_some() {
                    unsafe { SetCapture(self.hwnd()) };
                    self.paint()?;
                }
            }
            WM_LBUTTONUP => {
                let target = self.popup.local(point).and_then(Self::target);
                let pressed = self.pressed.take();
                self.release_capture();
                if pressed.is_some() {
                    self.paint()?;
                }
                return Ok(pressed.filter(|action| Some(*action) == target));
            }
            WM_CANCELMODE | WM_CAPTURECHANGED if self.pressed.take().is_some() => {
                self.release_capture();
                self.paint()?;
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

        let open_hovered = self.hovered == Some(Action::Open);
        let open_pressed = self.pressed == Some(Action::Open);
        if open_hovered || open_pressed {
            let fill_alpha = if open_pressed {
                if popup.light { 28 } else { 36 }
            } else if popup.light {
                16
            } else {
                22
            };
            let stroke_alpha = if popup.light { 22 } else { 30 };
            popup.tile(MESSAGE, 9., [shade, shade, shade, fill_alpha]);
            popup.stroke(MESSAGE, 9., [shade, shade, shade, stroke_alpha]);
        }

        if let Some(icon) = &self.icon {
            fit_bitmap(popup, icon, ICON, 9.);
        } else {
            popup.tile(
                ICON,
                9.,
                [shade, shade, shade, if popup.light { 16 } else { 22 }],
            );
            let initial = self.name.chars().next().unwrap_or('•');
            popup.text(
                initial.encode_utf8(&mut [0; 4]),
                ICON,
                ink,
                &self.action_font,
            );
        }

        let title_end = if self.count.is_some() { 236. } else { 272. };
        popup.text(&self.name, [60., 14., title_end, 33.], ink, &self.heading);
        if let Some(count) = self.count {
            let label = if count > 99 {
                "99+".into()
            } else {
                count.to_string()
            };
            let badge_width = match label.len() {
                1 => 20.,
                2 => 26.,
                _ => 32.,
            };
            let badge = [272. - badge_width, 15., 272., 32.];
            popup.tile(badge, 8.5, UNREAD_BADGE_COLOR);
            popup.text(&label, badge, [255, 255, 255, 255], &self.badge_font);
            popup.text(&self.title, [60., 34., 272., 51.], muted, &self.detail);
        } else {
            popup.tile([60., 39.5, 66., 45.5], 3., UNREAD_DOT_COLOR);
            popup.text(&self.title, [72., 34., 272., 51.], muted, &self.detail);
        }

        let divider = if popup.light {
            [0, 0, 0, 16]
        } else {
            [255, 255, 255, 18]
        };
        popup.tile([14., 62., 272., 63.], 0.5, divider);

        let hint_color = if open_hovered || open_pressed {
            ink
        } else if popup.light {
            [96, 104, 118, 220]
        } else {
            [156, 162, 174, 210]
        };
        popup.text("点击查看 ›", OPEN_HINT, hint_color, &self.hint);

        let later_hovered = self.hovered == Some(Action::Later);
        let later_pressed = self.pressed == Some(Action::Later);
        let later_active = later_hovered || later_pressed;
        let later_bg = if later_pressed {
            [shade, shade, shade, if popup.light { 30 } else { 38 }]
        } else if later_hovered {
            [shade, shade, shade, if popup.light { 20 } else { 28 }]
        } else {
            [shade, shade, shade, if popup.light { 10 } else { 14 }]
        };
        let later_border = if later_active {
            [shade, shade, shade, if popup.light { 30 } else { 42 }]
        } else {
            [shade, shade, shade, if popup.light { 16 } else { 22 }]
        };
        popup.tile(LATER, 7.5, later_bg);
        popup.stroke(LATER, 7.5, later_border);
        let later_text = if later_active {
            ink
        } else if popup.light {
            [68, 75, 88, 240]
        } else {
            [206, 210, 218, 235]
        };
        popup.text("暂不处理", LATER, later_text, &self.action_font);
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

impl Drop for NoticePreview {
    fn drop(&mut self) {
        self.release_capture();
    }
}
