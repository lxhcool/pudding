use crate::{
    graphics::{Drawing, color, rgba_color},
    popup::{CLOSE_DURATION, OPEN_DURATION, POPUP_GAP, ease_out_cubic, ease_out_quad},
    shell::Icon,
};
use std::{mem::size_of, path::Path, time::Instant};
use windows::{
    Win32::{
        Foundation::{
            COLORREF, CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
        },
        Graphics::{
            DirectWrite::{
                DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER,
                IDWriteTextFormat,
            },
            Dwm::*,
            Gdi::{
                BLACK_BRUSH, BeginPaint, EndPaint, GetStockObject, HBRUSH, InvalidateRect,
                PAINTSTRUCT,
            },
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, IsWindowEnabled, VK_LBUTTON},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, Error, PCWSTR, PWSTR, Result, w},
};

const CLASS: PCWSTR = w!("PuddingNativeDockPrototype");

pub struct WindowMask {
    window: HWND,
    owner: u32,
    style: isize,
    added: isize,
    layer: Option<(COLORREF, u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS)>,
}

impl WindowMask {
    pub fn begin(window: HWND, no_activate: bool) -> Option<Self> {
        Self::begin_with_alpha(window, no_activate, 0)
    }

    pub fn begin_with_alpha(window: HWND, no_activate: bool, alpha: u8) -> Option<Self> {
        unsafe {
            let mut owner = 0;
            if GetWindowThreadProcessId(window, Some(&mut owner)) == 0 {
                return None;
            }
            let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
            let mut layer = None;
            if style & WS_EX_LAYERED.0 as isize != 0 {
                let (mut color, mut alpha, mut flags) = Default::default();
                GetLayeredWindowAttributes(
                    window,
                    Some(&mut color),
                    Some(&mut alpha),
                    Some(&mut flags),
                )
                .ok()?;
                layer = Some((color, alpha, flags));
            }
            let mut required = (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as isize;
            if no_activate {
                required |= WS_EX_NOACTIVATE.0 as isize;
            }
            let mask = Self {
                window,
                owner,
                style,
                added: required & !style,
                layer,
            };
            SetWindowLongPtrW(window, GWL_EXSTYLE, style | required);
            if GetWindowLongPtrW(window, GWL_EXSTYLE) & required != required
                || SetLayeredWindowAttributes(window, COLORREF(0), alpha, LWA_ALPHA).is_err()
            {
                return None;
            }
            Some(mask)
        }
    }

    pub fn alpha(&self, value: u8) -> Result<()> {
        unsafe { SetLayeredWindowAttributes(self.window, COLORREF(0), value, LWA_ALPHA) }
    }
}

impl Drop for WindowMask {
    fn drop(&mut self) {
        unsafe {
            let mut owner = 0;
            if GetWindowThreadProcessId(self.window, Some(&mut owner)) == 0 || owner != self.owner {
                return;
            }
            if let Some((color, opacity, flags)) = self.layer {
                let _ = SetLayeredWindowAttributes(self.window, color, opacity, flags);
            }
            let current = GetWindowLongPtrW(self.window, GWL_EXSTYLE);
            SetWindowLongPtrW(
                self.window,
                GWL_EXSTYLE,
                (current & !self.added) | self.style,
            );
        }
    }
}

unsafe extern "system" fn wndproc(window: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_NCHITTEST
        && unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32 & WS_EX_TRANSPARENT.0 != 0
    {
        return LRESULT(HTTRANSPARENT as isize);
    }
    unsafe { DefWindowProcW(window, msg, wp, lp) }
}

pub fn register_class() -> Result<HINSTANCE> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let atom = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: CLASS,
            ..Default::default()
        });
        if atom == 0 && windows::Win32::Foundation::GetLastError() != windows::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS {
            return Err(Error::from_thread());
        }
        Ok(instance)
    }
}

pub struct Window(pub HWND);

impl Window {
    pub fn child(instance: HINSTANCE, parent: HWND, title: PCWSTR) -> Result<Self> {
        Self::child_with_style(instance, parent, title, WINDOW_EX_STYLE(0))
    }

    pub fn child_with_style(instance: HINSTANCE, parent: HWND, title: PCWSTR, style: WINDOW_EX_STYLE) -> Result<Self> {
        unsafe {
            CreateWindowExW(
                style,
                CLASS,
                title,
                WS_CHILD,
                0,
                0,
                1,
                1,
                Some(parent),
                None,
                Some(instance),
                None,
            )
            .map(Self)
        }
    }

