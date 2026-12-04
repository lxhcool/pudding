use crate::{
    graphics::LayerBuffer,
    shell::{self, Tile},
    tray_overflow,
};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, RECT},
    UI::{
        HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
            SetThreadDpiAwarenessContext,
        },
        WindowsAndMessaging::{
            GetWindowPlacement, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow,
            IsWindowVisible, WINDOWPLACEMENT,
        },
    },
};

const POLL_INTERVAL: Duration = Duration::from_millis(1500);

fn executable_matches(image: &str, names: &[&str]) -> bool {
    Path::new(image)
        .file_stem()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            names
                .iter()
                .any(|expected| name.eq_ignore_ascii_case(expected))
        })
}

pub fn tile_matches(tile: &Tile, names: &[&str]) -> bool {
    std::iter::once(tile.app.launch_item.as_str())
        .chain(tile.app.image_path.as_deref())
        .chain(
            tile.windows
                .iter()
                .filter_map(|window| window.image.as_deref()),
        )
        .any(|image| executable_matches(image, names))
}

pub fn is_messenger(tile: &Tile) -> bool {
    tile_matches(
        tile,
        &[
            "weixin", "wechat", "wxwork", "qq", "dingtalk", "feishu", "lark", "slack", "ms-teams",
            "teams",
        ],
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Target {
    handle: usize,
    pid: u32,
}

impl Target {
    fn hwnd(self) -> HWND {
        HWND(self.handle as *mut _)
    }

    fn alive(self) -> bool {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(self.hwnd(), Some(&mut pid)) != 0 && pid == self.pid }
    }
}

struct Request {
    target: Target,
    app_id: String,
}

enum Reading {
    Rail(bool),
    Taskbar(bool),
    Unavailable,
}

struct Worker {
    requests: Sender<Request>,
    readings: Receiver<(Target, Reading)>,
    pending: bool,
}

impl Worker {
    fn start() -> Option<Self> {
        let (requests, input) = mpsc::channel::<Request>();
        let (output, readings) = mpsc::channel();
        std::thread::Builder::new()
            .name("wechat-badge".into())
            .spawn(move || {
                let _ = unsafe {
                    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
                };
                let mut buffer = None;
                while let Ok(request) = input.recv() {
                    let value = inspect(request.target, &mut buffer)
                        .map(Reading::Rail)
                        .or_else(|| {
                            tray_overflow::taskbar_attention(&request.app_id).map(Reading::Taskbar)
                        })
                        .unwrap_or(Reading::Unavailable);
                    if output.send((request.target, value)).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            requests,
            readings,
            pending: false,
        })
    }
}

pub struct WeChatBadge {
    target: Option<Target>,
    app_id: String,
    unread: Option<bool>,
    latched_unread: bool,
    discard_pending: bool,
    next_read: Instant,
    worker: Option<Worker>,
}

impl WeChatBadge {
    pub fn new() -> Self {
        Self {
            target: None,
            app_id: String::new(),
            unread: None,
            latched_unread: false,
            discard_pending: false,
            next_read: Instant::now(),
            worker: None,
        }
    }

    pub fn unread_for(&self, tile: &Tile) -> Option<bool> {
        let target = self.target?;
        let matches_window = tile.windows.iter().any(|window| window.owner == target.pid);
        let matches_hidden_wechat = tile.windows.is_empty() && tile_matches(tile, &["weixin"]);
        if matches_window || matches_hidden_wechat {
            self.unread
        } else {
            None
        }
    }

    pub fn check_soon(&mut self) {
        self.next_read = Instant::now();
    }

    pub fn on_flash(&mut self, hwnd: HWND, tiles: &[Tile]) -> bool {
        let pid = shell::window_owner(hwnd);
        if pid == 0 {
            return false;
        }
        if !self
            .target
            .is_some_and(|target| target.pid == pid && target.alive())
        {
            let Some(tile) = tiles.iter().find(|tile| tile_matches(tile, &["weixin"])) else {
                return false;
            };
            if !shell::process_image(pid)
                .is_some_and(|image| executable_matches(&image, &["weixin"]))
            {
                return false;
            }
            self.target = Some(Target {
                handle: hwnd.0 as usize,
                pid,
            });
            self.app_id.clone_from(&tile.app.id);
        }
        // A flash can arrive after a rail read started or after the last window
        // disappeared from the Dock. Neither condition cancels the incoming alert.
        self.discard_pending = self.worker.as_ref().is_some_and(|worker| worker.pending);
        self.latched_unread = true;
        self.unread = Some(true);
        self.check_soon();
        true
    }

    pub fn poll(&mut self, now: Instant, tiles: &[Tile]) -> bool {
        let previous = (self.target, self.unread);
        if let Some(worker) = &mut self.worker {
            match worker.readings.try_recv() {
                Ok((target, value)) => {
                    worker.pending = false;
                    if !std::mem::take(&mut self.discard_pending) && self.target == Some(target) {
                        self.unread = match value {
                            Reading::Rail(unread) => {
                                self.latched_unread = unread;
                                Some(unread)
                            }
                            Reading::Taskbar(attention) => {
                                (attention || self.latched_unread).then_some(true)
                            }
                            Reading::Unavailable => self.latched_unread.then_some(true),
                        };
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.discard_pending = false;
                }
                Err(TryRecvError::Empty) => (),
            }
        }
        if now >= self.next_read {
            self.next_read = now + POLL_INTERVAL;
            let candidate = tiles
                .iter()
                .flat_map(|tile| tile.windows.iter().map(move |window| (tile, window)))
                .filter(|(_, window)| {
                    window
                        .image
                        .as_deref()
                        .is_some_and(|path| executable_matches(path, &["weixin"]))
                })
                .filter_map(|(tile, window)| {
                    let bounds = normal_bounds(window.handle)?;
                    let scale = unsafe { GetDpiForWindow(window.handle) } as f32 / 96.;
                    let width = bounds.right - bounds.left;
                    let height = bounds.bottom - bounds.top;
                    (width as f32 >= 300. * scale && height as f32 >= 240. * scale).then_some((
                        i64::from(width) * i64::from(height),
                        Target {
                            handle: window.handle.0 as usize,
                            pid: window.owner,
                        },
                        window.app_id.as_deref().unwrap_or(&tile.app.id),
                    ))
                })
                .max_by_key(|(area, _, _)| *area);
            let next = candidate
                .map(|(_, target, _)| target)
                .or_else(|| self.target.filter(|target| target.alive()));
            if self.target != next {
                if self.target.map(|t| t.pid) != next.map(|t| t.pid) {
                    self.unread = None;
                    self.latched_unread = false;
                }
                self.target = next;
            }
            if let Some((_, _, app_id)) = candidate
                && self.app_id != app_id
            {
                self.app_id = app_id.to_owned();
            }
            if let Some(target) = next.filter(|t| unsafe { IsWindowVisible(t.hwnd()).as_bool() }) {
                if self.worker.is_none() {
                    self.worker = Worker::start();
                }
                if let Some(worker) = &mut self.worker
                    && !worker.pending
                {
                    worker.pending = worker
                        .requests
                        .send(Request {
                            target,
                            app_id: self.app_id.clone(),
                        })
                        .is_ok();
                }
            } else if self.worker.as_ref().is_some_and(|worker| !worker.pending) {
                self.worker = None;
            }
        }
        previous != (self.target, self.unread)
    }
}

fn normal_bounds(hwnd: HWND) -> Option<RECT> {
    if unsafe { IsIconic(hwnd).as_bool() } {
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        unsafe { GetWindowPlacement(hwnd, &mut placement) }.ok()?;
        Some(placement.rcNormalPosition)
    } else {
        let mut rect = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
        Some(rect)
    }
}

fn inspect(target: Target, scratch: &mut Option<LayerBuffer>) -> Option<bool> {
    let hwnd = target.hwnd();
    if !target.alive()
        || !unsafe {
            IsWindow(Some(hwnd)).as_bool()
                && IsWindowVisible(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool()
        }
    {
        return None;
    }
    let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.;
    if scale <= 0. {
        return None;
    }
    // Capture only the navigation rail, without focusing any conversation.
    let size = ((49. * scale).ceil() as i32, (131. * scale).ceil() as i32);
    if scratch.as_ref().is_none_or(|buffer| buffer.size() != size) {
        *scratch = Some(LayerBuffer::new(size).ok()?);
    }
    let buffer = scratch.as_mut()?;
    if !buffer.capture_client_corner(hwnd) {
        return None;
    }
    let pixels = buffer.pixels_mut();
    let unread = read_rail(pixels, size.0 as usize, scale);
    pixels.fill(0);
    unread
}

fn read_rail(pixels: &[u32], stride: usize, scale: f32) -> Option<bool> {
    let px = |dip: f32| (dip * scale).round() as usize;
    let rgb = |p: u32| [(p >> 16) as u8, (p >> 8) as u8, p as u8];
    let at = |x, y| rgb(pixels[y * stride + x]);
    let background = at(px(7.), px(104.));
    let rail_ink = (px(100.)..px(119.)).any(|y| {
        (px(19.)..px(31.)).any(|x| {
            at(x, y)
                .into_iter()
                .zip(background)
                .any(|(a, b)| a.abs_diff(b) >= 30)
        })
    });
    if !rail_ink {
        return None;
    }

    let mut rows = 0usize;
    let mut total = 0usize;
    for y in px(91.)..px(121.) {
        let red = (px(32.)..px(48.))
            .filter(|&x| {
                let [r, g, b] = at(x, y);
                r >= 195
                    && r.saturating_sub(g) >= 67
                    && r.saturating_sub(b) >= 62
                    && g.abs_diff(b) <= 30
            })
            .count();
        rows += usize::from(red >= px(3.));
        total += red;
    }
    Some(rows >= px(4.) && total as f32 >= 15. * scale * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_window_flash_survives_an_older_read_and_clears_on_the_next_rail_read() {
        use windows::{
            Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP},
            core::w,
        };

        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let tile = Tile {
            app: crate::appearance::App::new("wx", "微信", r"C:\fixture\Weixin.exe"),
            windows: vec![],
            indicator: shell::Indicator::Background,
        };
        let mut state = WeChatBadge::new();
        let target = Target {
            pid: std::process::id(),
            handle: hwnd.0 as usize,
        };
        state.target = Some(target);
        let (requests, _input) = mpsc::channel();
        let (output, readings) = mpsc::channel();
        state.worker = Some(Worker {
            requests,
            readings,
            pending: true,
        });
        let tiles = std::slice::from_ref(&tile);
        assert!(state.on_flash(hwnd, tiles));
        let now = Instant::now();
        state.next_read = now + POLL_INTERVAL;
        output.send((target, Reading::Rail(false))).unwrap();
        state.poll(now, tiles);
        assert_eq!(state.unread_for(&tile), Some(true));
        output.send((target, Reading::Unavailable)).unwrap();
        state.poll(now, tiles);
        assert_eq!(state.unread_for(&tile), Some(true));
        output.send((target, Reading::Rail(false))).unwrap();
        state.poll(now, tiles);
        assert_eq!(state.unread_for(&tile), Some(false));
        unsafe { DestroyWindow(hwnd) }.unwrap();
    }

    #[test]
    fn counts_only_a_badge_in_the_chat_navigation_band() {
        let stride = 49;
        let mut rail = vec![0x002c_2c2c; stride * 131];
        assert_eq!(read_rail(&rail, stride, 1.), None);
        for y in 103..116 {
            rail[y * stride + 23] = 0x0006_ae56;
        }
        rail[62 * stride + 42] = 0x00fa_5151;
        assert_eq!(read_rail(&rail, stride, 1.), Some(false));
        for y in 98..107 {
            for x in 35..44 {
                rail[y * stride + x] = 0x00fa_5151;
            }
        }
        assert_eq!(read_rail(&rail, stride, 1.), Some(true));
    }
}
