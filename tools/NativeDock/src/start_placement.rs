use crate::{desktop::WindowMask, shell, shell_actions};
use std::{
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::{
            Dwm::DwmFlush,
            Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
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

    fn align(&mut self, dock: HWND, automation: &IUIAutomation) -> Option<()> {
        let root = unsafe { automation.ElementFromHandle(self.start.hwnd) }.ok()?;
        let condition = unsafe {
            automation.CreatePropertyCondition(
                UIA_AutomationIdPropertyId,
                &VARIANT::from("LauncherFrameXAMLWindow"),
            )
        }
        .ok()?;
        let deadline = Instant::now() + Duration::from_millis(850);
        let mut last = None;
        let mut settled = Instant::now();
        while Instant::now() < deadline {
            let frame = unsafe {
                root.FindFirst(TreeScope_Descendants, &condition)
                    .and_then(|el| el.CurrentBoundingRectangle())
            };
            if let Ok(p) = frame {
                let host = rect(self.start.hwnd)?;
                if p.right > p.left
                    && p.bottom > p.top
                    && p.bottom <= host.bottom + 1
                    && shell::start_foreground()
                {
                    if last != Some(p) {
                        last = Some(p);
                        settled = Instant::now();
                    } else if settled.elapsed() >= Duration::from_millis(24) {
                        let (left, top) = target(dock, p)?;
                        let (dx, dy) = (left - p.left, top - p.top);
                        let dpi = unsafe { GetDpiForWindow(dock) } as f32 / 96.;
                        let slide = (12. * dpi).round() as i32;
                        self.start.shift(dx, dy + slide)?;
                        if let Some(search) = &mut self.search {
                            search.original = rect(search.hwnd)?;
                            search.shift(dx, dy)?;
                        }
                        self.animate_reveal(dx, dy, slide);
                        return Some(());
                    }
                }
            }
            thread::sleep(Duration::from_millis(8));
        }
        None
    }

    fn animate_reveal(&mut self, dx: i32, dy: i32, slide: i32) {
        let Some((target_x, target_y)) = self.start.applied.map(|(x, y)| (x, y - slide)) else {
            return;
        };
        let duration = crate::popup::OPEN_DURATION;
        let started = Instant::now();
        loop {
            let t = (started.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0., 1.);
            let eased = crate::popup::ease_out_cubic(t);
            let y = target_y + (slide as f32 * (1. - eased)).round() as i32;
            let alpha = (crate::popup::ease_out_cubic((t / 0.72).min(1.)) * 255.)
                .round()
                .clamp(1., 255.) as u8;
            let _ = unsafe {
                SetWindowPos(
                    self.start.hwnd,
                    None,
                    target_x,
                    y,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
                )
            };
            let _ = unsafe {
                SetLayeredWindowAttributes(
                    self.start.hwnd,
                    windows::Win32::Foundation::COLORREF(0),
                    alpha,
                    LWA_ALPHA,
                )
            };
            if t >= 1. {
                self.start.applied = Some((target_x, target_y));
                let _ = unsafe { DwmFlush() };
                break;
            }
            if unsafe { DwmFlush() }.is_err() {
                thread::sleep(Duration::from_millis(8));
            }
        }
        let _ = (dx, dy);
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

fn toggle_native() {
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
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = (|| {
        let mut placement = Placement::discover(dock)?;
        let automation: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok()?;
        if let Ok(timed) = automation.cast::<IUIAutomation2>() {
            let _ = unsafe { timed.SetConnectionTimeout(200) };
            let _ = unsafe { timed.SetTransactionTimeout(200) };
        }
        // Mask both independent shell surfaces before asking Explorer to show
        // Start. The accessibility tree still receives its final native layout.
        let _mask = WindowMask::begin(placement.start.hwnd, false)?;
        let _search_mask = match &placement.search {
            Some(search) => Some(WindowMask::begin(search.hwnd, false)?),
            None => None,
        };
        toggle_native();
        let aligned = placement.align(dock, &automation).is_some();
        Some(aligned.then_some(placement))
    })();
    if initialized {
        unsafe { CoUninitialize() }
    }
    match result {
        Some(placement) => placement,
        None => {
            toggle_native();
            None
        }
    }
}

unsafe impl Send for Placement {}

static ACTIVE_PLACEMENT: Mutex<Option<(u64, Placement)>> = Mutex::new(None);
static PLACEMENT_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn open_with_visible_taskbar(dock: HWND) {
    if shell::start_foreground() {
        toggle_native();
        return;
    }
    let handle = dock.0 as usize;
    let seq = PLACEMENT_SEQ.fetch_add(1, Ordering::Relaxed);
    thread::spawn(move || {
        if let Ok(mut active) = ACTIVE_PLACEMENT.lock() {
            *active = None;
        }
        let Some(placement) = open(Some(HWND(handle as *mut _))) else {
            return;
        };
        if let Ok(mut active) = ACTIVE_PLACEMENT.lock() {
            *active = Some((seq, placement));
        }
        while shell::start_foreground() {
            if PLACEMENT_SEQ.load(Ordering::Relaxed) != seq {
                return;
            }
            thread::sleep(Duration::from_millis(80));
        }
        thread::sleep(Duration::from_millis(180));
        if let Ok(mut active) = ACTIVE_PLACEMENT.lock()
            && active.as_ref().is_some_and(|(id, _)| *id == seq)
        {
            *active = None;
        }
    });
}