    pub fn new(instance: HINSTANCE, title: PCWSTR, extra: WINDOW_EX_STYLE) -> Result<Self> {
        unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | extra,
                CLASS,
                title,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )
            .map(Self)
        }
    }

    pub fn place(&self, origin: POINT, width: i32, height: i32, after: HWND) -> Result<()> {
        unsafe {
            SetWindowPos(
                self.0,
                Some(after),
                origin.x,
                origin.y,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }
    }

    pub fn move_to(&self, origin: POINT, width: i32, height: i32) -> Result<()> {
        unsafe {
            SetWindowPos(
                self.0,
                None,
                origin.x,
                origin.y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// The layered window retains its pixels after upload. Moving it needs no repaint.
pub struct DragImage {
    window: Window,
    size: i32,
    point: POINT,
}

impl DragImage {
    pub fn show(
        instance: HINSTANCE, point: POINT, size: i32, icon: Option<HICON>, name: &str, light: bool,
    ) -> Result<Self> {
        let window = Window::new(instance, w!("Pudding Drag Icon"), WS_EX_LAYERED | WS_EX_TRANSPARENT)?;
        let mut canvas = Drawing::new(size, size)?;
        let n = size as f32;
        let bounds = [n * 0.04, n * 0.03, n * 0.96, n * 0.95];
        let radius = n * 0.23;
        canvas.begin(None, color(0, 0, 0, 0))?;
        canvas.tile([bounds[0], n * 0.07, bounds[2], n * 0.99], radius, color(0, 0, 0, 55));
        canvas.tile(bounds, radius, if light { color(249, 250, 251, 245) } else { color(47, 49, 54, 245) });
        let mut native = None;
        if let Some(icon) = icon {
            if let Ok(image) = canvas.cropped_icon_bitmap(icon) {
                let pixels = unsafe { image.bitmap.GetPixelSize() };
                let factor = n * 0.75 / pixels.width.max(pixels.height).max(1) as f32;
                let (w, h) = (pixels.width as f32 * factor, pixels.height as f32 * factor);
                canvas.bitmap(&image.bitmap, [(n-w)/2., (n-h)/2., (n+w)/2., (n+h)/2.]);
            } else {
                native = Some(icon);
            }
        } else {
            let font = crate::popup::font(n * 0.48, 1., DWRITE_FONT_WEIGHT_MEDIUM)?;
            unsafe { font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
            let initial = name.chars().next().unwrap_or('•').to_string();
            let shade = if light { 32 } else { 244 };
            canvas.formatted_text(&initial.encode_utf16().collect::<Vec<_>>(), bounds, color(shade, shade, shade, 255), &font);
        }
        canvas.finish()?;
        if let Some(icon) = native {
            let pad = size / 8;
            canvas.icon(icon, pad, pad, size - pad * 2);
        }
        let image = Self { window, size, point };
        let origin = image.origin(point);
        canvas.show(image.window.0, origin, None)?;
        image.window.place(origin, size, size, HWND_TOPMOST)?;
        Ok(image)
    }

    fn origin(&self, point: POINT) -> POINT {
        POINT { x: point.x - self.size / 2, y: point.y - self.size * 3 / 4 }
    }

    pub fn follow(&mut self, point: POINT) {
        if point != self.point && self.window.move_to(self.origin(point), self.size, self.size).is_ok() {
            self.point = point;
        }
    }

    pub fn raise(&self) {
        let _ = self.window.place(self.origin(self.point), self.size, self.size, HWND_TOPMOST);
    }
}

pub struct AppTile {
    pid: u32,
    pub icon: HICON,
    pub windows: Vec<HWND>,
}

impl Drop for AppTile {
    fn drop(&mut self) {
        if !self.icon.is_invalid() {
            let _ = unsafe { DestroyIcon(self.icon) };
        }
    }
}

pub fn window_title(hwnd: HWND) -> Vec<u16> {
    let mut buffer = [0u16; 512];
    let length = unsafe { GetWindowTextW(hwnd, &mut buffer) }.max(0) as usize;
    buffer[..length].to_vec()
}

fn class(hwnd: HWND, buffer: &mut [u16]) -> usize {
    unsafe { GetClassNameW(hwnd, buffer) }.max(0) as usize
}

pub fn player() -> Option<(HWND, u32)> {
    let mut found = None;
    unsafe extern "system" fn visit(window: HWND, arg: LPARAM) -> BOOL {
        let mut name = [0u16; 64];
        let count = class(window, &mut name);
        if name[..count]
            .iter()
            .copied()
            .eq("OrpheusBrowserHost".encode_utf16())
        {
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(window, Some(&mut pid));
            }
            if let Ok(process) =
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            {
                let mut buffer = [0u16; 1024];
                let mut length = buffer.len() as u32;
                let path = unsafe {
                    QueryFullProcessImageNameW(
                        process,
                        PROCESS_NAME_WIN32,
                        PWSTR(buffer.as_mut_ptr()),
                        &mut length,
                    )
                };
                let _ = unsafe { CloseHandle(process) };
                if path.is_ok()
                    && Path::new(&String::from_utf16_lossy(&buffer[..length as usize]))
                        .file_name()
                        .is_some_and(|leaf| leaf.eq_ignore_ascii_case("cloudmusic.exe"))
                {
                    unsafe {
                        *(arg.0 as *mut Option<(HWND, u32)>) = Some((window, pid));
                    }
                    return false.into();
                }
            }
        }
        true.into()
    }
    // EnumWindows invokes the callback synchronously, so the stack value is live throughout.
    let _ = unsafe {
        EnumWindows(
            Some(visit),
            LPARAM((&mut found as *mut Option<(HWND, u32)>) as isize),
        )
    };
    found
}

pub fn app_tiles(limit: usize) -> Vec<AppTile> {
    struct Search {
        tiles: Vec<AppTile>,
        limit: usize,
        own: u32,
    }
    unsafe extern "system" fn visit(hwnd: HWND, arg: LPARAM) -> BOOL {
        let search = unsafe { &mut *(arg.0 as *mut Search) };
        if !unsafe { IsWindowVisible(hwnd).as_bool() } || window_title(hwnd).is_empty() {
            return true.into();
        }
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        if style & WS_EX_TOOLWINDOW.0 != 0
            || (style & WS_EX_APPWINDOW.0 == 0 && unsafe { GetWindow(hwnd, GW_OWNER).is_ok() })
        {
            return true.into();
        }
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        let mut cloaked = 0u32;
        let _ = unsafe {
            DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4)
        };
        if pid == 0 || pid == search.own || cloaked != 0 {
            return true.into();
        }
        if let Some(tile) = search.tiles.iter_mut().find(|tile| tile.pid == pid) {
            if tile.windows.len() < 3 {
                tile.windows.push(hwnd);
            }
        } else if search.tiles.len() < search.limit {
            search.tiles.push(AppTile {
                pid,
                icon: window_icon(hwnd),
                windows: vec![hwnd],
            });
        }
        true.into()
    }
    let mut search = Search {
        tiles: Vec::with_capacity(limit),
        limit,
        own: std::process::id(),
    };
    let _ = unsafe { EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize)) };
    search.tiles
}

pub fn window_icon(hwnd: HWND) -> HICON {
    unsafe {
        let mut icon = GetClassLongPtrW(hwnd, GCLP_HICON);
        if icon == 0 {
            let _ = SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(1),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                25,
                Some(&mut icon),
            );
        }
        if icon == 0 {
            icon = LoadIconW(None, IDI_APPLICATION).unwrap_or_default().0 as usize;
        }
        CopyIcon(HICON(icon as *mut _)).unwrap_or_default()
    }
}

