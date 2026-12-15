use super::{
    cards::{self, Content},
    layout::{GALLERY, Layout, Widget},
    *,
};
use crate::{media_control::Track, workspace::info::Info};

struct Mounted {
    window: Window,
    host: Host,
    child: bool,
}

impl Mounted {
    fn new(instance: HINSTANCE, host: Host, kind: Widget) -> Result<Self> {
        let title = if kind == Widget::Clock {
            w!("Pudding Desktop Clock")
        } else {
            w!("Pudding Desktop Info")
        };
        let style = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
        // Explorer can refuse cross-process child windows. In that case keep
        // our click-through tool window below normal applications instead.
        let (window, child) = match Window::child_with_style(instance, host.parent, title, style) {
            Ok(window) => (window, true),
            Err(error) if error.code() == windows::Win32::Foundation::E_ACCESSDENIED => {
                (Window::new(instance, title, style)?, false)
            }
            Err(error) => return Err(error),
        };
        Ok(Self {
            window,
            host,
            child,
        })
    }
}

#[derive(Default)]
struct Tile {
    window: Option<Mounted>,
    last: Option<(POINT, i32, i32, Content, bool)>,
}
#[derive(Default)]
pub struct Board {
    tiles: [Tile; GALLERY.len()],
    next: Option<Instant>,
    last: Option<Layout>,
    request: HWND,
}
impl Board {
    pub fn poll(
        &mut self,
        instance: HINSTANCE,
        config: Layout,
        info: &Info,
        track: Option<&Track>,
        now: Instant,
    ) {
        if self.last == Some(config) && self.next.is_some_and(|due| due > now) {
            return;
        }
        self.next = Some(now + Duration::from_secs(1));
        self.last = Some(config);
        if config.count() == 0 {
            self.tiles = Default::default();
            return;
        }
        let display = crate::appearance_preview::display_info();
        let Some(host) = desktop_host(&mut self.request, display.1) else {
            self.tiles = Default::default();
            return;
        };
        let t = unsafe { GetLocalTime() };
        let grid = config.arrange(display);
        for kind in GALLERY {
            let slot = &mut self.tiles[kind as usize];
            let Some(bounds) = grid.get(kind) else {
                *slot = Tile::default();
                continue;
            };
            if slot
                .update(
                    instance,
                    host,
                    display.1,
                    kind,
                    bounds,
                    Content::read(kind, t, Some(info), track),
                    grid.compact(kind),
                )
                .is_err()
            {
                *slot = Tile::default();
            }
        }
    }
}
impl Tile {
    fn update(
        &mut self,
        instance: HINSTANCE,
        host: Host,
        screen: RECT,
        kind: Widget,
        [l, t, r, b]: [f32; 4],
        data: Content,
        compact: bool,
    ) -> Result<()> {
        if self
            .window
            .as_ref()
            .is_none_or(|m| m.host != host || !unsafe { IsWindow(Some(m.window.0)) }.as_bool())
        {
            self.window = Some(Mounted::new(instance, host, kind)?);
            self.last = None;
        }
        let mounted = self.window.as_ref().unwrap();
        let hwnd = mounted.window.0;
        let mut point = POINT {
            x: screen.left + l as i32,
            y: screen.top + t as i32,
        };
        let after = if mounted.child {
            unsafe { ScreenToClient(host.parent, &mut point).ok()? };
            host.after
        } else {
            HWND_BOTTOM
        };
        let (width, height) = ((r - l).round() as i32, (b - t).round() as i32);
        let next = (point, width, height, data, compact);
        if self.last.as_ref() == Some(&next) && unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return Ok(());
        }
        if self
            .last
            .as_ref()
            .is_none_or(|v| v.1 != width || v.2 != height || v.3 != next.3 || v.4 != compact)
        {
            let mut canvas = Drawing::new(width, height)?;
            canvas.begin(None, color(0, 0, 0, 0))?;
            cards::draw_in(&canvas, kind, &next.3, compact, [0., 0., r - l, b - t])?;
            canvas.finish()?;
            canvas.show(hwnd, point, None)?;
        }
        mounted.window.place(point, width, height, after)?;
        self.last = Some(next);
        Ok(())
    }
}
