use crate::{
    appearance::App,
    desktop::{DragImage, Window},
    graphics::{CroppedIcon, Drawing, color, draw_attention_dot, rgba_color},
    popup::{self, Popup},
    shell::{self, Icon, Tile, identity::{self, executable_key}},
    shell_actions, tray_notifications,
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HINSTANCE, HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::DirectWrite::{
            DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS, DWriteCreateFactory,
            IDWriteFactory, IDWriteTextFormat,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, RegCloseKey, RegEnumKeyExW,
                RegGetValueW, RegOpenKeyExW, RRF_RT_REG_SZ,
            },
            Variant::VARIANT,
        },
        UI::{
            Accessibility::*,
            Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
            WindowsAndMessaging::*,
        },
    },
    core::{Interface, PCWSTR, PWSTR, Result, w},
};

struct TrayEntry {
    raw_name: String,
    registration: Option<tray_notifications::Registration>,
    display_name: String,
    exe_path: Option<String>,
    pin: App,
    unread: bool,
}

pub enum Action {
    LeftClick(TrayTarget, RECT),
    Context(TrayContext),
    Pin(App, POINT),
    Stored(String),
}

pub struct TrayContext {
    pub target: Option<TrayTarget>,
    pub cell: RECT,
    pub stored: Option<String>,
    pub name: String,
    pub image: Option<String>,
    pub exit_image: Option<String>,
}

#[derive(Clone)]
pub struct TrayTarget {
    pub name: String,
    target: tray_notifications::Target,
}

#[derive(Clone, Copy)]
pub enum NativeMenuAnchor {
    Above(RECT),
    Beside(RECT),
}

pub fn icon_menu_point(cell: RECT) -> POINT {
    POINT { x: cell.left + (cell.right - cell.left) / 2, y: cell.top }
}

pub struct NativeMenu {
    owner: u32,
    previous: Vec<(HWND, RECT)>,
    window: Option<HWND>,
    placement: NativeMenuAnchor,
    work: RECT,
    cell: RECT,
    gap: i32,
    until: Instant,
}

impl NativeMenu {
    pub fn open(
        target: TrayTarget, point: POINT, cell: RECT, placement: NativeMenuAnchor, work: RECT, gap: i32,
    ) -> Option<Self> {
        let owner = target.target.owner();
        let previous = app_popups(owner);
        target.target.click(true, point, cell).then(|| Self {
            owner,
            previous,
            window: None,
            placement,
            work,
            cell,
            gap,
            until: Instant::now() + Duration::from_millis(500),
        })
    }

    pub fn poll(&mut self, now: Instant) -> bool {
        if let Some(window) = self.window {
            return shell::window_owner(window) == self.owner && unsafe { IsWindowVisible(window).as_bool() };
        }
        if now >= self.until {
            return false;
        }
        if let Some((window, rect)) = self.new_popup() {
            if let Some(point) = self.popup_position(rect) {
                let _ = unsafe {
                    SetWindowPos(window, None, point.x, point.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE)
                };
            }
            self.window = Some(window);
        }
        true
    }

    fn new_popup(&self) -> Option<(HWND, RECT)> {
        app_popups(self.owner).into_iter().find(|candidate| !self.previous.contains(candidate))
    }

    fn popup_position(&self, rect: RECT) -> Option<POINT> {
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let (x, y) = match self.placement {
            NativeMenuAnchor::Above(anchor) => (anchor.left, anchor.top - self.gap - height),
            NativeMenuAnchor::Beside(parent) => {
                // Moving a visible, app-owned menu can interrupt its mouse tracking.
                if popup_near_tray_icon(rect, self.cell, self.work, self.gap) {
                    return None;
                }
                let placed = crate::menus::submenu_bounds(
                    self.work, parent, self.cell.top, width, height, self.gap,
                );
                (placed.left, placed.top)
            }
        };
        let point = POINT {
            x: x.clamp(self.work.left, (self.work.right - width).max(self.work.left)),
            y: y.clamp(self.work.top, (self.work.bottom - height).max(self.work.top)),
        };
        ((point.x, point.y) != (rect.left, rect.top)).then_some(point)
    }

    pub fn contains(&self, point: POINT) -> bool {
        self.owns_window(unsafe { WindowFromPoint(point) })
    }

    fn owns_window(&self, window: HWND) -> bool {
        if shell::window_owner(window) != self.owner {
            return false;
        }
        let root = unsafe { GetAncestor(window, GA_ROOT) };
        self.window == Some(root)
            || (!self.previous.iter().any(|&(window, _)| window == root)
                && app_popup_rect(root).is_some())
    }

    pub fn cancel(self, next: HWND) {
        let Some(window) = self.window.or_else(|| self.new_popup().map(|(window, _)| window))
            .filter(|window| shell::window_owner(*window) == self.owner)
        else {
            return;
        };
        unsafe {
            // Custom menus may only close when they lose focus. Dock and tray
            // windows don't take focus on click, so explicitly move it if needed.
            if GetForegroundWindow() == window || self.owns_window(GetForegroundWindow()) {
                let _ = SetForegroundWindow(next);
            }
            let _ = SendNotifyMessageW(window, WM_CANCELMODE, WPARAM(0), LPARAM(0));
        }
    }
}

fn popup_near_tray_icon(rect: RECT, cell: RECT, work: RECT, gap: i32) -> bool {
    let on_screen = rect.left >= work.left && rect.top >= work.top
        && rect.right <= work.right && rect.bottom <= work.bottom;
    on_screen
        && rect.left <= cell.right + gap && rect.right >= cell.left - gap
        && rect.top <= cell.bottom + gap && rect.bottom >= cell.top - gap
}

fn app_popups(owner: u32) -> Vec<(HWND, RECT)> {
    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> windows::core::BOOL {
        let (owner, windows) = unsafe { &mut *(data.0 as *mut (u32, Vec<(HWND, RECT)>)) };
        if shell::window_owner(window) == *owner && let Some(rect) = app_popup_rect(window) {
            windows.push((window, rect));
        }
        true.into()
    }
    let mut data = (owner, Vec::<(HWND, RECT)>::new());
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut data as *mut _ as isize)) };
    data.1
}