fn activation_target(window: HWND) -> HWND {
    unsafe {
        let popup = GetLastActivePopup(window);
        if !IsWindowEnabled(window).as_bool() && IsWindowVisible(popup).as_bool() {
            popup
        } else {
            window
        }
    }
}

pub fn is_foreground(window: HWND) -> bool {
    unsafe {
        IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool()
            && GetForegroundWindow() == activation_target(window)
    }
}

pub fn activate(window: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(window).as_bool() {
            return false;
        }
        if IsIconic(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        let target = activation_target(window);
        if GetForegroundWindow() == target && !IsIconic(window).as_bool() {
            return true;
        }
        let activated = SetForegroundWindow(target).as_bool();
        // A clicked window can still be covered while Windows processes the
        // foreground request on its UI thread. Raise it within its z-order band.
        let _ = SetWindowPos(target, Some(HWND_TOP), 0, 0, 0, 0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | SWP_NOOWNERZORDER);
        !IsIconic(window).as_bool() && (activated || GetForegroundWindow() == target)
    }
}

struct Thumbnail {
    handle: isize,
    source: HWND,
    owner: u32,
}

impl Thumbnail {
    fn hide(&self) -> bool {
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_VISIBLE,
            ..Default::default()
        };
        unsafe { DwmUpdateThumbnailProperties(self.handle, &properties) }.is_ok()
    }
}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        let _ = unsafe { DwmUnregisterThumbnail(self.handle) };
    }
}

const PREVIEW_CARD_WIDTH: f64 = 170.;
const PREVIEW_CARD_HEIGHT: f64 = 127.;
const PREVIEW_PADDING: f64 = 4.;
const PREVIEW_GAP: f64 = 6.;
const PREVIEW_HEADER_HEIGHT: f64 = 28.;
const PREVIEW_HEADER_ICON: f64 = 14.;
const PREVIEW_CLOSE_SIZE: f64 = 22.;
const PREVIEW_WELL_TOP: f64 = 30.;
const PREVIEW_THUMBNAIL_INSET: f64 = 2.;
const PREVIEW_THUMBNAIL_CACHE_SIZE: usize = 10;

fn preview_close_bounds(right: f64) -> [f64; 4] {
    let top = PREVIEW_PADDING + (PREVIEW_HEADER_HEIGHT - PREVIEW_CLOSE_SIZE) / 2.;
    [
        right - 5. - PREVIEW_CLOSE_SIZE,
        top,
        right - 5.,
        top + PREVIEW_CLOSE_SIZE,
    ]
}

fn fitted_thumbnail_rect(area: RECT, source_width: i32, source_height: i32) -> Option<RECT> {
    let area_width = area.right - area.left;
    let area_height = area.bottom - area.top;
    if area_width <= 0 || area_height <= 0 || source_width <= 0 || source_height <= 0 {
        return None;
    }
    let scale = (f64::from(area_width) / f64::from(source_width))
        .min(f64::from(area_height) / f64::from(source_height));
    let width = (f64::from(source_width) * scale).round().max(1.) as i32;
    let height = (f64::from(source_height) * scale).round().max(1.) as i32;
    let left = area.left + (area_width - width) / 2;
    let top = area.top + (area_height - height) / 2;
    Some(RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    })
}

#[cfg(test)]
mod preview_tests {
    use super::fitted_thumbnail_rect;
    use windows::Win32::Foundation::RECT;

    #[test]
    fn live_thumbnail_fits_the_well_without_stretching() {
        let well = RECT {
            left: 10,
            top: 20,
            right: 170,
            bottom: 110,
        };
        let wide = fitted_thumbnail_rect(well, 800, 200).unwrap();
        assert_eq!(
            (wide.left, wide.top, wide.right, wide.bottom),
            (10, 45, 170, 85)
        );
        let tall = fitted_thumbnail_rect(well, 200, 600).unwrap();
        assert_eq!(
            (tall.left, tall.top, tall.right, tall.bottom),
            (75, 20, 105, 110)
        );
        assert!(fitted_thumbnail_rect(well, 0, 200).is_none());
    }
}

