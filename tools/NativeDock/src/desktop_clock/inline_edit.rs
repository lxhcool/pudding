use super::layout::Widget;
use std::{
    sync::{
        Once,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::DWMWA_WINDOW_CORNER_PREFERENCE,
            Gdi::{
                CLEARTYPE_QUALITY, CreateFontW, CreateSolidBrush, DeleteObject, FillRect,
                FrameRect, HBRUSH, HDC, HFONT, HGDIOBJ, SetBkColor, SetTextColor,
            },
        },
        UI::{
            Input::KeyboardAndMouse::{GetKeyState, SetFocus, VK_CONTROL, VK_ESCAPE, VK_RETURN},
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const BG_COLOR: u32 = 0x0024_1D1A; // COLORREF BGR for #1A1D24
const BORDER_COLOR: u32 = 0x0016_73F9; // COLORREF BGR for #F97316
const TEXT_COLOR: u32 = 0x00F8_F4F3; // COLORREF BGR for #F3F4F8

struct HostState {
    bg: HBRUSH,
    border: HBRUSH,
    deactivated: AtomicBool,
}

pub struct InlineEdit {
    host: HWND,
    edit: HWND,
    font: HFONT,
    bg_brush: HBRUSH,
    border_brush: HBRUSH,
    opened_at: Instant,
    pub kind: Widget,
    pub multiline: bool,
    pub initial: String,
}

impl Drop for InlineEdit {
    fn drop(&mut self) {
        self.cleanup_brushes();
        unsafe {
            if !self.host.0.is_null() {
                let _ = DestroyWindow(self.host);
            }
            if !self.font.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.font.0));
            }
            if !self.bg_brush.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.bg_brush.0));
            }
            if !self.border_brush.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.border_brush.0));
            }
        }
    }
}

pub enum EditEvent {
    None,
    Commit(Widget, String),
    Cancel,
}