fn app_popup_rect(window: HWND) -> Option<RECT> {
    unsafe {
        if !IsWindowVisible(window).as_bool() {
            return None;
        }
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        if ex & WS_EX_APPWINDOW.0 != 0 {
            return None;
        }
        // The application can use a native menu, a tool window, or an owned popup.
        let mut class = [0; 16];
        let length = GetClassNameW(window, &mut class).max(0) as usize;
        if class[..length].iter().copied().eq("SysShadow".encode_utf16()) {
            return None;
        }
        let system_menu = class[..length].iter().copied().eq("#32768".encode_utf16());
        let floating_menu = style & (WS_SYSMENU.0 | WS_THICKFRAME.0) == 0
            && (ex & WS_EX_TOPMOST.0 != 0 || (style & WS_POPUP.0 != 0
                && (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 || GetWindow(window, GW_OWNER).is_ok())));
        if !system_menu && !floating_menu {
            return None;
        }
        let mut rect = RECT::default();
        GetWindowRect(window, &mut rect).ok()?;
        (rect.right - rect.left > 16 && rect.bottom - rect.top > 16).then_some(rect)
    }
}

struct TrayIcon {
    native: Icon,
    artwork: Option<CroppedIcon>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Empty,
    Grid,
}

struct TrayTooltip {
    window: Window,
    canvas: Drawing,
    factory: IDWriteFactory,
    font: IDWriteTextFormat,
    content: Option<(String, bool)>,
    origin: Option<(i32, i32)>,
    width: i32,
    scale: f32,
}

impl TrayTooltip {
    fn new(instance: HINSTANCE, scale: f32) -> Result<Self> {
        Ok(Self {
            window: Window::new(
                instance,
                w!("Pudding Tray Caption"),
                WS_EX_LAYERED | WS_EX_TRANSPARENT,
            )?,
            canvas: Drawing::new((228. * scale).round() as i32, (26. * scale).round() as i32)?,
            factory: unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? },
            font: popup::ui_font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?,
            content: None,
            origin: None,
            width: 0,
            scale,
        })
    }

    fn show(&mut self, name: &str, work: RECT, center_x: i32, popup_top: i32, light: bool) -> Result<()> {
        let label = if name.is_empty() { "托盘应用" } else { name };
        let p = |v: f32| v * self.scale;
        let height = p(26.).round();
        let changed = !self
            .content
            .as_ref()
            .is_some_and(|(cur, cur_light)| cur == label && *cur_light == light);
        if changed {
            let text: Vec<u16> = label.encode_utf16().collect();
            let layout = unsafe {
                self.factory
                    .CreateTextLayout(&text, &self.font, p(206.), height)?
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            unsafe { layout.GetMetrics(&mut metrics)? };
            self.width = ((metrics.widthIncludingTrailingWhitespace + p(20.)).ceil() as i32)
                .clamp(1, p(228.).round() as i32);
            let width = self.width as f32;
            let (fill, ink, edge) = if light {
                (
                    [248, 250, 252, 244],
                    [24, 26, 31, 255],
                    [[255, 255, 255, 186], [0, 0, 0, 34], [0, 0, 0, 24]],
                )
            } else {
                (
                    [16, 20, 25, 224],
                    [244, 248, 250, 255],
                    [
                        [243, 255, 249, 58],
                        [191, 212, 213, 30],
                        [230, 250, 240, 20],
                    ],
                )
            };
            self.canvas.begin(None, color(0, 0, 0, 0))?;
            self.canvas.tile([0., 0., width, height], p(10.), rgba_color(fill));
            let border = self.canvas.gradient(
                0.,
                height,
                &[(0., edge[0]), (0.45, edge[1]), (1., edge[2])],
            )?;
            self.canvas.outline(
                [p(0.5), p(0.5), width - p(0.5), height - p(0.5)],
                p(9.5),
                p(1.),
                &border,
            );
            self.canvas.formatted_text(
                &text,
                [p(10.), 0., width - p(10.), height],
                rgba_color(ink),
                &self.font,
            );
            self.canvas.finish()?;
            self.content = Some((label.to_owned(), light));
        }
        let gap = p(6.).round() as i32;
        let x = (center_x - self.width / 2).clamp(work.left, (work.right - self.width).max(work.left));
        let y = (popup_top - gap - height as i32).max(work.top);
        if changed || self.origin != Some((x, y)) {
            let point = POINT { x, y };
            self.canvas.show_alpha(self.window.0, point, None, 255)?;
            if self.origin.is_none() {
                self.window
                    .place(point, p(228.).round() as i32, height as i32, HWND_TOPMOST)?;
            }
            self.origin = Some((x, y));
        }
        Ok(())
    }

    fn hide(&mut self) {
        if self.origin.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.window.0, SW_HIDE);
            }
        }
    }
}

impl Drop for TrayTooltip {
    fn drop(&mut self) {
        self.hide();
    }
}

pub struct Panel {
    instance: HINSTANCE,
    popup: Popup,
    work: RECT,
    revision: u64,
    entries: Vec<TrayEntry>,
    empty_message: &'static str,
    icons: HashMap<usize, TrayIcon>,
    layout: Layout,
    page: usize,
    empty_font: IDWriteTextFormat,
    badge_font: IDWriteTextFormat,
    tooltip: Option<TrayTooltip>,
    hovered: Option<usize>,
    pressed: Option<usize>,
    press_origin: Option<POINT>,
    drag_point: Option<POINT>,
    drag_image: Option<DragImage>,
    hover_anim: Vec<f32>,
    last_tick: Instant,
    width: f32,
    cells: Vec<[f32; 4]>,
}

const MAX_COLS: usize = 4;
const MAX_ROWS: usize = 5;
const PAGE_SIZE: usize = MAX_COLS * MAX_ROWS;
const CELL_W: f32 = 42.;
const CELL_H: f32 = 42.;
const ICON_SIZE: f32 = 20.5;
const ICON_MAX_SIZE: f32 = 22.5;
const ICON_INK_SIZE: f32 = 19.;
const GAP: f32 = 4.;
const PAD: f32 = 8.;
const PAGE_DOTS_H: f32 = 14.;
const EMPTY_WIDTH: f32 = 156.;
const EMPTY_HEIGHT: f32 = 44.;
pub const PIN_PREFIX: &str = "pudding:tray:";

fn tray_layout(count: usize) -> (Layout, f32, f32, Vec<[f32; 4]>) {
    if count == 0 {
        return (Layout::Empty, EMPTY_WIDTH, EMPTY_HEIGHT, Vec::new());
    }
    let visible = count.min(PAGE_SIZE);
    let cols = visible.min(MAX_COLS);
    let rows = visible.div_ceil(cols);
    let grid_w = cols as f32 * CELL_W + (cols - 1) as f32 * GAP;
    let grid_h = rows as f32 * CELL_H + (rows - 1) as f32 * GAP;
    let width = PAD * 2. + grid_w;
    let height = PAD * 2. + grid_h + if count > PAGE_SIZE { PAGE_DOTS_H } else { 0. };
    let cells = (0..visible)
        .map(|index| {
            let x = PAD + (index % cols) as f32 * (CELL_W + GAP);
            let y = PAD + (index / cols) as f32 * (CELL_H + GAP);
            [x, y, x + CELL_W, y + CELL_H]
        })
        .collect();
    (Layout::Grid, width, height, cells)
}

