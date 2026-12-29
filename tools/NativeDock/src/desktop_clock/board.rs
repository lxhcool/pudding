use super::{
    cards::{self, Content, Hover},
    layout::{ALL, Grid, Layout, Shape, Widget},
    *,
};
use crate::{media_control::Track, workspace::info::Info};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};

// Insert immediately above the desktop (then above the preceding tile).
// Never inherit a topmost window's band.
fn insert_after(previous: Option<HWND>, topmost: bool) -> HWND {
    previous.filter(|_| !topmost).unwrap_or(HWND_TOP)
}

fn place_above(window: &Window, below: HWND, point: POINT, width: i32, height: i32) -> Result<()> {
    unsafe {
        let previous = GetWindow(below, GW_HWNDPREV).ok();
        let topmost = previous.is_some_and(|h| {
            GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0
        });
        let mut flags = SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        if previous == Some(window.0) && !topmost {
            flags |= SWP_NOZORDER;
        }
        let after = insert_after(previous, topmost);
        let place = |after| SetWindowPos(
            window.0, Some(after), point.x, point.y, width, height, flags,
        );
        match place(after) {
            Err(error) if error.code() == windows::Win32::Foundation::E_ACCESSDENIED => {
                // Windows can reject positioning relative to a protected shell
                // window. Verify the fallback before relying on it: the bottom
                // of the normal window band is not always above the icon host.
                window.place(point, width, height, HWND_BOTTOM)?;
                if GetWindow(window.0, GW_HWNDNEXT).ok() != Some(below)
                    && let Ok(other) = GetWindow(after, GW_HWNDPREV)
                    && other != window.0
                    && GetWindowLongPtrW(other, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0
                {
                    let _ = place(other);
                }
                Ok(())
            }
            other => other,
        }
    }
}

pub enum DragResult {
    Click(Widget),
    Moved(Option<Layout>),
}

struct DragState {
    kind: Widget,
    start: POINT,
    layout: Layout,
    base_grid: Grid,
    latest_grid: Grid,
    screen: RECT,
    moving: bool,
    valid: bool,
}

#[derive(Default)]
struct Tile {
    window: Option<Window>,
    stage: &'static str,
    last: Option<(POINT, i32, i32, Content, Option<Shape>, f32, f32, Hover, Option<String>)>,
    hover: Hover,
    scroll: usize,
}
pub struct Board {
    tiles: [Tile; ALL.len()],
    next: Option<Instant>,
    last: Option<Layout>,
    last_error: Option<(&'static str, i32)>,
    drag: Option<DragState>,
}
impl Default for Board {
    fn default() -> Self {
        Self {
            tiles: std::array::from_fn(|_| Tile::default()),
            next: None,
            last: None,
            last_error: None,
            drag: None,
        }
    }
}
impl Board {
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }
    pub fn begin_drag(&mut self, hwnd: HWND, cursor: POINT, mut layout: Layout) -> bool {
        let Some(kind) = self.interactive(hwnd) else {
            return false;
        };
        layout.arrangement.custom = true;
        let display = crate::desktop_clock::layout::desktop_display();
        let grid = layout.arrange(display);
        if !grid.editable || grid.get(kind).is_none() {
            return false;
        }
        unsafe {
            SetCapture(hwnd);
        }
        self.drag = Some(DragState {
            kind,
            start: cursor,
            layout,
            base_grid: grid,
            latest_grid: grid,
            screen: display.1,
            moving: false,
            valid: true,
        });
        true
    }
    pub fn move_drag(&mut self, cursor: POINT, library: &super::launcher::Library) -> bool {
        let Some(drag) = self.drag.as_mut() else {
            return false;
        };
        let dx_px = (cursor.x - drag.start.x) as f32;
        let dy_px = (cursor.y - drag.start.y) as f32;
        let dpi = drag.base_grid.space.dpi;
        if !drag.moving && dx_px.hypot(dy_px) < (6. * dpi).max(6.) {
            return true;
        }
        drag.moving = true;
        if let Ok(icon) = unsafe { LoadCursorW(None, IDC_SIZEALL) } {
            unsafe {
                SetCursor(Some(icon));
            }
        }
        let mut grid = drag.base_grid;
        let ok = grid.drag(drag.kind, dx_px / dpi, dy_px / dpi, false);
        drag.latest_grid = grid;
        drag.valid = ok;
        if let Some(bounds) = grid.get(drag.kind) {
            let kind = drag.kind;
            let screen = drag.screen;
            let tile = &mut self.tiles[kind as usize];
            tile.hover = Hover::Drag(ok);
            let _ = tile.place_during_drag(kind, screen, bounds, library);
        }
        true
    }
    pub fn end_drag(
        &mut self,
        cursor: POINT,
        library: &super::launcher::Library,
    ) -> Option<DragResult> {
        let _ = self.move_drag(cursor, library);
        let mut drag = self.drag.take()?;
        let _ = unsafe { ReleaseCapture() };
        if !drag.moving {
            return Some(DragResult::Click(drag.kind));
        }
        let kind = drag.kind;
        let tile = &mut self.tiles[kind as usize];
        tile.hover = Hover::None;
        if drag.valid {
            drag.layout.remember(&drag.latest_grid);
            if let Some(bounds) = drag.latest_grid.get(kind) {
                let _ = tile.place_during_drag(kind, drag.screen, bounds, library);
            }
            self.last = None;
            Some(DragResult::Moved(Some(drag.layout)))
        } else {
            if let Some(bounds) = drag.base_grid.get(kind) {
                let _ = tile.place_during_drag(kind, drag.screen, bounds, library);
            }
            Some(DragResult::Moved(None))
        }
    }
    pub fn cancel_drag(&mut self, library: &super::launcher::Library) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        let _ = unsafe { ReleaseCapture() };
        let tile = &mut self.tiles[drag.kind as usize];
        tile.hover = Hover::None;
        if let Some(bounds) = drag.base_grid.get(drag.kind) {
            let _ = tile.place_during_drag(drag.kind, drag.screen, bounds, library);
        }
    }
    pub fn interactive(&self, hwnd: HWND) -> Option<Widget> {
        ALL.into_iter().find(|&kind| {
            (kind.configurable() || kind.app())
                && self.tiles[kind as usize]
                    .window
                    .as_ref()
                    .is_some_and(|window| window.0 == hwnd)
        })
    }
    pub fn hover_state(
        &self,
        kind: Widget,
        library: &super::launcher::Library,
        point: [f32; 2],
    ) -> Hover {
        let Some((_, w, h, data, shape, _, caption, _, _)) =
            self.tiles[kind as usize].last.as_ref()
        else {
            return Hover::None;
        };
        let pad = cards::label_padding(*w as f32, *caption);
        let body = [pad, 0., pad + *w as f32, *h as f32 - caption];
        if point[0] < body[0] || point[0] > body[2] || point[1] < body[1] || point[1] > body[3] {
            return Hover::None;
        }
        if let Content::Station(card) = data {
            return Hover::Station(card.action(*shape, body, point));
        }
        if let Content::Launcher(id, ratio) = data
            && let Some(entry) = library.get(*id)
            && entry.folder
        {
            let folder_rect = super::launcher::folder_body(body, entry.items.len());
            if let Some(i) = super::launcher::icon_slots(
                folder_rect,
                entry.items.len(),
                true,
                *ratio,
            )
            .iter()
            .position(|slot| {
                let [l, t, r, b] = slot.cell;
                slot.direct && point[0] >= l && point[0] <= r && point[1] >= t && point[1] <= b
            }) {
                return Hover::Slot(i);
            }
            return Hover::None;
        }
        Hover::Tile
    }
    pub fn on_mouse_move(
        &mut self,
        hwnd: HWND,
        point: [f32; 2],
        library: &super::launcher::Library,
    ) -> bool {
        let Some(kind) = self.interactive(hwnd) else {
            return false;
        };
        let hover = self.hover_state(kind, library, point);
        let cursor = if hover != Hover::None {
            IDC_HAND
        } else {
            IDC_ARROW
        };
        if let Ok(icon) = unsafe { LoadCursorW(None, cursor) } {
            unsafe {
                SetCursor(Some(icon));
            }
        }
        let mut tracking = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        let _ = unsafe { TrackMouseEvent(&mut tracking) };
        let tile = &mut self.tiles[kind as usize];
        if tile.hover != hover {
            tile.hover = hover;
            let _ = tile.repaint(kind, library);
        }
        true
    }
    pub fn on_mouse_leave(&mut self, hwnd: HWND, library: &super::launcher::Library) -> bool {
        let Some(kind) = self.interactive(hwnd) else {
            return false;
        };
        let tile = &mut self.tiles[kind as usize];
        if tile.hover != Hover::None {
            tile.hover = Hover::None;
            let _ = tile.repaint(kind, library);
        }
        true
    }
    pub fn clicked_icon(
        &self,
        kind: Widget,
        entry: &super::launcher::Entry,
        point: [f32; 2],
    ) -> Option<usize> {
        if !entry.folder {
            return Some(0);
        }
        let (_, w, h, Content::Launcher(_, ratio), _, _, caption, _, _) =
            self.tiles[kind as usize].last.as_ref()?
        else {
            return None;
        };
        let pad = cards::label_padding(*w as f32, *caption);
        let folder_rect = super::launcher::folder_body(
            [pad, 0., pad + *w as f32, *h as f32 - caption],
            entry.items.len(),
        );
        super::launcher::icon_slots(
            folder_rect,
            entry.items.len(),
            true,
            *ratio,
        )
        .iter()
        .position(|slot| {
            let [l, t, r, b] = slot.cell;
            slot.direct && point[0] >= l && point[0] <= r && point[1] >= t && point[1] <= b
        })
    }
    pub fn card_shape(&self, kind: Widget) -> Option<Shape> {
        self.tiles[kind as usize].last.as_ref()?.4
    }
    pub fn card_bounds(&self, kind: Widget) -> Option<[f32; 4]> {
        let (_, w, h, _, _, _, caption, _, _) = self.tiles[kind as usize].last.as_ref()?;
        let pad = cards::label_padding(*w as f32, *caption);
        Some([pad, 0., pad + *w as f32, *h as f32 - caption])
    }
    pub fn screen_rect(&self, kind: Widget) -> Option<RECT> {
        let (pos, w, h, _, _, _, caption, _, _) = self.tiles[kind as usize].last.as_ref()?;
        let pad = cards::label_padding(*w as f32, *caption) as i32;
        Some(RECT {
            left: pos.x + pad,
            top: pos.y,
            right: pos.x + pad + *w,
            bottom: pos.y + *h - (*caption as i32),
        })
    }
    pub fn invalidate(&mut self) {
        self.next = None;
    }
    // Only used by the isolated preview report. Inspect the actual windows
    // rather than reporting the number of enabled settings as a success.
    pub fn verification(&self) -> serde_json::Value {
        let mut below = desktop_anchor();
        let mut shown = 0;
        let mut in_order = 0;
        for kind in ALL {
            let Some(window) = &self.tiles[kind as usize].window else { continue };
            let hwnd = window.0;
            unsafe {
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool()
                    && GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_CHILD.0 == 0
                    && ex & WS_EX_TOPMOST.0 == 0 && ex & WS_EX_LAYERED.0 != 0
                    && self.interactive(hwnd) == Some(kind)
                {
                    shown += 1;
                }
                if below.is_some() && GetWindow(hwnd, GW_HWNDNEXT).ok() == below {
                    in_order += 1;
                }
            }
            below = Some(hwnd);
        }
        serde_json::json!({
            "enabled": self.last.map_or(0, |l| l.count()),
            "anchor": desktop_anchor().is_some(),
            "mounted": self.tiles.iter().filter(|t| t.window.is_some()).count(),
            "last_error": self.last_error,
            "visible": shown,
            "above_desktop": in_order,
        })
    }
    pub fn scroll_card(&mut self, hwnd: HWND, delta: i16) -> bool {
        let Some(kind) = self.interactive(hwnd) else { return false };
        let tile = &mut self.tiles[kind as usize];
        let Some((_, _, _, Content::Station(card), shape, _, _, _, font)) = &tile.last else {
            return false;
        };
        let Some(limit) = card.scroll_limit(*shape, font.as_deref()) else { return false };
        let step = -(delta.signum() as isize);
        tile.scroll = tile.scroll.min(limit).saturating_add_signed(step).min(limit);
        tile.hover = Hover::None;
        self.invalidate();
        true
    }
    pub fn poll(
        &mut self,
        instance: HINSTANCE,
        config: Layout,
        info: &Info,
        track: Option<&Track>,
        now: Instant,
    ) {
        if self.drag.is_some() {
            return;
        }
        if self.last == Some(config) && self.next.is_some_and(|due| due > now) {
            return;
        }
        self.next = Some(now + Duration::from_secs(1));
        self.last = Some(config);
        self.last_error = None;
        if config.count() == 0 {
            self.tiles = std::array::from_fn(|_| Tile::default());
            return;
        }
        let display = crate::desktop_clock::layout::desktop_display();
        let Some(mut below) = desktop_anchor() else {
            self.tiles = std::array::from_fn(|_| Tile::default());
            return;
        };
        let t = unsafe { GetLocalTime() };
        let grid = config.arrange(display);
        for kind in ALL {
            let slot = &mut self.tiles[kind as usize];
            let Some(bounds) = grid.get(kind) else {
                *slot = Tile::default();
                continue;
            };
            let font = info.details.widget_font(kind);
            let shape = grid.shape(kind);
            let mut data = if kind.app() {
                let id = config.arrangement.app_id(kind);
                let folder = info.launchers.get(id).is_some_and(|entry| entry.folder);
                Content::Launcher(id, grid.icon_ratio(kind, folder))
            } else {
                Content::read(kind, t, Some(info), track)
            };
            if let Content::Station(card) = &mut data && slot.scroll > 0 {
                if !matches!(&slot.last, Some((_, _, _, Content::Station(old), s, _, _, _, old_font))
                    if *s == shape && old_font.as_deref() == font && old.same_list(card))
                {
                    slot.scroll = slot.scroll.min(card.scroll_limit(shape, font).unwrap_or(0));
                }
                card.scroll = slot.scroll;
            }
            match slot.update(
                instance,
                below,
                display.1,
                kind,
                bounds,
                data,
                &info.launchers,
                grid.caption(),
                shape,
                grid.radius,
                font.map(str::to_owned),
            ) {
                Ok(hwnd) => below = hwnd,
                Err(error) => {
                    self.last_error = Some((slot.stage, error.code().0));
                    *slot = Tile::default();
                }
            }
        }
    }
}
impl Tile {
    fn update(
        &mut self,
        instance: HINSTANCE,
        below: HWND,
        screen: RECT,
        kind: Widget,
        [l, t, r, b]: [f32; 4],
        data: Content,
        library: &super::launcher::Library,
        caption: f32,
        shape: Option<Shape>,
        radius: f32,
        font: Option<String>,
    ) -> Result<HWND> {
        if self
            .window
            .as_ref()
            .is_none_or(|w| !unsafe { IsWindow(Some(w.0)) }.as_bool())
        {
            let title = if kind == Widget::Clock {
                w!("Pudding Desktop Clock")
            } else {
                w!("Pudding Desktop Info")
            };
            self.stage = "create";
            self.window = Some(Window::new(instance, title, WS_EX_LAYERED)?);
            self.last = None;
        }
        let mounted = self.window.as_ref().unwrap();
        let hwnd = mounted.0;
        let pad = cards::label_padding(r - l, caption);
        let point = POINT {
            x: screen.left + l as i32 - pad as i32,
            y: screen.top + t as i32,
        };
        let (width, height) = ((r - l).round() as i32, (b - t).round() as i32);
        let window_width = width + 2 * pad as i32;
        let hover = self.hover;
        let next = (point, width, height, data, shape, radius, caption, hover, font);
        // A cached image does not guarantee the window still sits above Explorer.
        let visible = unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() };
        if self.last.as_ref() == Some(&next) && visible
            && unsafe { GetWindow(hwnd, GW_HWNDNEXT) }.ok() == Some(below)
        {
            return Ok(hwnd);
        }
        if !visible || self.last.as_ref().is_none_or(|v| {
            v.1 != width
                || v.2 != height
                || v.3 != next.3
                || v.4 != shape
                || v.5 != radius
                || v.6 != caption
                || v.7 != hover
                || v.8 != next.8
        }) {
            self.stage = "draw";
            let mut canvas = Drawing::new(window_width, height)?;
            canvas.begin(None, color(0, 0, 0, 0))?;
            cards::draw_widget_with_hover(
                &canvas,
                library,
                caption,
                kind,
                &next.3,
                shape,
                radius,
                [pad, 0., pad + r - l, b - t],
                hover,
                next.8.as_deref(),
            )?;
            canvas.finish()?;
            self.stage = "upload";
            canvas.show(hwnd, point, None)?;
        }
        if unsafe { IsIconic(hwnd) }.as_bool() {
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        }
        self.stage = "position";
        place_above(mounted, below, point, window_width, height)?;
        self.last = Some(next);
        Ok(hwnd)
    }
    fn repaint(&mut self, kind: Widget, library: &super::launcher::Library) -> Result<()> {
        let Some(mounted) = self.window.as_ref() else {
            return Ok(());
        };
        let Some((point, width, height, data, shape, radius, caption, last_hover, font)) =
            self.last.as_mut()
        else {
            return Ok(());
        };
        let hover = self.hover;
        if *last_hover == hover {
            return Ok(());
        }
        let pad = cards::label_padding(*width as f32, *caption);
        let window_width = *width + 2 * pad as i32;
        let mut canvas = Drawing::new(window_width, *height)?;
        canvas.begin(None, color(0, 0, 0, 0))?;
        cards::draw_widget_with_hover(
            &canvas,
            library,
            *caption,
            kind,
            data,
            *shape,
            *radius,
            [pad, 0., pad + *width as f32, *height as f32],
            hover,
            font.as_deref(),
        )?;
        canvas.finish()?;
        canvas.show(mounted.0, *point, None)?;
        *last_hover = hover;
        Ok(())
    }
    fn place_during_drag(
        &mut self,
        kind: Widget,
        screen: RECT,
        [l, t, r, _]: [f32; 4],
        library: &super::launcher::Library,
    ) -> Result<()> {
        let Some(mounted) = self.window.as_ref() else {
            return Ok(());
        };
        let Some((last_point, width, height, data, shape, radius, caption, last_hover, font)) =
            self.last.as_mut()
        else {
            return Ok(());
        };
        let pad = cards::label_padding(r - l, *caption);
        let point = POINT {
            x: screen.left + l as i32 - pad as i32,
            y: screen.top + t as i32,
        };
        let window_width = *width + 2 * pad as i32;
        let hover = self.hover;
        if *last_hover != hover || *last_point != point {
            if *last_hover != hover {
                let mut canvas = Drawing::new(window_width, *height)?;
                canvas.begin(None, color(0, 0, 0, 0))?;
                cards::draw_widget_with_hover(
                    &canvas,
                    library,
                    *caption,
                    kind,
                    data,
                    *shape,
                    *radius,
                    [pad, 0., pad + *width as f32, *height as f32],
                    hover,
                    font.as_deref(),
                )?;
                canvas.finish()?;
                canvas.show(mounted.0, point, None)?;
                *last_hover = hover;
            }
            mounted.move_to(point, window_width, *height)?;
            *last_point = point;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insertion_never_follows_a_topmost_window() {
        let normal = HWND(42usize as *mut _);
        assert_eq!(insert_after(Some(normal), false), normal);
        assert_eq!(insert_after(Some(normal), true), HWND_TOP);
        assert_eq!(insert_after(None, false), HWND_TOP);
    }

    #[test]
    fn desktop_cards_paint_visible_pixels_on_transparent_surfaces() {
        use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.unwrap();
        let info = Info::default();
        let now = unsafe { GetLocalTime() };
        let layout = Layout::current(&crate::appearance::Preferences::default());
        for kind in [Widget::Clock, Widget::Todo, Widget::Note, Widget::Date] {
            let data = Content::read(kind, now, Some(&info), None);
            let mut drawing = Drawing::new(320, 200).unwrap();
            drawing.begin(None, color(0, 0, 0, 0)).unwrap();
            cards::draw_widget_with_hover(
                &drawing, &info.launchers, 0., kind, &data, layout.frame_shape(kind),
                22., [0., 0., 320., 200.], Hover::None, None,
            ).unwrap();
            drawing.finish().unwrap();
            assert!(drawing.has_visible_pixels(), "{kind:?} drew only transparent pixels");
        }
        unsafe { RoUninitialize() };
    }

    #[test]
    fn first_add_survives_settings_round_trip() {
        use crate::appearance::Preferences;
        let screen = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let display = (screen, screen, 1.5, 32);
        let prefs = Preferences::default();
        let mut layout = Layout::current(&prefs);
        assert_eq!(layout.count(), 0);
        for kind in [Widget::Clock, Widget::Todo, Widget::Note] {
            layout.change(kind, ClockConfig { enabled: true, ..layout.get(kind) });
            layout.arrangement.custom = true;
            let grid = layout.arrange(display);
            assert!(grid.editable && grid.get(kind).is_some());
            layout.remember(&grid);
        }
        let saved = serde_json::Value::Object(
            layout.fields(&prefs).into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
        );
        let loaded: Preferences = serde_json::from_value(saved).unwrap();
        assert!(loaded.workspace.valid());
        let restored = Layout::current(&loaded);
        assert_eq!(restored.count(), 3);
        for kind in [Widget::Clock, Widget::Todo, Widget::Note] {
            assert_eq!(restored.arrange(display).get(kind), layout.arrange(display).get(kind));
        }
    }
}