fn preview_icon(source: HWND) -> Option<Icon> {
    unsafe {
        let class_icon = HICON(GetClassLongPtrW(source, GCLP_HICON) as *mut _);
        let icon = if class_icon.is_invalid() {
            LoadIconW(None, IDI_APPLICATION).ok()?
        } else {
            class_icon
        };
        CopyIcon(icon).ok().map(Icon)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum PreviewHit {
    Card(usize),
    Close(usize),
    Page(i32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PreviewClick {
    Activate(HWND),
    Close(HWND),
}

struct PreviewCard {
    source: HWND,
    title: Vec<u16>,
    thumbnail: Option<Thumbnail>,
    fallback_label: &'static str,
    icon: Option<Icon>,
}

struct PreviewFrame {
    origin: POINT,
    shown_origin: POINT,
    size: (i32, i32),
    dpi: f64,
    card_width: f64,
    canvas: Drawing,
    title_font: IDWriteTextFormat,
    footer_font: IDWriteTextFormat,
}

#[derive(Clone, Copy)]
enum PreviewMotion {
    Opening {
        started: Instant,
    },
    Open,
    Closing {
        started: Instant,
        from_offset: f32,
        from_alpha: f32,
    },
}

pub const PREVIEW_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(10);

pub struct Preview {
    pub window: Window,
    sources: Vec<HWND>,
    cards: Vec<PreviewCard>,
    frame: Option<PreviewFrame>,
    spare_frame: Option<PreviewFrame>,
    hidden_since: Option<Instant>,
    thumbnails: Vec<Thumbnail>,
    app_icon: Option<Icon>,
    app_title: Vec<u16>,
    view: Option<(POINT, RECT, f64)>,
    hovered: Option<PreviewHit>,
    pressed: Option<PreviewHit>,
    page: usize,
    page_size: usize,
    light: bool,
    motion: PreviewMotion,
}

impl Preview {
    pub fn new(instance: HINSTANCE, extra: WINDOW_EX_STYLE) -> Result<Self> {
        let window = Window::new(instance, w!("Pudding Rust preview"), extra)?;
        set_u32(window.0, DWMWA_WINDOW_CORNER_PREFERENCE, 2);
        set_u32(window.0, DWMWA_BORDER_COLOR, 0xffff_fffe);
        Ok(Self {
            window,
            sources: Vec::new(),
            cards: Vec::with_capacity(5),
            frame: None,
            spare_frame: None,
            hidden_since: None,
            thumbnails: Vec::with_capacity(PREVIEW_THUMBNAIL_CACHE_SIZE),
            app_icon: None,
            app_title: Vec::new(),
            view: None,
            hovered: None,
            pressed: None,
            page: 0,
            page_size: 1,
            light: false,
            motion: PreviewMotion::Open,
        })
    }

    pub fn set_light(&mut self, light: bool) {
        self.light = light;
    }

    pub fn begin_hide(&mut self) {
        if self.frame.is_none() || matches!(self.motion, PreviewMotion::Closing { .. }) {
            return;
        }
        let now = Instant::now();
        let (from_offset, from_alpha) = self.motion_state(now);
        self.motion = PreviewMotion::Closing {
            started: now,
            from_offset,
            from_alpha,
        };
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        let Some((base_origin, size, dpi)) = self
            .frame
            .as_ref()
            .map(|frame| (frame.origin, frame.size, frame.dpi))
        else {
            return false;
        };
        if matches!(self.motion, PreviewMotion::Open) {
            return false;
        }
        let finished = match self.motion {
            PreviewMotion::Opening { started } => {
                now.saturating_duration_since(started) >= OPEN_DURATION
            }
            PreviewMotion::Closing { started, .. } => {
                now.saturating_duration_since(started) >= CLOSE_DURATION
            }
            PreviewMotion::Open => true,
        };
        if finished {
            if matches!(self.motion, PreviewMotion::Closing { .. }) {
                self.hide();
                return false;
            }
            self.motion = PreviewMotion::Open;
        }
        let (offset, alpha) = self.motion_state(now);
        let shift = (f64::from(offset) * dpi).round() as i32;
        let origin = POINT {
            x: base_origin.x,
            y: base_origin.y + shift,
        };
        if unsafe {
            SetWindowPos(
                self.window.0,
                None,
                origin.x,
                origin.y,
                size.0,
                size.1,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        }
        .is_ok()
            && let Some(frame) = &mut self.frame
        {
            frame.shown_origin = origin;
        }
        if matches!(self.motion, PreviewMotion::Closing { .. }) {
            let opacity = (alpha * 255.).round().clamp(0., 255.) as u8;
            self.set_thumbnail_opacity(opacity);
        }
        !matches!(self.motion, PreviewMotion::Open)
    }

    fn motion_state(&self, now: Instant) -> (f32, f32) {
        match self.motion {
            PreviewMotion::Opening { started } => {
                let t = (now.saturating_duration_since(started).as_secs_f32()
                    / OPEN_DURATION.as_secs_f32())
                .clamp(0., 1.);
                (10. * (1. - ease_out_cubic(t)), 1.)
            }
            PreviewMotion::Open => (0., 1.),
            PreviewMotion::Closing {
                started,
                from_offset,
                from_alpha,
            } => {
                let t = (now.saturating_duration_since(started).as_secs_f32()
                    / CLOSE_DURATION.as_secs_f32())
                .clamp(0., 1.);
                let eased = ease_out_quad(t);
                (
                    from_offset + (8. - from_offset) * eased,
                    from_alpha * (1. - eased),
                )
            }
        }
    }

    fn set_thumbnail_opacity(&self, opacity: u8) {
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_OPACITY,
            opacity,
            ..Default::default()
        };
        for card in &self.cards {
            if let Some(thumb) = &card.thumbnail {
                let _ = unsafe { DwmUpdateThumbnailProperties(thumb.handle, &properties) };
            }
        }
    }

    pub fn show(&mut self, sources: &[HWND], anchor: POINT, screen_width: i32) -> usize {
        self.show_in(
            sources,
            anchor,
            RECT {
                left: 0,
                top: 0,
                right: screen_width,
                bottom: anchor.y,
            },
            1.,
        )
    }

    pub fn show_in(&mut self, sources: &[HWND], anchor: POINT, work: RECT, dpi: f64) -> usize {
        self.show_app_in(sources, anchor, work, dpi, None, "")
    }

    pub fn show_app_in(
        &mut self,
        sources: &[HWND],
        anchor: POINT,
        work: RECT,
        dpi: f64,
        app_icon: Option<HICON>,
        app_title: &str,
    ) -> usize {
        self.clear_contents();
        self.sources.extend(
            sources
                .iter()
                .copied()
                .filter(|&source| unsafe { IsWindow(Some(source)).as_bool() }),
        );
        if self.sources.is_empty() {
            self.hide();
            return 0;
        }
        self.app_icon = app_icon
            .and_then(|icon| unsafe { CopyIcon(icon) }.ok())
            .map(Icon);
        self.app_title.extend(app_title.trim().encode_utf16());
        let available = f64::from(work.right - work.left) / dpi - 32.;
        self.page_size =
            (((available + PREVIEW_GAP) / (PREVIEW_CARD_WIDTH + PREVIEW_GAP)) as usize).clamp(1, 5);
        self.view = Some((anchor, work, dpi));
        self.hidden_since = None;
        if self.render_page().is_err() {
            self.hide();
            self.spare_frame = None;
        }
        self.cards.len()
    }

    fn page_count(&self) -> usize {
        self.sources.len().div_ceil(self.page_size)
    }

    fn recycle_thumbnails(&mut self) {
        for card in self.cards.drain(..) {
            if let Some(thumbnail) = card.thumbnail
                && thumbnail.hide()
            {
                if self.thumbnails.len() >= PREVIEW_THUMBNAIL_CACHE_SIZE {
                    self.thumbnails.remove(0);
                }
                self.thumbnails.push(thumbnail);
            }
        }
    }

    fn render_page(&mut self) -> Result<()> {
        let Some((anchor, work, monitor_dpi)) = self.view else {
            return Ok(());
        };
        self.recycle_thumbnails();
        self.hovered = None;
        self.pressed = None;
        let columns = self.sources.len().min(self.page_size);
        let footer = if self.page_count() > 1 { 28. } else { 0. };
        let height = 2. * PREVIEW_PADDING + PREVIEW_CARD_HEIGHT + footer;
        let card_width =
            (f64::from(work.right - work.left) / monitor_dpi - 32.).clamp(92., PREVIEW_CARD_WIDTH);
        let width =
            2. * PREVIEW_PADDING + columns as f64 * (card_width + PREVIEW_GAP) - PREVIEW_GAP;
        let edge = (8. * monitor_dpi).ceil() as i32;
        let dpi = monitor_dpi
            .min(f64::from(work.right - work.left - 2 * edge) / width)
            .min((f64::from(anchor.y - work.top - edge) - POPUP_GAP * monitor_dpi) / height);
        if dpi <= 0. {
            return Err(Error::new(
                windows::Win32::Foundation::E_INVALIDARG,
                "No room for the window preview",
            ));
        }
        let px = |dip: f64| (dip * dpi).round() as i32;
        let (width, height) = (px(width), px(height));
        let origin = POINT {
            x: (anchor.x - width / 2).clamp(
                work.left + edge,
                (work.right - width - edge).max(work.left + edge),
            ),
            y: (anchor.y - height - px(POPUP_GAP)).max(work.top + edge),
        };
        let switching = self.is_open();
        let start_origin = POINT {
            x: origin.x,
            y: origin.y + if switching { 0 } else { px(10.) },
        };
        let previous_frame = self.frame.take().or_else(|| self.spare_frame.take());
        let mut frame = if let Some(frame) =
            previous_frame.filter(|frame| frame.size == (width, height) && frame.dpi == dpi)
        {
            frame
        } else {
            let title_font = crate::popup::font(11.5, dpi as f32, DWRITE_FONT_WEIGHT_MEDIUM)?;
            let footer_font = crate::popup::font(11.5, dpi as f32, DWRITE_FONT_WEIGHT_NORMAL)?;
            unsafe { footer_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
            PreviewFrame {
                origin,
                shown_origin: start_origin,
                size: (width, height),
                dpi,
                card_width,
                canvas: Drawing::opaque(width, height)?,
                title_font,
                footer_font,
            }
        };
        frame.origin = origin;
        frame.shown_origin = start_origin;
        frame.card_width = card_width;
        self.frame = Some(frame);
        let first = self.page * self.page_size;
        for (index, source_index) in
            (first..self.sources.len().min(first + self.page_size)).enumerate()
        {
            let source = self.sources[source_index];
            let left = PREVIEW_PADDING + index as f64 * (card_width + PREVIEW_GAP);
            let mut title = window_title(source);
            if title
                .last()
                .is_some_and(|unit| (0xD800..=0xDBFF).contains(unit))
            {
                title.pop();
            }
            for unit in &mut title {
                if matches!(*unit, 0x0009 | 0x000A | 0x000D | 0x2028 | 0x2029) {
                    *unit = u16::from(b' ');
                }
            }
            if title.is_empty() {
                title = if self.app_title.is_empty() {
                    "应用窗口".encode_utf16().collect()
                } else {
                    self.app_title.clone()
                };
            }
            let inset = PREVIEW_THUMBNAIL_INSET;
            let thumbnail_top = PREVIEW_WELL_TOP + PREVIEW_THUMBNAIL_INSET;
            let mut affinity = 0;
            let protected =
                unsafe { GetWindowDisplayAffinity(source, &mut affinity) }.is_ok() && affinity != 0;
            let thumbnail = if protected {
                None
            } else {
                self.thumbnail(
                    source,
                    px(left + inset),
                    px(PREVIEW_PADDING + thumbnail_top),
                    px(card_width - 2. * inset),
                    px(PREVIEW_CARD_HEIGHT - inset - thumbnail_top),
                )
            };
            let fallback_label = if protected {
                "此窗口不允许预览"
            } else if unsafe { IsIconic(source).as_bool() } {
                "最小化窗口暂无预览"
            } else {
                "暂时无法显示窗口预览"
            };
            self.cards.push(PreviewCard {
                source,
                title,
                thumbnail,
                fallback_label,
                icon: self
                    .app_icon
                    .is_none()
                    .then(|| preview_icon(source))
                    .flatten(),
            });
        }
        self.paint()?;
        self.motion = if switching {
            PreviewMotion::Open
        } else {
            PreviewMotion::Opening { started: Instant::now() }
        };
        self.window.place(start_origin, width, height, HWND_TOPMOST)
    }

    fn thumbnail(
        &mut self,
        source: HWND,
        left: i32,
        top: i32,
        area_width: i32,
        area_height: i32,
    ) -> Option<Thumbnail> {
        if area_width <= 0 || area_height <= 0 {
            return None;
        }
        let mut owner = 0;
        if unsafe { GetWindowThreadProcessId(source, Some(&mut owner)) } == 0 {
            return None;
        }
        if let Some(index) = self
            .thumbnails
            .iter()
            .position(|thumbnail| thumbnail.source == source && thumbnail.owner == owner)
        {
            let cached = self.thumbnails.remove(index);
            if Self::place_thumbnail(&cached, left, top, area_width, area_height) {
                return Some(cached);
            }
        }
        let handle = unsafe { DwmRegisterThumbnail(self.window.0, source) }.ok()?;
        let thumbnail = Thumbnail {
            handle,
            source,
            owner,
        };
        Self::place_thumbnail(&thumbnail, left, top, area_width, area_height).then_some(thumbnail)
    }

    fn place_thumbnail(
        thumbnail: &Thumbnail,
        left: i32,
        top: i32,
        area_width: i32,
        area_height: i32,
    ) -> bool {
        let Ok(size) = (unsafe { DwmQueryThumbnailSourceSize(thumbnail.handle) }) else {
            return false;
        };
        let area = RECT {
            left,
            top,
            right: left + area_width,
            bottom: top + area_height,
        };
        let Some(destination) = fitted_thumbnail_rect(area, size.cx, size.cy) else {
            return false;
        };
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
            rcDestination: destination,
            opacity: 255,
            fVisible: true.into(),
            ..Default::default()
        };
        unsafe { DwmUpdateThumbnailProperties(thumbnail.handle, &properties) }.is_ok()
    }

    fn paint(&mut self) -> Result<()> {
        let pages = self.page_count();
        let Some(frame) = &mut self.frame else {
            return Ok(());
        };
        let p = |dip: f64| (dip * frame.dpi) as f32;
        let (width, height) = (frame.size.0 as f32, frame.size.1 as f32);
        let canvas = &mut frame.canvas;
        let top = PREVIEW_PADDING;
        let light = false;
        let bg = if light {
            color(244, 247, 251, 255)
        } else {
            color(24, 26, 31, 255)
        };
        let title_ink = if light {
            [21, 34, 32, 255]
        } else {
            [236, 244, 241, 255]
        };
        canvas.begin(None, bg)?;
        let border_stops = if light {
            [
                (0., [255, 255, 255, 176]),
                (0.45, [0, 0, 0, 40]),
                (1., [0, 0, 0, 32]),
            ]
        } else {
            [
                (0., [255, 255, 255, 56]),
                (0.45, [255, 255, 255, 28]),
                (1., [255, 255, 255, 18]),
            ]
        };
        let border = canvas.gradient(0., height, &border_stops)?;
        canvas.outline(
            [p(0.5), p(0.5), width - p(0.5), height - p(0.5)],
            p(8.),
            p(1.),
            &border,
        );
        for (index, card) in self.cards.iter().enumerate() {
            let left = PREVIEW_PADDING + index as f64 * (frame.card_width + PREVIEW_GAP);
            let right = left + frame.card_width;
            let hover = matches!(self.hovered, Some(PreviewHit::Card(i) | PreviewHit::Close(i)) if i == index);
            let close_hover = self.hovered == Some(PreviewHit::Close(index));
            let down =
                self.hovered == Some(PreviewHit::Card(index)) && self.pressed == self.hovered;
            if hover || self.sources.len() > 1 {
                let fill = match (light, down, hover) {
                    (true, true, _) => [221, 239, 233, 255],
                    (true, false, true) => [246, 252, 249, 255],
                    (true, false, false) => [252, 254, 253, 255],
                    (false, true, _) => [44, 52, 58, 255],
                    (false, false, true) => [38, 42, 50, 255],
                    (false, false, false) => [33, 36, 43, 255],
                };
                let bounds = [p(left), p(top), p(right), p(top + PREVIEW_CARD_HEIGHT)];
                canvas.tile(bounds, p(7.), rgba_color(fill));
            }
            let slot_bg = if light {
                color(232, 236, 242, 255)
            } else {
                color(17, 19, 24, 255)
            };
            canvas.tile(
                [
                    p(left),
                    p(top + PREVIEW_WELL_TOP),
                    p(right),
                    p(top + PREVIEW_CARD_HEIGHT),
                ],
                p(4.),
                slot_bg,
            );
            if card.thumbnail.is_none() {
                let center_y = top + (PREVIEW_WELL_TOP + PREVIEW_CARD_HEIGHT) / 2.;
                canvas.formatted_text(
                    &card.fallback_label.encode_utf16().collect::<Vec<_>>(),
                    [
                        p(left + 9.),
                        p(center_y + 12.),
                        p(right - 9.),
                        p(center_y + 28.),
                    ],
                    color(title_ink[0], title_ink[1], title_ink[2], 178),
                    &frame.footer_font,
                );
            }
            let close_bounds = preview_close_bounds(right).map(p);
            canvas.formatted_text(
                &card.title,
                [
                    p(left + 24.),
                    p(top),
                    close_bounds[0] - p(3.),
                    p(top + PREVIEW_HEADER_HEIGHT),
                ],
                rgba_color(title_ink),
                &frame.title_font,
            );
            if hover {
                if close_hover {
                    let close_bg = if light {
                        color(220, 38, 38, 27)
                    } else {
                        color(248, 113, 113, 46)
                    };
                    canvas.tile(close_bounds, p(6.), close_bg);
                }
                let close_ink = if close_hover {
                    if light {
                        color(220, 38, 38, 255)
                    } else {
                        color(252, 165, 165, 255)
                    }
                } else if light {
                    color(90, 97, 112, 230)
                } else {
                    color(178, 183, 194, 230)
                };
                let cx = (close_bounds[0] + close_bounds[2]) / 2.;
                let cy = (close_bounds[1] + close_bounds[3]) / 2.;
                let r = p(3.5);
                canvas.line([cx - r, cy - r], [cx + r, cy + r], p(1.4), close_ink);
                canvas.line([cx + r, cy - r], [cx - r, cy + r], p(1.4), close_ink);
            }
        }
        if pages > 1 {
            let y = height - p(30.);
            for (step, x, text, enabled) in [
                (-1, p(PREVIEW_PADDING), "‹", self.page > 0),
                (
                    1,
                    width - p(PREVIEW_PADDING + 30.),
                    "›",
                    self.page + 1 < pages,
                ),
            ] {
                if enabled && self.hovered == Some(PreviewHit::Page(step)) {
                    let feedback = if light {
                        color(24, 146, 113, 19)
                    } else {
                        color(107, 218, 176, 26)
                    };
                    canvas.tile([x, y, x + p(30.), y + p(22.)], p(6.), feedback);
                }
                canvas.formatted_text(
                    &text.encode_utf16().collect::<Vec<_>>(),
                    [x, y, x + p(30.), y + p(22.)],
                    color(
                        title_ink[0],
                        title_ink[1],
                        title_ink[2],
                        if enabled { 255 } else { 95 },
                    ),
                    &frame.footer_font,
                );
            }
            let page = format!("{} / {pages}", self.page + 1);
            canvas.formatted_text(
                &page.encode_utf16().collect::<Vec<_>>(),
                [width / 2. - p(30.), y, width / 2. + p(30.), y + p(22.)],
                color(title_ink[0], title_ink[1], title_ink[2], 178),
                &frame.footer_font,
            );
        }
        canvas.finish()?;
        for (index, card) in self.cards.iter().enumerate() {
            let Some(icon) = self.app_icon.as_ref().or(card.icon.as_ref()) else {
                continue;
            };
            let left = PREVIEW_PADDING + index as f64 * (frame.card_width + PREVIEW_GAP);
            canvas.icon(
                icon.0,
                p(left + 4.).round() as i32,
                p(top + (PREVIEW_HEADER_HEIGHT - PREVIEW_HEADER_ICON) / 2.).round() as i32,
                p(PREVIEW_HEADER_ICON).round() as i32,
            );
            if card.thumbnail.is_none() {
                let center_x = left + frame.card_width / 2.;
                let center_y = top + (PREVIEW_WELL_TOP + PREVIEW_CARD_HEIGHT) / 2. - 8.;
                canvas.icon(
                    icon.0,
                    p(center_x - 14.).round() as i32,
                    p(center_y - 14.).round() as i32,
                    p(28.).round() as i32,
                );
            }
        }
        let _ = unsafe { InvalidateRect(Some(self.window.0), None, false) };
        Ok(())
    }

    pub fn contains(&self, pt: POINT) -> bool {
        self.frame.as_ref().is_some_and(|frame| {
            (frame.shown_origin.x..frame.shown_origin.x + frame.size.0).contains(&pt.x)
                && (frame.shown_origin.y..frame.shown_origin.y + frame.size.1).contains(&pt.y)
        })
    }

    fn hit(&self, point: POINT) -> Option<PreviewHit> {
        let frame = self.frame.as_ref()?;
        let local_x = point.x - frame.shown_origin.x;
        let x = f64::from(local_x) / frame.dpi;
        let y = f64::from(point.y - frame.shown_origin.y) / frame.dpi;
        if (PREVIEW_PADDING..PREVIEW_PADDING + PREVIEW_CARD_HEIGHT).contains(&y) {
            if let Some(index) = self.card_at(local_x) {
                let right = PREVIEW_PADDING
                    + index as f64 * (frame.card_width + PREVIEW_GAP)
                    + frame.card_width;
                let [left, top, right, bottom] = preview_close_bounds(right);
                if (left..right).contains(&x) && (top..bottom).contains(&y) {
                    return Some(PreviewHit::Close(index));
                }
                return Some(PreviewHit::Card(index));
            }
            None
        } else if self.page_count() > 1
            && (PREVIEW_PADDING + PREVIEW_CARD_HEIGHT + 6.
                ..PREVIEW_PADDING + PREVIEW_CARD_HEIGHT + 28.)
                .contains(&y)
        {
            let right = f64::from(frame.size.0) / frame.dpi - PREVIEW_PADDING;
            if self.page > 0 && (PREVIEW_PADDING..PREVIEW_PADDING + 30.).contains(&x) {
                Some(PreviewHit::Page(-1))
            } else if self.page + 1 < self.page_count() && (right - 30. ..right).contains(&x) {
                Some(PreviewHit::Page(1))
            } else {
                None
            }
        } else {
            None
        }
    }

    pub fn feedback(&mut self, point: POINT, down: bool) -> Result<()> {
        let hovered = self.hit(point);
        let pressed = if down {
            hovered
        } else {
            self.pressed
                .filter(|_| unsafe { GetAsyncKeyState(VK_LBUTTON.0.into()) < 0 })
        };
        if self.hovered != hovered || self.pressed != pressed {
            self.hovered = hovered;
            self.pressed = pressed;
            self.paint()?;
        }
        Ok(())
    }

    pub fn turn_page(&mut self, step: i32) -> Result<()> {
        let next = self
            .page
            .saturating_add_signed(step as isize)
            .min(self.page_count().saturating_sub(1));
        if self.page != next {
            self.page = next;
            self.render_page()?;
        }
        Ok(())
    }

    pub fn click_at(&mut self, point: POINT) -> Result<Option<PreviewClick>> {
        match self.hit(point) {
            Some(PreviewHit::Card(index)) => {
                Ok(Some(PreviewClick::Activate(self.cards[index].source)))
            }
            Some(PreviewHit::Close(index)) => {
                Ok(Some(PreviewClick::Close(self.cards[index].source)))
            }
            Some(PreviewHit::Page(step)) => {
                self.turn_page(step)?;
                Ok(None)
            }
            None => Ok(None),
        }
    }

    pub fn is_open(&self) -> bool {
        self.frame.is_some() && !matches!(self.motion, PreviewMotion::Closing { .. })
    }

    pub fn choose(&self, x: i32) {
        if let Some(index) = self.card_at(x) {
            activate(self.cards[index].source);
        }
    }

    fn card_at(&self, x: i32) -> Option<usize> {
        let frame = self.frame.as_ref()?;
        let x = f64::from(x) / frame.dpi - PREVIEW_PADDING;
        let pitch = frame.card_width + PREVIEW_GAP;
        let index = (x / pitch) as usize;
        (x >= 0. && x % pitch < frame.card_width && index < self.cards.len()).then_some(index)
    }

    pub fn hide(&mut self) {
        let _ = unsafe { ShowWindow(self.window.0, SW_HIDE) };
        self.spare_frame = self.frame.take().or_else(|| self.spare_frame.take());
        self.clear_contents();
        self.hidden_since.get_or_insert_with(Instant::now);
    }

    pub fn expire_cache(&mut self, now: Instant) {
        if self.frame.is_none()
            && self.hidden_since.is_some_and(|t| now.saturating_duration_since(t) >= PREVIEW_CACHE_TTL)
        {
            self.spare_frame = None;
            self.thumbnails.clear();
            self.hidden_since = None;
        }
    }

    fn clear_contents(&mut self) {
        self.recycle_thumbnails();
        self.sources.clear();
        self.app_icon = None;
        self.app_title.clear();
        self.view = None;
        self.page = 0;
        self.hovered = None;
        self.pressed = None;
    }

    pub fn redraw(&self) {
        let mut paint = PAINTSTRUCT::default();
        unsafe {
            let dc = BeginPaint(self.window.0, &mut paint);
            if !dc.is_invalid()
                && let Some(frame) = &self.frame
            {
                let _ = frame.canvas.blit(
                    dc,
                    RECT {
                        left: 0,
                        top: 0,
                        right: frame.size.0,
                        bottom: frame.size.1,
                    },
                );
            }
            let _ = EndPaint(self.window.0, &paint);
        }
    }
}

pub fn set_u32(hwnd: HWND, attr: DWMWINDOWATTRIBUTE, value: u32) {
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attr,
            (&value as *const u32).cast(),
            size_of::<u32>() as u32,
        )
    };
}