impl Panel {
    pub fn open(
        instance: windows::Win32::Foundation::HINSTANCE,
        anchor: POINT,
        work: RECT,
        scale: f32,
        tint: [u8; 4],
        stored: &[&Tile],
        is_unread: impl Fn(&Tile) -> bool,
    ) -> Result<Self> {
        let empty_message = "暂无托盘应用";
        let (revision, mut entries) = list_entries();
        attach_stored_apps(&mut entries, stored, is_unread);
        let (layout, width, height, cells) = tray_layout(entries.len());
        let mut popup = Popup::new(
            instance,
            w!("Pudding Rust Tray Overflow"),
            width,
            height,
            scale,
            Some(tint),
        )?;
        popup.set_radius(16.);
        let mut centered = anchor;
        centered.x -= (width * scale * 0.5).round() as i32;
        popup.place_above(centered, work, false);
        let empty_font = popup::ui_font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        unsafe { empty_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
        let badge_font = popup::ui_font(11.5, scale, DWRITE_FONT_WEIGHT_MEDIUM)?;
        unsafe { badge_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
        let mut icons = HashMap::new();
        for (i, entry) in entries.iter().enumerate() {
            let icon = entry.registration.as_ref().and_then(tray_notifications::Registration::icon)
                .or_else(|| stored.iter().find(|tile| tile.app.id == entry.pin.id).map(|tile| shell::icon(tile)))
                .or_else(|| entry.exe_path.as_deref().and_then(shell::file_icon));
            if let Some(icon) = icon.filter(|icon| !icon.0.is_invalid()) {
                let artwork = popup.canvas.cropped_icon_bitmap(icon.0).ok();
                icons.insert(i, TrayIcon { native: icon, artwork });
            }
        }
        let cell_count = cells.len();
        let mut panel = Self {
            instance,
            popup,
            work,
            revision,
            entries,
            empty_message,
            icons,
            layout,
            page: 0,
            empty_font,
            badge_font,
            tooltip: None,
            hovered: None,
            pressed: None,
            press_origin: None,
            drag_point: None,
            drag_image: None,
            hover_anim: vec![0.; cell_count],
            last_tick: Instant::now(),
            width,
            cells,
        };
        panel.paint()?;
        Ok(panel)
    }

    pub(crate) fn capture(&self, path: &Path) -> std::io::Result<()> {
        self.popup.canvas.preview_bmp(path)
    }

    fn update_tooltip(&mut self) {
        let show = !self.popup.is_closed() && !self.tracking_press();
        if let (true, Some(index)) = (show, self.hovered)
            && let Some(entry) = self.entries.get(self.page * PAGE_SIZE + index)
            && let Some(&rect) = self.cells.get(index)
        {
            if self.tooltip.is_none() {
                self.tooltip = TrayTooltip::new(self.instance, self.popup.scale).ok();
            }
            if let Some(tooltip) = &mut self.tooltip {
                let center_x = self.popup.origin.x
                    + self.popup.pixel((rect[0] + rect[2]) * 0.5).round() as i32;
                let _ = tooltip.show(
                    &entry.display_name,
                    self.work,
                    center_x,
                    self.popup.origin.y,
                    self.popup.light,
                );
            }
        } else if let Some(tooltip) = &mut self.tooltip {
            tooltip.hide();
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.popup.hwnd()
    }

    pub fn registrations_changed(&self) -> bool {
        self.revision != tray_notifications::revision()
    }

    pub fn contains(&self, point: POINT) -> bool {
        self.popup.local(point).is_some()
    }

    pub fn menu_anchor(&self, point: POINT) -> (POINT, RECT) {
        let top = self.hit(point).map_or(0., |i| self.cells[i][1]);
        let origin = self.popup.origin;
        (POINT { x: origin.x, y: origin.y + self.popup.pixel(top).round() as i32 }, self.popup.bounds())
    }

    pub fn tick(&mut self, now: Instant) -> Result<bool> {
        let mut active = self.popup.tick(now)?;
        if self.hovered.is_some() && !self.tracking_press() {
            let mut cursor = POINT::default();
            if unsafe { GetCursorPos(&mut cursor) }.is_ok() && self.popup.local(cursor).is_none() {
                self.hovered = None;
                self.update_tooltip();
            }
        }
        let dt = now
            .saturating_duration_since(self.last_tick)
            .as_secs_f32()
            .clamp(0.001, 0.05);
        self.last_tick = now;
        let factor = 1. - (-dt * 18.).exp();
        let mut dirty = false;
        for (index, anim) in self.hover_anim.iter_mut().enumerate() {
            let target = if self.hovered == Some(index) || self.pressed == Some(index) {
                1.
            } else {
                0.
            };
            let delta = target - *anim;
            if delta.abs() > 0.004 {
                *anim += delta * factor;
                dirty = true;
                active = true;
            } else if (*anim - target).abs() > 0. {
                *anim = target;
                dirty = true;
            }
        }
        if dirty && !self.popup.is_closed() {
            self.paint()?;
        }
        Ok(active)
    }

    pub fn begin_close(&mut self) {
        if let Some(tooltip) = &mut self.tooltip {
            tooltip.hide();
        }
        self.cancel_press();
        self.popup.begin_close();
    }

    pub fn is_closed(&self) -> bool {
        self.popup.is_closed()
    }

    fn hit(&self, point: POINT) -> Option<usize> {
        let (x, y) = self.popup.local(point)?;
        self.cells
            .iter()
            .take(self.entries.len().saturating_sub(self.page * PAGE_SIZE))
            .position(|bounds| x >= bounds[0] && x < bounds[2] && y >= bounds[1] && y < bounds[3])
    }

    pub fn update_unread(&mut self, ids: &HashSet<&str>) -> Result<()> {
        let mut changed = false;
        for entry in &mut self.entries {
            let unread = entry.pin.in_tray && ids.contains(entry.pin.id.as_str());
            changed |= entry.unread != unread;
            entry.unread = unread;
        }
        if changed {
            self.paint()?;
        }
        Ok(())
    }

    pub fn turn_page(&mut self, delta: i16) -> Result<()> {
        let pages = self.entries.len().div_ceil(PAGE_SIZE);
        if pages < 2 || self.tracking_press() { return Ok(()); }
        let next = self.page.saturating_add_signed(-isize::from(delta.signum())).min(pages - 1);
        if next != self.page {
            self.page = next;
            self.hovered = None;
            self.pressed = None;
            self.hover_anim.fill(0.);
            self.update_tooltip();
            self.paint()?;
        }
        Ok(())
    }

    pub fn drag_point(&self) -> Option<POINT> {
        self.drag_point
    }

    pub fn tracking_press(&self) -> bool {
        self.press_origin.is_some()
    }

    fn moved_from_press(&self, point: POINT) -> bool {
        self.press_origin.is_some_and(|origin| unsafe {
            (point.x - origin.x).abs() >= GetSystemMetrics(SM_CXDRAG)
                || (point.y - origin.y).abs() >= GetSystemMetrics(SM_CYDRAG)
        })
    }

    pub fn cancel_press(&mut self) {
        self.drag_image = None;
        self.press_origin = None;
        self.drag_point = None;
        self.pressed = None;
        if unsafe { GetCapture() } == self.hwnd() {
            let _ = unsafe { ReleaseCapture() };
        }
    }

    pub fn hover(&mut self, point: POINT) -> Result<bool> {
        if self.tracking_press() && (self.drag_point.is_some()
            || (self.moved_from_press(point) && self.hit(point) != self.pressed)) {
            let started = self.drag_point.is_none();
            let changed = self.drag_point != Some(point);
            self.drag_point = Some(point);
            if started && let Some(index) = self.pressed.map(|i| self.page * PAGE_SIZE + i) {
                if let Some(tooltip) = &mut self.tooltip {
                    tooltip.hide();
                }
                self.drag_image = DragImage::show(
                    self.instance, point, self.popup.pixel(36.).round() as i32,
                    self.icons.get(&index).map(|icon| icon.native.0),
                    &self.entries[index].display_name, self.popup.light,
                ).ok();
                self.paint()?;
            } else if let Some(image) = &mut self.drag_image {
                image.follow(point);
            }
            return Ok(changed);
        }
        let next = self.hit(point);
        if next != self.hovered {
            self.hovered = next;
            self.update_tooltip();
            self.paint()?;
        }
        Ok(false)
    }

    pub fn down(&mut self, point: POINT, allow_drag: bool) -> Result<()> {
        self.cancel_press();
        let hit = self.hit(point);
        self.hovered = hit;
        self.pressed = hit;
        if allow_drag && hit.is_some() {
            self.press_origin = Some(point);
            unsafe { SetCapture(self.hwnd()) };
        }
        self.update_tooltip();
        self.paint()
    }

    pub fn release(&mut self, point: POINT, right_click: bool) -> Option<Action> {
        if let Some(tooltip) = &mut self.tooltip {
            tooltip.hide();
        }
        let hit = self.hit(point);
        let dragged = self.drag_point.is_some() || (self.moved_from_press(point) && hit != self.pressed);
        let pressed = self.pressed;
        self.cancel_press();
        if dragged && !right_click {
            if self.contains(point) { return None; }
            let entry = self.entries.get(self.page * PAGE_SIZE + pressed?)?;
            return Some(Action::Pin(entry.pin.clone(), point));
        }
        if !right_click && hit != pressed {
            let _ = self.paint();
            return None;
        }
        let index = hit?;
        let entry = self.entries.get(self.page * PAGE_SIZE + index)?;
        let target = entry.registration.as_ref().filter(|icon| icon.interactive()).map(|icon| {
            TrayTarget { name: entry.display_name.clone(), target: icon.target }
        });
        let cell = self.screen_bounds(self.cells[index]);
        if right_click {
            return Some(Action::Context(TrayContext {
                target,
                cell,
                stored: entry.pin.in_tray.then(|| entry.pin.id.clone()),
                name: entry.pin.name.clone(),
                image: entry.pin.image_path.clone(),
                exit_image: entry.pin.image_path.as_deref().and_then(running_exit_image),
            }));
        }
        if let Some(target) = target {
            Some(Action::LeftClick(target, cell))
        } else {
            entry.pin.in_tray.then(|| Action::Stored(entry.pin.id.clone()))
        }
    }

    fn screen_bounds(&self, rect: [f32; 4]) -> RECT {
        let origin = self.popup.origin;
        let [left, top] = self.popup.point([rect[0], rect[1]]);
        let [right, bottom] = self.popup.point([rect[2], rect[3]]);
        RECT {
            left: origin.x + left.round() as i32,
            top: origin.y + top.round() as i32,
            right: origin.x + right.round() as i32,
            bottom: origin.y + bottom.round() as i32,
        }
    }

    pub fn paint(&mut self) -> Result<()> {
        self.popup.surface()?;
        let p = &self.popup;
        let muted = p.muted();
        let shade = if p.light { 0 } else { 255 };
        let mut icon_pass = Vec::new();

        match self.layout {
            Layout::Empty => {
                p.text(
                    self.empty_message,
                    [10., 0., self.width - 10., EMPTY_HEIGHT],
                    muted,
                    &self.empty_font,
                );
            }
            Layout::Grid => {
                let start = self.page * PAGE_SIZE;
                let pages = self.entries.len().div_ceil(PAGE_SIZE);
                for (index, (entry, &rect)) in self.entries[start..].iter().zip(&self.cells).enumerate() {
                    let t = self.hover_anim.get(index).copied().unwrap_or(0.);
                    let is_pressed = self.pressed == Some(index);
                    let is_dragging = is_pressed && self.drag_point.is_some();
                    let center = [
                        (rect[0] + rect[2]) / 2.,
                        (rect[1] + rect[3]) / 2.,
                    ];
                    if is_dragging || is_pressed || t > 0.004 {
                        let px = p.rect(rect);
                        let top_a = if is_dragging {
                            if p.light { 22 } else { 30 }
                        } else if is_pressed {
                            if p.light { 26 } else { 36 }
                        } else {
                            ((if p.light { 18. } else { 26. }) * t).round() as u8
                        };
                        let bot_a = if is_dragging {
                            if p.light { 12 } else { 16 }
                        } else if is_pressed {
                            if p.light { 16 } else { 22 }
                        } else {
                            ((if p.light { 10. } else { 12. }) * t).round() as u8
                        };
                        let hl = if p.light { [0, 0, 0] } else { [236, 248, 244] };
                        if let Ok(brush) = p.canvas.gradient(
                            px[1],
                            px[3],
                            &[(0., [hl[0], hl[1], hl[2], top_a]), (1., [hl[0], hl[1], hl[2], bot_a])],
                        ) {
                            p.canvas.fill_gradient(px, p.pixel(11.), &brush);
                        } else {
                            p.tile(rect, 11., [hl[0], hl[1], hl[2], top_a]);
                        }
                        if is_dragging {
                            p.stroke(rect, 11., [hl[0], hl[1], hl[2], 46]);
                        }
                    }
                    let scale_factor = if is_pressed {
                        0.92
                    } else {
                        1. + 0.08 * t
                    };
                    if !is_dragging || self.drag_image.is_none() {
                        self.paint_entry_icon(start + index, entry, center, scale_factor, &mut icon_pass);
                    }
                }
                if pages > 1 {
                    let dot_y = p.height - PAGE_DOTS_H * 0.5 - 2.;
                    let dot_gap = 5.;
                    let total_w = (pages - 1) as f32 * 4. + 10. + (pages - 1) as f32 * dot_gap;
                    let mut dx = (self.width - total_w) * 0.5;
                    for i in 0..pages {
                        let w = if i == self.page { 10. } else { 4. };
                        let alpha = if i == self.page { 190 } else { 64 };
                        p.tile([dx, dot_y - 2., dx + w, dot_y + 2.], 2., [shade, shade, shade, alpha]);
                        dx += w + dot_gap;
                    }
                }
            }
        }

        p.canvas.finish()?;
        for (hicon, x, y, size) in icon_pass {
            p.canvas.icon(
                hicon,
                p.pixel(x).round() as i32,
                p.pixel(y).round() as i32,
                p.pixel(size).round() as i32,
            );
        }
        self.popup.show()
    }

    fn paint_entry_icon(
        &self,
        index: usize,
        entry: &TrayEntry,
        center: [f32; 2],
        scale_factor: f32,
        icon_pass: &mut Vec<(windows::Win32::UI::WindowsAndMessaging::HICON, f32, f32, f32)>,
    ) {
        let p = &self.popup;
        let shade = if p.light { 0 } else { 255 };
        let scaled_icon = ICON_SIZE * scale_factor;
        let badge = centered_bounds(center, [scaled_icon; 2]);
        match self.icons.get(&index) {
            Some(TrayIcon { artwork: Some(image), .. }) => {
                let size = unsafe { image.bitmap.GetPixelSize() };
                let width = size.width as f32;
                let height = size.height as f32;
                let longest = width.max(height);
                // A small lift for sparse artwork keeps it legible beside solid icons.
                let scale = (ICON_INK_SIZE / image.ink_area.sqrt())
                    .clamp(ICON_SIZE / longest, ICON_MAX_SIZE / longest)
                    * scale_factor;
                let bounds = centered_bounds(center, [width * scale, height * scale]);
                p.canvas
                    .bitmap(&image.bitmap, bounds.map(|value| p.pixel(value)));
            }
            Some(icon) => {
                icon_pass.push((icon.native.0, badge[0], badge[1], scaled_icon))
            }
            None => {
                let initial = entry
                    .display_name
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().to_string())
                    .unwrap_or_else(|| "•".into());
                p.tile(
                    badge,
                    scaled_icon / 2.,
                    [shade, shade, shade, if p.light { 16 } else { 22 }],
                );
                p.text(&initial, badge, p.ink(), &self.badge_font);
            }
        }
        if entry.unread {
            let corner = [p.pixel(center[0] + 12.), p.pixel(center[1] - 11.)];
            draw_attention_dot(&p.canvas, corner, p.pixel(3.), p.pixel(1.), p.light);
        }
    }
}

fn centered_bounds([cx, cy]: [f32; 2], [width, height]: [f32; 2]) -> [f32; 4] {
    let (half_w, half_h) = (width / 2., height / 2.);
    [cx - half_w, cy - half_h, cx + half_w, cy + half_h]
}

fn clean_tooltip(raw: &str) -> String {
    let first_line = raw
        .split(['\r', '\n'])
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("");
    first_line.trim_end_matches('#').trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_popup_keeps_a_usable_native_position() {
        let work = RECT { left: -1920, top: 0, right: 0, bottom: 1040 };
        let cell = RECT { left: -550, top: 870, right: -484, bottom: 936 };
        let near = RECT { left: -520, top: 530, right: -205, bottom: 903 };
        assert!(popup_near_tray_icon(near, cell, work, 9));

        let far = RECT { left: -315, right: 0, ..near };
        assert!(!popup_near_tray_icon(far, cell, work, 9));

        let clipped = RECT { left: -200, right: 115, ..near };
        let edge_cell = RECT { left: -226, right: -160, ..cell };
        assert!(!popup_near_tray_icon(clipped, edge_cell, work, 9));
    }

    #[test]
    fn chat_tray_labels_allow_account_details_but_exclude_other_apps() {
        assert!(chat_tooltip_matches("QQ：在线\n帐号", &["QQ"]));
        assert!(chat_tooltip_matches("微信", &["微信", "WeChat"]));
        assert!(chat_tooltip_matches("wechat (2)", &["微信", "WeChat"]));
        assert!(!chat_tooltip_matches("QQ音乐", &["QQ"]));
        assert!(!chat_tooltip_matches("微信输入法", &["微信"]));
        assert!(!chat_tooltip_matches("", &["微信"]));
    }

    #[test]
    fn taskbar_status_distinguishes_attention_from_window_text() {
        assert!(taskbar_requested_attention("已请求注意"));
        assert!(taskbar_requested_attention("Attention requested"));
        assert!(!taskbar_requested_attention("微信 - 1 个运行窗口"));
        assert!(!taskbar_requested_attention(""));
    }

    #[test]
    fn tray_layout_uses_compact_adaptive_grid_and_pagination() {
        let (layout, width, height, empty) = tray_layout(0);
        assert!(layout == Layout::Empty);
        assert_eq!((width, height), (EMPTY_WIDTH, EMPTY_HEIGHT));
        assert!(empty.is_empty());

        let (layout, width, height, three) = tray_layout(3);
        assert!(layout == Layout::Grid);
        assert_eq!(three.len(), 3);
        assert_eq!(width, PAD * 2. + 3. * CELL_W + 2. * GAP);
        assert_eq!(height, PAD * 2. + CELL_H);
        assert_eq!(three[0], [PAD, PAD, PAD + CELL_W, PAD + CELL_H]);

        let (layout, width, height, five) = tray_layout(5);
        assert!(layout == Layout::Grid);
        assert_eq!(five.len(), 5);
        assert_eq!(width, PAD * 2. + 4. * CELL_W + 3. * GAP);
        assert_eq!(height, PAD * 2. + 2. * CELL_H + GAP);
        assert_eq!(five[4][0], five[0][0]);
        assert_eq!(five[4][1], five[0][3] + GAP);

        let (layout, width, height, six) = tray_layout(6);
        assert!(layout == Layout::Grid);
        assert_eq!(six.len(), 6);
        assert_eq!(width, PAD * 2. + 4. * CELL_W + 3. * GAP);
        assert_eq!(height, PAD * 2. + 2. * CELL_H + GAP);

        let (layout, _, height, paged) = tray_layout(25);
        assert!(layout == Layout::Grid);
        assert_eq!(paged.len(), PAGE_SIZE);
        assert_eq!(
            height,
            PAD * 2. + MAX_ROWS as f32 * CELL_H + (MAX_ROWS - 1) as f32 * GAP + PAGE_DOTS_H
        );
    }
    use crate::{appearance::App, shell::Indicator};

    fn tile(id: &str, title: &str, path: &str) -> Tile {
        Tile {
            app: App::new(id, title, path),
            windows: Vec::new(),
            indicator: Indicator::Background,
        }
    }

    #[test]
    fn tray_pin_uses_a_stable_registered_command_and_only_a_unique_launch_target() {
        let path = r"D:\Tools\Snipaste.exe";
        let mut registry = vec![(String::new(), path.into())];
        let app = tray_pin("Snipaste 2.11", &registry);
        assert_eq!(app.id, tray_pin("Snipaste 3.0", &registry).id);
        assert_eq!(app.launch_item, path);
        registry.push((String::new(), r"E:\Tools\Snipaste.exe".into()));
        let ambiguous = tray_pin("Snipaste 2.11", &registry);
        assert_eq!(ambiguous.launch_item, ambiguous.id);
        assert_eq!(ambiguous.image_path, None);
        let system = tray_pin("托盘命令", &[("托盘命令".into(), r"C:\Windows\explorer.exe".into())]);
        assert_eq!(system.launch_item, system.id);
    }

    #[test]
    fn registration_keeps_the_same_pin_when_the_tooltip_changes() {
        let path = r"D:\Tools\Player.exe";
        let registry = [("Player".into(), path.into())];
        let first = tray_entry("First song".into(), Some(path.into()), &registry);
        let second = tray_entry("Second song".into(), Some(path.into()), &registry);
        assert_eq!(first.pin, second.pin);
        assert_eq!(first.pin.image_path.as_deref(), Some(path));
        assert_ne!(first.display_name, second.display_name);
    }

    #[test]
    fn stored_launcher_follows_the_registered_client_without_matching_by_tooltip() {
        let launcher = r"D:\DingDing\DingtalkLauncher.exe";
        let client = r"D:\DingDing\main\current\DingTalk.exe";
        let other = r"E:\DingDing\main\current\DingTalk.exe";
        let mut stored = tile(launcher, "钉钉", launcher);
        stored.app.in_tray = true;
        let mut entries = vec![
            tray_entry("钉钉".into(), Some(other.into()), &[]),
            tray_entry("DingTalk".into(), Some(client.into()), &[]),
        ];
        attach_stored_apps(&mut entries, &[&stored], |_| true);
        assert_eq!(entries.len(), 2);
        assert!(!entries[0].pin.in_tray);
        assert_eq!(entries[1].pin, stored.app);
    }

    #[test]
    fn stored_apps_never_remove_system_tray_entries() {
        let path = r"D:\Tools\Snipaste.exe";
        let registry = [("Snipaste".into(), path.into())];
        let mut stored = tile(path, "Snipaste", path);
        stored.app.in_tray = true;
        let mut entries = vec![tray_entry("Snipaste".into(), Some(path.into()), &registry)];
        attach_stored_apps(&mut entries, &[&stored], |_| true);
        assert_eq!(entries.len(), 1);
        assert!(entries[0].unread && entries[0].pin.in_tray);

        let mut entries = vec![
            tray_entry("Snipaste".into(), Some(path.into()), &registry),
            tray_entry("Snipaste".into(), Some(path.into()), &registry),
        ];
        attach_stored_apps(&mut entries, &[&stored], |_| true);
        assert_eq!(entries.len(), 3);
        assert!(entries[..2].iter().all(|entry| !entry.pin.in_tray));
        assert!(entries[2].pin.in_tray);
    }

}

fn expand_known_folder(path: &str) -> String {
    let trimmed = path.trim();
    if let Some((guid, rest)) = trimmed
        .strip_prefix('{')
        .and_then(|s| s.split_once("}\\"))
    {
        let upper = guid.to_ascii_uppercase();
        let base = match upper.as_str() {
            "6D809377-6AF0-444B-8957-A3773F02200E" | "905E63B6-C1BF-494E-B29C-65B732D3D21A" => {
                std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into())
            }
            "7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E" => std::env::var("ProgramFiles(x86)")
                .unwrap_or_else(|_| r"C:\Program Files (x86)".into()),
            "1AC14E77-02E7-4E5D-B744-2EB1AE5198B7" => {
                let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
                format!(r"{root}\System32")
            }
            "F38BF404-1D43-42F2-9305-67DE0B28FC23" => {
                std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())
            }
            "F1B32785-6FBA-4FCF-9D55-7B8E7F157091" => {
                std::env::var("LOCALAPPDATA").unwrap_or_default()
            }
            "3EB685DB-65F9-4CF6-A03A-E3EF65729F3D" => {
                std::env::var("APPDATA").unwrap_or_default()
            }
            _ => String::new(),
        };
        if !base.is_empty() {
            return format!(r"{base}\{rest}");
        }
    }
    trimmed.to_string()
}

