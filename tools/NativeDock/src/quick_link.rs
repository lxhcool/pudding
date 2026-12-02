use crate::{
    desktop::WindowMask,
    shell, shell_actions,
    start_placement::{rect, target},
};
use std::{
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::{Dwm::DwmFlush, Gdi::ScreenToClient},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::{
            Accessibility::*,
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            WindowsAndMessaging::*,
        },
    },
    core::{Interface, w},
};

pub(super) fn popup(bar: HWND) -> Option<HWND> {
    let mut last = None;
    while let Ok(w) = unsafe {
        FindWindowExW(
            Some(GetDesktopWindow()),
            last,
            w!("Xaml_WindowedPopupClass"),
            None,
        )
    } {
        if unsafe { IsWindowVisible(w) }.as_bool()
            && unsafe { GetWindow(w, GW_OWNER) }.ok() == Some(bar)
            && shell::window_owner(w) == shell::window_owner(bar)
        {
            return Some(w);
        }
        last = Some(w);
    }
    None
}

fn flyout(automation: &IUIAutomation, explorer: u32) -> Option<RECT> {
    let mut item = unsafe { automation.GetFocusedElement() }.ok()?;
    if unsafe { item.CurrentProcessId() }.ok()? as u32 != explorer {
        return None;
    }
    let walk = unsafe { automation.RawViewWalker() }.ok()?;
    for _ in 0..5 {
        if unsafe { item.CurrentClassName() }.ok()?.to_string() == "MenuFlyout" {
            let r = unsafe { item.CurrentBoundingRectangle() }.ok()?;
            return (r.bottom > r.top && r.right > r.left).then_some(r);
        }
        item = unsafe { walk.GetParentElement(&item) }.ok()?;
    }
    None
}

pub struct OpenMenu {
    popup: HWND,
    bridge: HWND,
    bar: HWND,
    original: POINT,
    placed: POINT,
}
impl OpenMenu {
    pub fn visible(&self) -> bool {
        unsafe {
            IsWindowVisible(self.popup).as_bool()
                && GetWindow(self.popup, GW_OWNER).ok() == Some(self.bar)
        }
    }
}
fn local_position(w: HWND, parent: HWND) -> Option<POINT> {
    let r = rect(w)?;
    let mut p = POINT {
        x: r.left,
        y: r.top,
    };
    unsafe { ScreenToClient(parent, &mut p) }.ok().ok()?;
    Some(p)
}
fn move_to(w: HWND, p: POINT) -> bool {
    unsafe {
        SetWindowPos(
            w,
            None,
            p.x,
            p.y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING,
        )
    }
    .is_ok()
}
impl Drop for OpenMenu {
    fn drop(&mut self) {
        if unsafe { GetParent(self.bridge) }.ok() == Some(self.bar)
            && local_position(self.bridge, self.bar) == Some(self.placed)
        {
            move_to(self.bridge, self.original);
        }
    }
}

pub fn open(bar: HWND, dock: HWND) -> Option<OpenMenu> {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let mut requested = false;
    let result = (|| {
        let bridge = unsafe {
            FindWindowExW(
                Some(bar),
                None,
                w!("Windows.UI.Composition.DesktopWindowContentBridge"),
                None,
            )
        }
        .ok()?;
        let original = local_position(bridge, bar)?;
        let automation: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok()?;
        if let Ok(timed) = automation.cast::<IUIAutomation2>() {
            let _ = unsafe { timed.SetConnectionTimeout(120) };
            let _ = unsafe { timed.SetTransactionTimeout(120) };
        }
        let prior = popup(bar);
        requested = shell_actions::windows_shortcut(b'X'.into());
        if !requested {
            return None;
        }
        let deadline = Instant::now() + Duration::from_millis(850);
        let window = loop {
            if let Some(w) = popup(bar).filter(|w| Some(*w) != prior) {
                break w;
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(1));
        };
        let _mask = WindowMask::begin(window, false)?;
        let owner = shell::window_owner(bar);
        let mut previous = None;
        let mut settled = Instant::now();
        while Instant::now() < deadline {
            if let Some(bounds) = flyout(&automation, owner) {
                let host = rect(window)?;
                // The flyout slides within its native window. Measure the menu
                // after the animation, excluding the transparent shadow margins.
                if previous != Some(bounds) {
                    previous = Some(bounds);
                    settled = Instant::now();
                } else if settled.elapsed() >= Duration::from_millis(32)
                    && bounds.left >= host.left
                    && bounds.right <= host.right + 1
                    && bounds.top >= host.top
                    && bounds.bottom <= host.bottom + 1
                {
                    let (left, top) = target(dock, bounds)?;
                    let placed = POINT {
                        x: original.x + left - bounds.left,
                        y: original.y + top - bounds.top,
                    };
                    // XAML uses its island for both submenu placement and pointer
                    // routing. Moving just the popup HWND breaks input coordinates.
                    if !move_to(bridge, placed) {
                        return None;
                    }
                    let menu = OpenMenu {
                        popup: window,
                        bridge,
                        bar,
                        original,
                        placed,
                    };
                    let destination = POINT {
                        x: host.left + left - bounds.left,
                        y: host.top + top - bounds.top,
                    };
                    // A redirected popup can retain its previous composition
                    // bounds while the XAML tree has already moved.
                    if !move_to(window, destination) {
                        return None;
                    }
                    while Instant::now() < deadline {
                        let r = rect(window)?;
                        if r.left == destination.x && r.top == destination.y {
                            animate_fade_in(window);
                            return Some(menu);
                        }
                        thread::sleep(Duration::from_millis(4));
                    }
                    return None;
                }
            }
            thread::sleep(Duration::from_millis(4));
        }
        None
    })();
    if initialized {
        unsafe { CoUninitialize() }
    }
    if !requested {
        let _ = shell_actions::windows_shortcut(b'X'.into());
    }
    result
}

fn animate_fade_in(window: HWND) {
    let duration = crate::popup::OPEN_DURATION;
    let started = Instant::now();
    loop {
        let t = (started.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0., 1.);
        let alpha = (crate::popup::ease_out_cubic((t / 0.72).min(1.)) * 255.)
            .round()
            .clamp(1., 255.) as u8;
        let _ = unsafe {
            SetLayeredWindowAttributes(
                window,
                windows::Win32::Foundation::COLORREF(0),
                alpha,
                LWA_ALPHA,
            )
        };
        if t >= 1. {
            let _ = unsafe { DwmFlush() };
            break;
        }
        if unsafe { DwmFlush() }.is_err() {
            thread::sleep(Duration::from_millis(8));
        }
    }
}
