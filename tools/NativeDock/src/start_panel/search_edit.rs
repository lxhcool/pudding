use crate::desktop::Window;
use std::sync::OnceLock;
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::*,
        UI::{
            Input::{
                Ime::{GCS_COMPSTR, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext},
                KeyboardAndMouse::{GetFocus, SetFocus},
            },
            WindowsAndMessaging::*,
        },
    },
    core::{Result, w},
};

const CLASS: windows::core::PCWSTR = w!("Pudding.Start.InputHost");
pub const DARK_BG: [u8; 4] = [31, 34, 41, 255];
pub const LIGHT_BG: [u8; 4] = [244, 247, 251, 255];
const DARK_BG_COLOR: COLORREF = colorref(DARK_BG);
const LIGHT_BG_COLOR: COLORREF = colorref(LIGHT_BG);
const DARK_TEXT_COLOR: COLORREF = COLORREF(0xF6F3F0);
const LIGHT_TEXT_COLOR: COLORREF = COLORREF(0x2A231E);

const fn colorref([r, g, b, _]: [u8; 4]) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

pub const fn bg(light: bool) -> [u8; 4] {
    if light { LIGHT_BG } else { DARK_BG }
}

pub struct SearchEdit {
    edit: Window,
    host: Window,
    font: HFONT,
    previous: HWND,
    box_at: Option<RECT>,
}

impl SearchEdit {
    pub fn new(
        instance: HINSTANCE,
        owner: HWND,
        scale: f32,
        light: bool,
        spotlight: bool,
    ) -> Result<Self> {
        unsafe {
            static REGISTERED: OnceLock<bool> = OnceLock::new();
            REGISTERED.get_or_init(|| {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(input_host),
                    hInstance: instance,
                    lpszClassName: CLASS,
                    hbrBackground: background(false),
                    ..Default::default()
                }) != 0
            });
            let host_ex = if spotlight {
                WS_EX_TOOLWINDOW | WS_EX_LAYERED
            } else {
                WS_EX_TOOLWINDOW
            };
            let host = Window(CreateWindowExW(
                host_ex,
                CLASS,
                w!(""),
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                1,
                1,
                Some(owner),
                None,
                Some(instance),
                None,
            )?);
            if spotlight {
                let _ = SetLayeredWindowAttributes(host.0, COLORREF(0), 1, LWA_ALPHA);
            }
            let _ = SetWindowLongPtrW(host.0, GWLP_USERDATA, isize::from(light));
            let edit = Window(CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("Edit"),
                w!(""),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                0,
                0,
                1,
                1,
                Some(host.0),
                None,
                Some(instance),
                None,
            )?);
            let font = CreateFontW(
                -((if spotlight { 21. } else { 13.5 }) * scale).round().max(1.) as i32,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let _ = SendMessageW(
                edit.0,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(0)),
            );
            let _ = SendMessageW(edit.0, 0x00c5, Some(WPARAM(160)), None); // EM_SETLIMITTEXT
            let margin = (4. * scale).round().max(2.) as usize;
            let _ = SendMessageW(edit.0, 0x00d3, Some(WPARAM(1)), Some(LPARAM(margin as isize))); // EM_SETMARGINS (EC_LEFTMARGIN)
            Ok(Self {
                edit,
                host,
                font,
                previous: GetForegroundWindow(),
                box_at: None,
            })
        }
    }

    pub fn cue(&self, visible: bool) {
        let text = if visible {
            w!("搜索应用、设置和文档")
        } else {
            w!("")
        };
        unsafe {
            let _ = SendMessageW(
                self.edit.0,
                0x1501,
                Some(WPARAM(1)), // EM_SETCUEBANNER
                Some(LPARAM(text.as_ptr() as isize)),
            );
        }
    }

    pub fn owns(&self, hwnd: HWND) -> bool {
        hwnd == self.host.0 || hwnd == self.edit.0
    }

    pub fn place(&mut self, owner: HWND, scale: f32, spotlight: bool) -> Result<()> {
        let px = |value: f32| (value * scale).round() as i32;
        let mut owner_bounds = RECT::default();
        unsafe { GetWindowRect(owner, &mut owner_bounds)? };
        let (x, y, right_pad, h) = if spotlight {
            (58., 16., 76., 32.)
        } else {
            (64., 34., 62., 19.)
        };
        let left = owner_bounds.left + px(x);
        let top = owner_bounds.top + px(y);
        let width = px(super::WIDTH - x - right_pad).max(1);
        let height = px(h).max(1);
        let bounds = RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        let resized = self.box_at.is_none_or(|prev| {
            prev.right - prev.left != width || prev.bottom - prev.top != height
        });
        if self.box_at != Some(bounds) {
            unsafe {
                SetWindowPos(
                    self.host.0,
                    Some(HWND_TOPMOST),
                    left,
                    top,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )?;
                if resized {
                    SetWindowPos(
                        self.edit.0,
                        None,
                        0,
                        0,
                        width,
                        height,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    )?;
                }
            }
            self.box_at = Some(bounds);
        }
        Ok(())
    }

    pub fn focused(&self) -> bool { unsafe { GetFocus() == self.edit.0 } }

    pub fn focus(&self) {
        unsafe {
            if GetForegroundWindow() != self.host.0 {
                let _ = SetForegroundWindow(self.host.0);
            }
            if GetFocus() != self.edit.0 {
                let _ = SetFocus(Some(self.edit.0));
            }
        }
    }

    fn composition(&self) -> Vec<u16> {
        unsafe {
            let context = ImmGetContext(self.edit.0);
            if context.is_invalid() {
                return Vec::new();
            }
            let bytes = ImmGetCompositionStringW(context, GCS_COMPSTR, None, 0);
            let mut text = if (2..=320).contains(&bytes) {
                vec![0u16; bytes as usize / 2]
            } else {
                Vec::new()
            };
            if !text.is_empty() {
                let written = ImmGetCompositionStringW(
                    context,
                    GCS_COMPSTR,
                    Some(text.as_mut_ptr().cast()),
                    bytes as u32,
                );
                text.truncate(written.max(0) as usize / 2);
            }
            let _ = ImmReleaseContext(self.edit.0, context);
            text
        }
    }

    pub fn composing(&self) -> bool {
        !self.composition().is_empty()
    }

    pub fn selection(&self) -> (usize, usize) {
        let mut start = 0u32;
        let mut end = 0u32;
        unsafe {
            let _ = SendMessageW(
                self.edit.0,
                0x00b0, // EM_GETSEL
                Some(WPARAM((&mut start as *mut u32) as usize)),
                Some(LPARAM((&mut end as *mut u32) as isize)),
            );
        }
        (start as usize, end as usize)
    }

    pub fn text(&self) -> String {
        let mut buffer = [0u16; 161];
        let len = unsafe { GetWindowTextW(self.edit.0, &mut buffer) }.max(0) as usize;
        let mut text = buffer[..len].to_vec();
        let composition = self.composition();
        if !composition.is_empty() {
            let mut start = 0u32;
            unsafe {
                let _ = SendMessageW(
                    self.edit.0,
                    0x00b0, // EM_GETSEL
                    Some(WPARAM((&mut start as *mut u32) as usize)),
                    None,
                );
            }
            let index = (start as usize).min(len);
            if !text[..index].ends_with(&composition) && !text[index..].starts_with(&composition) {
                text.splice(index..index, composition);
            }
        }
        String::from_utf16_lossy(&text)
    }

    pub fn clear(&self) {
        let _ = unsafe { SetWindowTextW(self.edit.0, w!("")) };
        self.focus();
    }

    pub fn hide(&self) {
        unsafe {
            if self.owns(GetForegroundWindow()) && IsWindow(Some(self.previous)).as_bool() {
                let _ = SetForegroundWindow(self.previous);
            }
            let _ = ShowWindow(self.host.0, SW_HIDE);
        }
    }
}