pub(crate) fn catalog_executables() -> (HashSet<String>, HashSet<String>) {
    let registry = registry_tray_paths();
    let active = tray_notifications::snapshot().1.into_iter()
        .filter_map(|icon| shell::process_image(icon.owner()))
        .filter_map(|path| executable_key(&path))
        .collect();
    let registered = registry.into_iter().filter_map(|(_, path)| executable_key(&path)).collect();
    (registered, active)
}

pub(crate) fn registry_tray_paths() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut root = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Control Panel\\NotifyIconSettings"),
            Some(0),
            KEY_READ,
            &mut root,
        )
    } != ERROR_SUCCESS
    {
        return out;
    }
    let mut index = 0u32;
    let mut name_buf = [0u16; 128];
    loop {
        let mut len = name_buf.len() as u32;
        if unsafe {
            RegEnumKeyExW(
                root,
                index,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        } != ERROR_SUCCESS
        {
            break;
        }
        index += 1;
        let sub_name = &name_buf[..len as usize];
        let mut sub_z: Vec<u16> = sub_name.to_vec();
        sub_z.push(0);
        let mut sub = HKEY::default();
        if unsafe { RegOpenKeyExW(root, PCWSTR(sub_z.as_ptr()), Some(0), KEY_READ, &mut sub) }
            != ERROR_SUCCESS
        {
            continue;
        }
        let read_str = |value: PCWSTR| -> Option<String> {
            let mut buf = [0u16; 512];
            let mut bytes = (buf.len() * 2) as u32;
            let mut kind = REG_SZ;
            if unsafe {
                RegGetValueW(
                    sub,
                    None,
                    value,
                    RRF_RT_REG_SZ,
                    Some(&mut kind),
                    Some(buf.as_mut_ptr().cast()),
                    Some(&mut bytes),
                )
            } == ERROR_SUCCESS
                && bytes >= 2
            {
                let chars = (bytes as usize / 2).saturating_sub(1);
                let s = String::from_utf16_lossy(&buf[..chars]).trim().to_string();
                (!s.is_empty()).then_some(s)
            } else {
                None
            }
        };
        let exe = read_str(w!("ExecutablePath")).map(|p| expand_known_folder(&p));
        let tip = read_str(w!("InitialTooltip")).unwrap_or_default();
        let _ = unsafe { RegCloseKey(sub) };
        if let Some(exe) = exe
            && Path::new(&exe).exists()
        {
            out.push((tip, exe));
        }
    }
    let _ = unsafe { RegCloseKey(root) };
    out
}

