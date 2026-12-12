use crate::{desktop::WindowMask, popup, shell, shell_actions};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            Variant::VARIANT,
        },
        UI::{
            Accessibility::*,
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
                SetThreadDpiAwarenessContext,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{Interface, w},
};

pub(super) fn rect(hwnd: HWND) -> Option<RECT> {
    let mut bounds = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut bounds) }.ok()?;
    Some(bounds)
}

struct Surface {
    hwnd: HWND,
    owner: u32,
    original: RECT,
    applied: Option<(i32, i32)>,
}

impl Surface {
    fn new(hwnd: HWND, owner: u32) -> Option<Self> {
        Some(Self {
            hwnd,
            owner,
            original: rect(hwnd)?,
            applied: None,
        })
    }

    fn shift(&mut self, dx: i32, dy: i32) -> Option<()> {
        let bounds = rect(self.hwnd)?;
        let at = (bounds.left + dx, bounds.top + dy);
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                at.0,
                at.1,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
            )
        }
        .ok()?;
        self.applied = Some(at);
        Some(())
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        if self.applied.is_some()
            && shell::window_owner(self.hwnd) == self.owner
            && self.applied == rect(self.hwnd).map(|r| (r.left, r.top))
        {
            let _ = unsafe {
                SetWindowPos(
                    self.hwnd,
                    None,
                    self.original.left,
                    self.original.top,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
                )
            };
        }
    }
}

pub struct Placement {
    start: Surface,
    search: Option<Surface>,
}

impl Placement {
    fn discover(dock: HWND) -> Option<Self> {
        let monitor = unsafe { MonitorFromWindow(dock, MONITOR_DEFAULTTONEAREST) };
        let desktop = unsafe { GetDesktopWindow() };
        let (mut start, mut search, mut after) = (None, None, None);
        while let Ok(hwnd) =
            unsafe { FindWindowExW(Some(desktop), after, w!("Windows.UI.Core.CoreWindow"), None) }
        {
            after = Some(hwnd);
            if unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) } != monitor {
                continue;
            }
            let pid = shell::window_owner(hwnd);
            let Some(image) = shell::process_image(pid) else {
                continue;
            };
            let name = Path::new(&image).file_name()?.to_str()?;
            if name.eq_ignore_ascii_case("StartMenuExperienceHost.exe") {
                start = Surface::new(hwnd, pid);
            }
            if name.eq_ignore_ascii_case("SearchHost.exe") {
                search = Surface::new(hwnd, pid);
            }
            if start.is_some() && search.is_some() {
                break;
            }
        }
        Some(Self {
            start: start?,
            search,
        })
    }

    fn mask(&self, alpha: u8) -> Option<StartMask> {
        let launcher = WindowMask::begin_with_alpha(self.start.hwnd, false, alpha)?;
        let search = self.search.as_ref().and_then(|surface| {
            WindowMask::begin_with_alpha(surface.hwnd, false, alpha)
        });
        Some(StartMask { launcher, search })
    }

    fn align(
        &mut self,
        dock: HWND,
        automation: &IUIAutomation,
        mask: &mut Option<StartMask>,
        reposition: bool,
        opened: Instant,
    ) -> Option<()> {
        let root = unsafe { automation.ElementFromHandle(self.start.hwnd) }.ok()?;
        let condition = unsafe {
            automation.CreatePropertyCondition(
                UIA_AutomationIdPropertyId,
                &VARIANT::from("LauncherFrameXAMLWindow"),
            )
        }
        .ok()?;
        let deadline = opened + Duration::from_millis(850);
        let mut last = None;
        let mut settled = Instant::now();
        while Instant::now() < deadline {
            // A slow or unavailable accessibility tree must not hide a usable Start menu.
            if opened.elapsed() >= Duration::from_millis(380) {
                mask.take();
            }
            let frame = unsafe {
                root.FindFirst(TreeScope_Descendants, &condition)
                    .and_then(|el| el.CurrentBoundingRectangle())
            };
            if let Ok(p) = frame {
                let host = rect(self.start.hwnd)?;
                if p.right > p.left && p.bottom > p.top && shell::start_foreground() {
                    let search = self.search.as_ref().and_then(|surface| rect(surface.hwnd));
                    let reached_destination = search
                        .and_then(|s| opening_frame(p, host, s, unsafe { GetDpiForWindow(dock) }))
                        .is_some_and(|destination| (destination.top - p.top).abs() <= 1);
                    if last != Some(p) {
                        last = Some(p);
                        settled = Instant::now();
                    }
                    let motion_stopped = p.bottom <= host.bottom + 1
                        && settled.elapsed() >= Duration::from_millis(40);
                    if reached_destination || motion_stopped {
                        if !reposition {
                            return Some(());
                        }
                        let frame = p;
                        let (left, top) = target(dock, frame)?;
                        let (dx, dy) = (left - frame.left, top - frame.top);
                        self.start.original = host;
                        self.start.shift(dx, dy)?;
                        if let Some(surface) = &mut self.search {
                            surface.original = search?;
                            surface.shift(dx, dy)?;
                        }
                        return Some(());
                    }
                }
            }
            thread::sleep(Duration::from_millis(8));
        }
        None
    }
}