static REGISTER: Once = Once::new();
const CLASS: PCWSTR = w!("PuddingDesktopInlineEdit");

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const HostState };
    match msg {
        WM_ACTIVATE if !ptr.is_null() && (wparam.0 & 0xffff) == 0 => {
            unsafe { (*ptr).deactivated.store(true, Ordering::Relaxed) };
            let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
            LRESULT(0)
        }
        WM_ERASEBKGND if !ptr.is_null() => {
            let state = unsafe { &*ptr };
            let mut rc = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut rc) };
            let hdc = HDC(wparam.0 as *mut _);
            unsafe {
                FillRect(hdc, &rc, state.bg);
                FrameRect(hdc, &rc, state.border);
            }
            LRESULT(1)
        }
        WM_CTLCOLOREDIT if !ptr.is_null() => {
            let state = unsafe { &*ptr };
            let hdc = HDC(wparam.0 as *mut _);
            unsafe {
                SetTextColor(hdc, COLORREF(TEXT_COLOR));
                SetBkColor(hdc, COLORREF(BG_COLOR));
            }
            LRESULT(state.bg.0 as isize)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

impl InlineEdit {
    pub fn open(
        instance: HINSTANCE,
        kind: Widget,
        rect: RECT,
        text: &str,
        placeholder: &str,
        multiline: bool,
        dpi_scale: f32,
    ) -> Option<Self> {
        REGISTER.call_once(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: instance,
                lpszClassName: CLASS,
                ..Default::default()
            };
            unsafe {
                RegisterClassW(&wc);
            }
        });
        let w = (rect.right - rect.left).max(100);
        let h = (rect.bottom - rect.top).max(32);
        let host = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                CLASS,
                w!(""),
                WS_POPUP | WS_CLIPCHILDREN,
                rect.left,
                rect.top,
                w,
                h,
                None,
                None,
                Some(instance),
                None,
            )
            .ok()?
        };
        crate::desktop::set_u32(host, DWMWA_WINDOW_CORNER_PREFERENCE, 3);
        let bg_brush = unsafe { CreateSolidBrush(COLORREF(BG_COLOR)) };
        let border_brush = unsafe { CreateSolidBrush(COLORREF(BORDER_COLOR)) };
        let pad = (7. * dpi_scale).round() as i32;
        let style = if multiline {
            WS_CHILD
                | WS_VISIBLE
                | WINDOW_STYLE((ES_LEFT | ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32)
        } else {
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE((ES_LEFT | ES_AUTOHSCROLL) as u32)
        };
        let edit = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                w!(""),
                style,
                pad,
                pad,
                (w - pad * 2).max(20),
                (h - pad * 2).max(16),
                Some(host),
                None,
                Some(instance),
                None,
            )
            .ok()?
        };
        let font_h = -((13.5 * dpi_scale).round() as i32).max(12);
        let font = unsafe {
            CreateFontW(
                font_h,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                windows::Win32::Graphics::Gdi::FONT_CHARSET(1),
                windows::Win32::Graphics::Gdi::FONT_OUTPUT_PRECISION(0),
                windows::Win32::Graphics::Gdi::FONT_CLIP_PRECISION(0),
                CLEARTYPE_QUALITY,
                0,
                w!("Microsoft YaHei UI"),
            )
        };
        let state = Box::new(HostState {
            bg: bg_brush,
            border: border_brush,
            deactivated: AtomicBool::new(false),
        });
        let state_ptr = Box::into_raw(state);
        unsafe {
            SetWindowLongPtrW(host, GWLP_USERDATA, state_ptr as isize);
            let _ = SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            if !multiline && !placeholder.is_empty() {
                let cue: Vec<u16> = placeholder.encode_utf16().chain([0]).collect();
                let _ = SendMessageW(edit, 0x1501, Some(WPARAM(1)), Some(LPARAM(cue.as_ptr() as isize)));
            }
            let normalized = text.replace("\r\n", "\n").replace('\n', "\r\n");
            let wide: Vec<u16> = normalized.encode_utf16().chain([0]).collect();
            let _ = SetWindowTextW(edit, PCWSTR(wide.as_ptr()));
            let end = normalized.encode_utf16().count();
            let _ = SendMessageW(edit, 0x00B1, Some(WPARAM(end)), Some(LPARAM(end as isize)));
            let _ = ShowWindow(host, SW_SHOW);
            let _ = SetForegroundWindow(host);
            let _ = SetFocus(Some(edit));
        }
        Some(Self {
            host,
            edit,
            font,
            bg_brush,
            border_brush,
            opened_at: Instant::now(),
            kind,
            multiline,
            initial: text.to_owned(),
        })
    }

    pub fn owns(&self, hwnd: HWND) -> bool {
        hwnd == self.host || hwnd == self.edit
    }

    pub fn text(&self) -> String {
        unsafe {
            let len = GetWindowTextLengthW(self.edit);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; len as usize + 1];
            let got = GetWindowTextW(self.edit, &mut buf);
            String::from_utf16_lossy(&buf[..got as usize]).replace("\r\n", "\n")
        }
    }

    pub fn handle_message(&self, msg: &MSG) -> EditEvent {
        let ptr = unsafe { GetWindowLongPtrW(self.host, GWLP_USERDATA) as *const HostState };
        if !ptr.is_null() && unsafe { (*ptr).deactivated.load(Ordering::Relaxed) } {
            return EditEvent::Commit(self.kind, self.text());
        }
        if msg.hwnd == self.edit && msg.message == WM_KEYDOWN {
            let vk = msg.wParam.0 as u16;
            if vk == VK_ESCAPE.0 {
                return if self.multiline {
                    EditEvent::Commit(self.kind, self.text())
                } else {
                    EditEvent::Cancel
                };
            }
            if vk == VK_RETURN.0 {
                let ctrl = unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
                if !self.multiline || ctrl {
                    return EditEvent::Commit(self.kind, self.text());
                }
            }
        }
        if self.opened_at.elapsed() >= Duration::from_millis(200) {
            let fg = unsafe { GetForegroundWindow() };
            if !fg.0.is_null() && fg != self.host && fg != self.edit {
                return EditEvent::Commit(self.kind, self.text());
            }
        }
        EditEvent::None
    }

    pub fn cleanup_brushes(&self) {
        let ptr = unsafe { SetWindowLongPtrW(self.host, GWLP_USERDATA, 0) as *mut HostState };
        if !ptr.is_null() {
            unsafe { drop(Box::from_raw(ptr)) };
        }
    }
}