fn with_automation<T>(f: impl FnOnce(&IUIAutomation) -> Option<T>) -> Option<T> {
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = (|| {
        let automation: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok()?;
        if let Ok(timed) = automation.cast::<IUIAutomation2>() {
            let _ = unsafe { timed.SetConnectionTimeout(200) };
            let _ = unsafe { timed.SetTransactionTimeout(200) };
        }
        f(&automation)
    })();
    if initialized {
        unsafe { CoUninitialize() };
    }
    result
}

fn tray_windows(classes: &[PCWSTR]) -> Vec<HWND> {
    let mut windows = Vec::new();
    for &class in classes {
        let mut previous = None;
        while let Ok(hwnd) = unsafe { FindWindowExW(None, previous, class, None) } {
            if shell::window_owner(hwnd) == shell::window_owner(unsafe { GetShellWindow() }) {
                windows.push(hwnd);
            }
            previous = Some(hwnd);
        }
    }
    windows
}

fn automation_roots(classes: &[PCWSTR]) -> Vec<HWND> {
    let mut roots = Vec::new();
    for hwnd in tray_windows(classes) {
        // A hidden taskbar can expose the UIA tree through its XAML bridge only.
        let mut previous = None;
        while let Ok(bridge) = unsafe {
            FindWindowExW(Some(hwnd), previous, w!("Windows.UI.Composition.DesktopWindowContentBridge"), None)
        } {
            roots.push(bridge);
            previous = Some(bridge);
        }
        roots.push(hwnd);
    }
    roots
}