impl Drop for SearchEdit {
    fn drop(&mut self) {
        self.hide();
        unsafe {
            let _ = SendMessageW(self.edit.0, WM_SETFONT, Some(WPARAM(0)), Some(LPARAM(0)));
            let _ = DeleteObject(self.font.into());
        }
    }
}

fn background(light: bool) -> HBRUSH {
    static DARK_BRUSH: OnceLock<usize> = OnceLock::new();
    static LIGHT_BRUSH: OnceLock<usize> = OnceLock::new();
    let (cell, color) = if light {
        (&LIGHT_BRUSH, LIGHT_BG_COLOR)
    } else {
        (&DARK_BRUSH, DARK_BG_COLOR)
    };
    HBRUSH(*cell.get_or_init(|| unsafe { CreateSolidBrush(color) }.0 as usize) as *mut _)
}

unsafe extern "system" fn input_host(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_CTLCOLOREDIT {
        let light = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) != 0 };
        let (text_color, bg_color) = if light {
            (LIGHT_TEXT_COLOR, LIGHT_BG_COLOR)
        } else {
            (DARK_TEXT_COLOR, DARK_BG_COLOR)
        };
        unsafe {
            let dc = HDC(wp.0 as *mut _);
            SetTextColor(dc, text_color);
            SetBkColor(dc, bg_color);
        }
        return LRESULT(background(light).0 as isize);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
