use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::{
    Foundation::LPARAM,
    Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR, MONITORINFOEXW},
};

fn monitors() -> Vec<(u32, POINT)> {
    unsafe extern "system" fn each(
        m: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> windows::core::BOOL {
        let mut i = MONITORINFOEXW::default();
        i.monitorInfo.cbSize = std::mem::size_of_val(&i) as u32;
        if unsafe { GetMonitorInfoW(m, &mut i.monitorInfo) }.as_bool() {
            let r = i.monitorInfo.rcMonitor;
            let name = String::from_utf16_lossy(&i.szDevice);
            let id = name
                .trim_end_matches('\0')
                .trim_start_matches(r"\\.\DISPLAY")
                .parse::<u32>()
                .unwrap_or(0);
            if id > 0 {
                unsafe { &mut *(data.0 as *mut Vec<(u32, POINT)>) }.push((
                    id,
                    POINT {
                        x: r.left,
                        y: r.top,
                    },
                ));
            }
        }
        true.into()
    }
    let mut screens: Vec<(u32, POINT)> = Vec::new();
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(each),
            LPARAM((&mut screens as *mut Vec<_>) as isize),
        )
    };
    screens.sort_by_key(|v| v.0);
    screens
}
pub fn next(current: u32) -> u32 {
    monitors()
        .into_iter()
        .find(|(id, _)| *id > current)
        .map_or(0, |v| v.0)
}
pub fn fixed(id: u32) -> (RECT, RECT, f64) {
    if id != 0
        && let Some((_, point)) = monitors().into_iter().find(|(n, _)| *n == id)
    {
        return monitor_info_at(point);
    }
    display_info()
}

// One UI thread per additional monitor. Each thread owns its own COM apartment,
// popups and render targets. The primary thread alone owns the tray and guard.
use std::sync::{atomic::AtomicU8, mpsc};
pub(super) enum Request {
    Open(Feature),
    Tool(crate::workspace::Tool),
    Taskbar,
    Close,
    Exit,
}
#[derive(Clone)]
pub(crate) struct Mirror {
    pub(super) id: u32,
    alive: Arc<AtomicBool>,
    scene: Arc<AtomicU8>,
    tx: mpsc::Sender<Request>,
}
impl Mirror {
    pub(super) fn send(&self, r: Request) {
        let _ = self.tx.send(r);
    }
    pub(super) fn alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }
    pub(super) fn scene(&self) -> u8 {
        self.scene.load(Ordering::Acquire)
    }
}
#[derive(Default)]
pub struct Mirrors {
    scene: Arc<AtomicU8>,
    channel: Option<(mpsc::Sender<Request>, mpsc::Receiver<Request>)>,
    threads: HashMap<u32, (Arc<AtomicBool>, std::thread::JoinHandle<()>)>,
    due: Option<Instant>,
}
impl Mirrors {
    pub(super) fn dispatch(&self, dock: &mut Dock) -> Result<bool> {
        let mut dirty = false;
        if let Some((_, rx)) = &self.channel {
            for request in rx.try_iter() {
                match request {
                    Request::Open(feature) => dock.open_main(feature)?,
                    Request::Tool(tool) => dock.tool(tool)?,
                    Request::Taskbar => dock.menu_action(MenuAction::Taskbar)?,
                    Request::Close => dock.menu_action(MenuAction::CloseDock)?,
                    Request::Exit => dock.menu_action(MenuAction::ExitPudding)?,
                }
                dirty = true;
            }
        }
        if dirty {
            dock.sync_main();
        }
        self.scene.store(dock.scene.active, Ordering::Release);
        Ok(dirty)
    }
    pub fn poll(&mut self, enabled: bool, now: Instant) {
        if !enabled && self.threads.is_empty() {
            return;
        }
        if enabled && self.due.is_some_and(|t| t > now) {
            return;
        }
        self.due = Some(now + Duration::from_secs(2));
        let ids: Vec<_> = if enabled {
            monitors()
                .into_iter()
                .filter(|(_, p)| p.x != 0 || p.y != 0)
                .map(|(id, _)| id)
                .collect()
        } else {
            Vec::new()
        };
        self.threads.retain(|id, (alive, thread)| {
            if !ids.contains(id) {
                alive.store(false, Ordering::Release);
            }
            !thread.is_finished()
        });
        for id in ids {
            self.threads.entry(id).or_insert_with(|| {
                let flag = Arc::new(AtomicBool::new(true));
                let side = Mirror {
                    id,
                    alive: flag.clone(),
                    scene: self.scene.clone(),
                    tx: self.channel.get_or_insert_with(mpsc::channel).0.clone(),
                };
                let handle = std::thread::spawn(move || {
                    let opts = Options {
                        appearance_preview: true,
                        mirror: Some(side),
                        ..Default::default()
                    };
                    let _ = crate::run(&opts);
                });
                (flag, handle)
            });
        }
    }
}
impl Drop for Mirrors {
    fn drop(&mut self) {
        for (stop, _) in self.threads.values() {
            stop.store(false, Ordering::Release);
        }
        for (_, (_, thread)) in self.threads.drain() {
            let _ = thread.join();
        }
    }
}