pub(crate) fn taskbar_attention(app_id: &str) -> Option<bool> {
    with_automation(|automation| {
        let id = format!("Appid: {app_id}");
        let condition = unsafe {
            automation
                .CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(id.as_str()))
        }
        .ok()?;
        let buttons = unsafe {
            automation.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_ButtonControlTypeId.0),
            )
        }
        .ok()?;
        for window in automation_roots(&[w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")]) {
            let Ok(root) = (unsafe { automation.ElementFromHandle(window) }) else {
                continue;
            };
            if let Ok(button) = unsafe { root.FindFirst(TreeScope_Descendants, &condition) }
                && let Ok(help) = unsafe { button.CurrentHelpText() }
            {
                return Some(taskbar_requested_attention(&help.to_string()));
            }
            let Ok(elements) = (unsafe { root.FindAll(TreeScope_Descendants, &buttons) }) else {
                continue;
            };
            for index in 0..unsafe { elements.Length() }.unwrap_or_default() {
                let Ok(button) = (unsafe { elements.GetElement(index) }) else {
                    continue;
                };
                let Ok(name) = (unsafe { button.CurrentName() }) else {
                    continue;
                };
                let name = name.to_string();
                if unsafe { button.CurrentAutomationId() }
                    .is_ok_and(|value| value.to_string().starts_with("Appid: "))
                    && ["微信", "WeChat", "Weixin"].iter().any(|prefix| {
                        name == *prefix
                            || name.strip_prefix(prefix)
                                .is_some_and(|suffix| suffix.starts_with(" - "))
                    })
                    && let Ok(help) = unsafe { button.CurrentHelpText() }
                {
                    return Some(taskbar_requested_attention(&help.to_string()));
                }
            }
        }
        None
    })
}