// Windows 11 positions the search input host at its destination while the
// launcher frame is still sliding. Use it only when both surfaces line up.
fn opening_frame(frame: RECT, host: RECT, search: RECT, dpi: u32) -> Option<RECT> {
    let height = frame.bottom - frame.top;
    let inset = search.bottom - search.top - height;
    if search.left > frame.left
        || search.right < frame.right
        || ((frame.left - search.left) - (search.right - frame.right)).abs() > 2
        || (search.bottom - host.bottom).abs() > 1
        || !(0..=(48 * dpi as i32 / 96)).contains(&inset)
    {
        return None;
    }
    let top = search.top + inset / 2;
    Some(RECT {
        top,
        bottom: top + height,
        ..frame
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_the_search_destination_while_start_is_still_sliding() {
        let host = RECT {
            left: 0,
            top: 0,
            right: 3840,
            bottom: 2088,
        };
        let search = RECT {
            left: 1320,
            top: 963,
            right: 2520,
            bottom: 2088,
        };
        let entering = RECT {
            left: 1438,
            top: 1745,
            right: 2401,
            bottom: 2834,
        };
        let final_frame = RECT {
            top: 981,
            bottom: 2070,
            ..entering
        };
        assert_eq!(
            opening_frame(entering, host, search, 144),
            Some(final_frame)
        );
        assert_eq!(
            opening_frame(final_frame, host, search, 144),
            Some(final_frame)
        );
        assert!(opening_frame(entering, host, RECT { left: 0, ..search }, 144).is_none());
        assert!(opening_frame(entering, host, RECT { top: 0, ..search }, 144).is_none());
    }
}

const OVERHANG: windows::core::PCWSTR = w!("Pudding.StartIconOverhang");
pub fn set_overhang(dock: HWND, pixels: i32) {
    let value = windows::Win32::Foundation::HANDLE((pixels + 1) as usize as *mut _);
    let _ = unsafe { SetPropW(dock, OVERHANG, Some(value)) };
}
pub(super) fn menu_gap(dock: HWND) -> i32 {
    let extra = (unsafe { GetPropW(dock, OVERHANG) }.0 as usize).saturating_sub(1);
    (8 * unsafe { GetDpiForWindow(dock) } as i32 + 48) / 96 + extra.min(256) as i32
}

pub(super) fn target(dock: HWND, p: RECT) -> Option<(i32, i32)> {
    let bounds = rect(dock)?;
    let dpi = unsafe { GetDpiForWindow(dock) } as i32;
    let gap = menu_gap(dock);
    let margin = (8 * dpi + 48) / 96;
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(MonitorFromWindow(dock, MONITOR_DEFAULTTONEAREST), &mut info) }
        .ok()
        .ok()?;
    let left = bounds.left.clamp(
        info.rcWork.left + margin,
        (info.rcWork.right - margin - (p.right - p.left)).max(info.rcWork.left + margin),
    );
    let top = (bounds.top - gap - (p.bottom - p.top)).max(info.rcWork.top + margin);
    Some((left, top))
}

pub fn toggle_native() {
    if !shell_actions::toggle_start() {
        let _ = shell::start_menu();
    }
}

pub fn open(dock: Option<HWND>) -> Option<Placement> {
    let Some(dock) = dock else {
        toggle_native();
        return None;
    };
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    open_at(dock, true)
}

fn open_at(dock: HWND, reposition: bool) -> Option<Placement> {
    let placement = Placement::discover(dock);
    let mut mask = placement.as_ref().and_then(|p| p.mask(0));
    let opened = Instant::now();
    toggle_native();
    let mut placement = placement?;
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = (|| {
        let automation: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok()?;
        if let Ok(timed) = automation.cast::<IUIAutomation2>() {
            let _ = unsafe { timed.SetConnectionTimeout(200) };
            let _ = unsafe { timed.SetTransactionTimeout(200) };
        }
        placement.align(dock, &automation, &mut mask, reposition, opened)?;
        if let Some(mask) = &mask {
            mask.animate(true);
        }
        Some(placement)
    })();
    if initialized {
        unsafe { CoUninitialize() }
    }
    result
}

struct StartMask {
    launcher: WindowMask,
    search: Option<WindowMask>,
}

impl StartMask {
    fn animate(&self, opening: bool) {
        let duration = if opening { popup::OPEN_DURATION } else { popup::CLOSE_DURATION };
        let started = Instant::now();
        while shell::start_foreground() {
            let progress = (started.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.);
            let alpha = if opening {
                popup::ease_out_cubic((progress / 0.72).min(1.))
            } else {
                1. - popup::ease_out_quad(progress)
            };
            let alpha = (alpha * 255.).round() as u8;
            if self.launcher.alpha(alpha).is_err() {
                break;
            }
            if let Some(search) = &self.search {
                let _ = search.alpha(alpha);
            }
            if progress >= 1. {
                break;
            }
            thread::sleep(Duration::from_millis(12));
        }
    }
}

pub fn close(dock: Option<HWND>, placement: Option<&Placement>) {
    let discovered = placement.is_none().then(|| dock.and_then(Placement::discover)).flatten();
    let mask = placement.or(discovered.as_ref()).and_then(|placement| placement.mask(255));
    if let Some(mask) = &mask {
        mask.animate(false);
    }
    if shell::start_foreground() {
        toggle_native();
    }
    if mask.is_some() {
        // Keep the real panel hidden during the shell's exit transition.
        thread::sleep(Duration::from_millis(220));
    }
}

pub fn toggle_from_dock(dock: HWND) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let dock = dock.0 as usize;
    thread::spawn(move || {
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let dock = HWND(dock as *mut _);
        if shell::start_foreground() {
            close(Some(dock), None);
        } else {
            open_at(dock, false);
        }
        BUSY.store(false, Ordering::Release);
    });
}