fn taskbar_requested_attention(help: &str) -> bool {
    let help = help.trim();
    matches!(help, "已请求注意" | "已要求注意" | "已要求關注")
        || ["attention requested", "requested attention", "requires attention"]
            .iter()
            .any(|label| help.eq_ignore_ascii_case(label))
}

fn tray_pin(label: &str, registry: &[(String, String)]) -> App {
    // Only a unique registered name or executable stem can become a launch target.
    // The looser matching used to paint artwork is unsuitable for launching an app.
    let lower = label.to_lowercase();
    let mut owner = None;
    let mut longest = 0;
    for (tip, path) in registry {
        if !Path::new(path).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe")) {
            continue;
        }
        let stem = Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("");
        for name in [clean_tooltip(tip).as_str(), stem] {
            if name.is_empty() || name.len() < longest {
                continue;
            }
            if lower.strip_prefix(&name.to_lowercase()).is_some_and(|suffix|
                suffix.is_empty() || suffix.starts_with([' ', '\t', ':', '：', '(', '（']))
            {
                if name.len() > longest {
                    longest = name.len();
                    owner = Some((name.to_owned(), path.as_str()));
                } else if owner.as_ref().is_some_and(|(_, p)| !path.eq_ignore_ascii_case(p)) {
                    owner = None;
                }
            }
        }
    }
    let (name, path) = owner.map_or_else(|| (label.to_owned(), None), |(name, path)| {
        let host = Path::new(path).file_name().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        let shared = matches!(host.as_str(), "explorer.exe" | "rundll32.exe" | "dllhost.exe" | "svchost.exe");
        (name, (!shared).then_some(path))
    });
    let id = format!("{PIN_PREFIX}{}", name.to_lowercase());
    let mut app = App::new(&id, &name, path.unwrap_or(&id));
    app.image_path = path.map(str::to_owned);
    app
}

fn tray_entry(raw_name: String, exe_path: Option<String>, registry: &[(String, String)]) -> TrayEntry {
    let registered = exe_path.as_deref().and_then(|path| {
        registry.iter().find(|(tip, candidate)| candidate.eq_ignore_ascii_case(path) && !tip.trim().is_empty())
    });
    let tooltip = clean_tooltip(&raw_name);
    let stem = exe_path.as_deref().and_then(|path| Path::new(path).file_stem()).and_then(|name| name.to_str());
    let registered_name = registered.map(|(tip, _)| clean_tooltip(tip)).filter(|tip| !tip.is_empty());
    let label = registered_name.as_deref().or(stem).unwrap_or(tooltip.as_str());
    let display_name = if tooltip.is_empty() { label.to_owned() } else { tooltip.clone() };
    let pin = exe_path.as_deref().map_or_else(|| {
        let id = format!("{PIN_PREFIX}{}", label.to_lowercase());
        App::new(&id, label, &id)
    }, |path| {
        let registered = tray_pin(label, registry);
        if registered.image_path.as_deref().is_some_and(|image| image.eq_ignore_ascii_case(path)) {
            return registered;
        }
        let id = format!("{PIN_PREFIX}{}", label.to_lowercase());
        let mut app = App::new(&id, label, path);
        let shared = stem.is_some_and(|stem| {
            ["explorer", "rundll32", "dllhost", "svchost"].iter().any(|name| stem.eq_ignore_ascii_case(name))
        });
        if shared {
            app.launch_item = id;
        } else {
            app.image_path = Some(path.to_owned());
        }
        app
    });
    TrayEntry { raw_name, registration: None, display_name, exe_path, pin, unread: false }
}

fn tray_image_matches(expected: &str, actual: Option<&str>) -> bool {
    actual.is_some_and(|path| identity::same_image(expected, path))
}

fn attach_stored_apps(entries: &mut Vec<TrayEntry>, stored: &[&Tile], unread: impl Fn(&Tile) -> bool) {
    for tile in stored {
        let image = identity::image(&tile.app).and_then(executable_key);
        let mut matches = entries.iter_mut().filter(|entry| {
            !entry.pin.in_tray && (entry.pin.id.eq_ignore_ascii_case(&tile.app.id)
                || image.as_ref().is_some_and(|image| {
                    tray_image_matches(image, entry.pin.image_path.as_deref())
                }))
        });
        if let Some(entry) = matches.next() && matches.next().is_none() {
            entry.pin = tile.app.clone();
            entry.unread = unread(tile);
        } else {
            entries.push(TrayEntry {
                raw_name: tile.app.name.clone(),
                registration: None,
                display_name: tile.app.name.clone(),
                exe_path: tile.app.image_path.clone(),
                pin: tile.app.clone(),
                unread: unread(tile),
            });
        }
    }
}

fn list_entries() -> (u64, Vec<TrayEntry>) {
    let registry = registry_tray_paths();
    let mut images = HashMap::new();
    let (revision, icons) = tray_notifications::snapshot();
    let entries = icons.into_iter().map(|icon| {
        let path = images.entry(icon.owner()).or_insert_with(|| shell::process_image(icon.owner()));
        let mut entry = tray_entry(icon.tooltip.clone(), path.clone(), &registry);
        entry.registration = Some(icon);
        entry
    }).collect();
    (revision, entries)
}

pub fn invoke_pinned(app: &App) -> Option<bool> {
    let target = app.id.strip_prefix(PIN_PREFIX)?;
    invoke_listed(|entry| entry.pin.id == app.id || entry.raw_name.eq_ignore_ascii_case(target))
}

pub(crate) fn invoke_registered_app(app: &App) -> bool {
    let Some(path) = identity::image(app).and_then(executable_key) else { return false };
    invoke_listed(|entry| tray_image_matches(&path, entry.exe_path.as_deref()))
        == Some(true)
}

fn invoke_listed(matches_app: impl Fn(&TrayEntry) -> bool) -> Option<bool> {
    let (_, entries) = list_entries();
    let mut matches = entries.iter().filter(|entry| matches_app(entry));
    let entry = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let target = TrayTarget {
        name: entry.display_name.clone(), target: entry.registration.as_ref()?.target,
    };
    Some(target.invoke())
}

pub(crate) fn invoke_chat(app: &App, labels: &[&str]) -> bool {
    let expected = identity::image(app).and_then(executable_key);
    invoke_listed(|entry| {
        if let Some(path) = &expected && entry.exe_path.is_some() {
            return tray_image_matches(path, entry.exe_path.as_deref());
        }
        chat_tooltip_matches(&entry.raw_name, labels) || chat_tooltip_matches(&entry.pin.name, labels)
    }) == Some(true)
}

pub(crate) fn target_for_tile(tile: &Tile) -> Option<TrayTarget> {
    if [shell::SETTINGS_ID, shell::OVERFLOW_ID, shell::RECYCLE_ID].contains(&tile.app.id.as_str()) {
        return None;
    }
    let shell_owner = shell::window_owner(unsafe { GetShellWindow() });
    let image = identity::image(&tile.app).and_then(executable_key);
    let (_, icons) = tray_notifications::snapshot();
    let mut matches = icons.iter().filter(|icon| {
        let owner = icon.owner();
        owner != shell_owner && icon.interactive() && (
            tile.windows.iter().any(|window| owner == window.owner || owner == window.app_process())
            || image.as_ref().is_some_and(|expected| {
                tray_image_matches(expected, shell::process_image(owner).as_deref())
            })
        )
    });
    let icon = matches.next()?;
    matches.next().is_none().then(|| TrayTarget {
        name: tile.app.name.clone(),
        target: icon.target,
    })
}

fn chat_tooltip_matches(tooltip: &str, labels: &[&str]) -> bool {
    labels.iter().any(|label| {
        tooltip.get(..label.len()).is_some_and(|head| head.eq_ignore_ascii_case(label))
            && tooltip[label.len()..].chars().next().is_none_or(|c| c.is_whitespace() || matches!(c, ':' | '：' | '(' | '（'))
    })
}

impl TrayTarget {
    pub fn invoke(&self) -> bool {
        let mut point = POINT::default();
        let _ = unsafe { GetCursorPos(&mut point) };
        self.target.click(false, point, RECT {
            left: point.x, top: point.y, right: point.x + 1, bottom: point.y + 1,
        })
    }

    pub fn click(&self, point: POINT, cell: RECT) -> bool {
        self.target.click(false, point, cell)
    }
}

pub(crate) fn stored_exit_image(tile: &Tile) -> Option<String> {
    if let Some(image) = identity::image(&tile.app).and_then(running_exit_image) {
        return Some(image);
    }
    if tile.app.launch_item.starts_with(PIN_PREFIX) {
        let registered = tray_pin(&tile.app.name, &registry_tray_paths());
        return registered.image_path.as_deref().and_then(running_exit_image);
    }
    let paths = shell::exit_images(tile);
    match paths.as_slice() {
        [image] => running_exit_image(image),
        _ => None,
    }
}

fn running_exit_image(path: &str) -> Option<String> {
    let image = executable_key(path)?;
    let own_image = std::env::current_exe().ok().and_then(|path| executable_key(path.to_str()?));
    (own_image.as_ref() != Some(&image) && shell_actions::has_tray_exit_target(&image)).then_some(image)
}
