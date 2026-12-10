use crate::{
    Media, Options,
    app_runtime::{self, Feature},
    app_window::{self, AppWindow},
    appearance::{App, Controls, Season, Settings},
    desktop::{self, DragImage, Preview, Window},
    glyphs::{self, Glyph},
    graphics::{Drawing, Glass, color, draw_attention_dot, rgba_color},
    layout::{Hover, IconPlacement, Layout},
    media_control::{self, Command as MusicCommand},
    media_preview::{self, MediaPreview},
    menus::{self, Action as MenuAction, Menu, Selection},
    notice_preview::{self, Action as NoticeAction, NoticePreview},
    pins,
    quick_controls::{
        self, Change as QuickChange, Page as QuickPage, Panel, Snapshot as QuickSnapshot,
    },
    seasonal::{self, SeasonalOverlay, SpectrumArea},
    shell::{self, Icon, Indicator, Tile},
    shell_actions,
    spectrum::BANDS,
    status_panels::{self, Kind as StatusKind, NoticeKey},
    taskbar, tray_overflow::{self, NativeMenu, NativeMenuAnchor},
    unread_badge::WeChatBadge,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        mpsc::{Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};
use windows::{
    Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation},
    Win32::{
        Foundation::{HINSTANCE, HWND, POINT, RECT, SYSTEMTIME},
        Graphics::{
            Direct2D::{Common::*, ID2D1Bitmap, ID2D1PathGeometry},
            DirectWrite::*,
            Dwm::{DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE},
            Gdi::{
                ClientToScreen, GetDC, GetMonitorInfoW, GetPixel, MONITOR_DEFAULTTONEAREST,
                MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow, ReleaseDC,
            },
        },
        Media::Audio::{
            Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia,
            eRender,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime},
        },
        UI::{
            HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetCapture, GetKeyState, ReleaseCapture, SetCapture, VK_DOWN,
                VK_ESCAPE, VK_LBUTTON, VK_RBUTTON, VK_RETURN, VK_SHIFT, VK_UP,
            },
            Shell::{DragAcceptFiles, HDROP},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, Result, w},
};
use windows_numerics::Vector2;

const HEIGHT: f64 = 132.;
const BACKDROP_BOTTOM: f64 = 130.;
const MAXIMIZED_WINDOW_GAP_PX: i32 = 4;
const MUSIC_WIDTH: f64 = 227.;
const MUSIC_WAVE_HEIGHT: f64 = 24.;
const STATUS_BUTTON_SIZE: f64 = 30.;
const TRAY_BUTTON_LEFT: f64 = 4.;
const TRAY_WIDTH: f64 = 35.;
const INPUT_BUTTON_LEFT: f64 = 3.;
const INPUT_BUTTON_RIGHT: f64 = INPUT_BUTTON_LEFT + STATUS_BUTTON_SIZE;
const SHOW_DESKTOP_WIDTH: f64 = 16.;
const BASE_STRIP_WIDTH: f64 = 186. + TRAY_WIDTH + SHOW_DESKTOP_WIDTH;
const BELL_WIDTH: f64 = 34.;
const HSHELL_RUDEAPPACTIVATED: u32 = 0x8004;
const BACKDROP_SAMPLE_STOPS: [f32; 5] = [0.08, 0.29, 0.50, 0.71, 0.92];

struct Visuals {
    drawing: Drawing,
    pudding: ID2D1Bitmap,
    start_mark: ID2D1PathGeometry,
    input: Glyph,
    wifi: Glyph,
    ethernet: Glyph,
    offline: Glyph,
    volume: Glyph,
    muted: Glyph,
    bell: Glyph,
    music: Glyph,
    previous: Glyph,
    next: Glyph,
    play: Glyph,
    pause: Glyph,
    clock_font: IDWriteTextFormat,
    date_font: IDWriteTextFormat,
    title_font: IDWriteTextFormat,
    artist_font: IDWriteTextFormat,
    input_font: IDWriteTextFormat,
}

impl Visuals {
    fn new(size: (i32, i32), scale: f64) -> Result<Self> {
        let drawing = Drawing::new(size.0, size.1)?;
        let fonts: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let format = |size: f64, centered: bool, weight| -> Result<IDWriteTextFormat> {
            unsafe {
                let font = fonts.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    (size * scale) as f32,
                    w!("zh-CN"),
                )?;
                if centered {
                    font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                }
                font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let ellipsis = fonts.CreateEllipsisTrimmingSign(&font)?;
                font.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &ellipsis,
                )?;
                Ok(font)
            }
        };
        Ok(Self {
            pudding: drawing.pudding_bitmap()?,
            start_mark: start_mark(&drawing)?,
            input: Glyph::new(&drawing, glyphs::INPUT_UNAVAILABLE)?,
            wifi: Glyph::new(&drawing, glyphs::WIFI)?,
            ethernet: Glyph::new(&drawing, glyphs::WIRED)?,
            offline: Glyph::new(&drawing, glyphs::OFFLINE)?,
            volume: Glyph::volume(&drawing, false)?,
            muted: Glyph::volume(&drawing, true)?,
            bell: Glyph::new(&drawing, glyphs::BELL)?,
            music: Glyph::new(&drawing, glyphs::NOTE)?,
            previous: Glyph::new(&drawing, glyphs::PREVIOUS)?,
            next: Glyph::new(&drawing, glyphs::NEXT)?,
            play: Glyph::new(&drawing, glyphs::PLAY)?,
            pause: Glyph::new(&drawing, glyphs::PAUSE)?,
            clock_font: format(12.5, true, DWRITE_FONT_WEIGHT_NORMAL)?,
            date_font: format(10.5, true, DWRITE_FONT_WEIGHT_NORMAL)?,
            title_font: format(12., false, DWRITE_FONT_WEIGHT_NORMAL)?,
            artist_font: format(10., false, DWRITE_FONT_WEIGHT_NORMAL)?,
            input_font: format(13.25, true, DWRITE_FONT_WEIGHT_MEDIUM)?,
            drawing,
        })
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Network {
    #[default]
    Offline,
    Wifi,
    Ethernet,
}

#[derive(Default, PartialEq)]
struct Status {
    input: &'static str,
    network: Network,
    muted: bool,
    time: String,
    date: String,
}

impl Status {
    fn read(time: SYSTEMTIME) -> Self {
        let connected = |profile: &windows::Networking::Connectivity::ConnectionProfile| {
            profile
                .GetNetworkConnectivityLevel()
                .is_ok_and(|level| level != NetworkConnectivityLevel::None)
        };
        let profile = NetworkInformation::GetInternetConnectionProfile()
            .ok()
            .filter(connected)
            .or_else(|| {
                NetworkInformation::GetConnectionProfiles()
                    .ok()?
                    .into_iter()
                    .find(connected)
            });
        let network = profile.map_or(Network::Offline, |profile| {
            if profile.IsWlanConnectionProfile().unwrap_or(false) {
                Network::Wifi
            } else {
                Network::Ethernet
            }
        });
        let input = crate::input_method::Target::current().map_or("", |target| target.badge());
        Self {
            input,
            network,
            muted: mute().unwrap_or(false),
            time: format!("{:02}:{:02}:{:02}", time.wHour, time.wMinute, time.wSecond),
            date: format!(
                "{}月{}日 周{}",
                time.wMonth,
                time.wDay,
                ["日", "一", "二", "三", "四", "五", "六"][time.wDayOfWeek as usize]
            ),
        }
    }
}

fn mute() -> Result<bool> {
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_INPROC_SERVER, None)?;
        volume.GetMute().map(|v| v.as_bool())
    }
}

fn light_theme(value: u8) -> bool {
    match value {
        1 => false,
        2 => true,
        _ => {
            let mut light = 1u32;
            let mut len = size_of::<u32>() as u32;
            unsafe {
                let _ = RegGetValueW(
                    HKEY_CURRENT_USER,
                    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                    w!("AppsUseLightTheme"),
                    RRF_RT_REG_DWORD,
                    None,
                    Some((&mut light as *mut u32).cast()),
                    Some(&mut len),
                );
            }
            light != 0
        }
    }
}

fn display() -> (RECT, f64) {
    let (work, _, scale) = display_info();
    (work, scale)
}

pub(crate) fn display_info() -> (RECT, RECT, f64) {
    monitor_info(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
}

fn monitor_info_at(point: POINT) -> (RECT, RECT, f64) {
    monitor_info(point, MONITOR_DEFAULTTONEAREST)
}

fn monitor_info(point: POINT, flags: windows::Win32::Graphics::Gdi::MONITOR_FROM_FLAGS) -> (RECT, RECT, f64) {
    unsafe {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = MonitorFromPoint(point, flags);
        let _ = GetMonitorInfoW(monitor, &mut info);
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x >= 96
        {
            f64::from(dpi_x)
        } else {
            f64::from(GetDpiForSystem().max(96))
        };
        (info.rcWork, info.rcMonitor, dpi / 96.)
    }
}

struct Position {
    origin: POINT,
    size: (i32, i32),
    left: f64,
    top: f64,
}

impl Position {
    fn new(layout: &Layout, work: RECT, scale: f64, gap: f64, compare_legacy: bool) -> Self {
        let pixel = |number: f64| (number * scale).round() as i32;
        let width = pixel(layout.host_width);
        let height = pixel(HEIGHT);
        let left = work.left + ((work.right - work.left) - width) / 2;
        let mut bottom = work.bottom - pixel(gap);
        unsafe {
            if compare_legacy && let Ok(legacy) = FindWindowW(None, w!("Pudding Dock")) {
                let mut bounds = RECT::default();
                if IsWindowVisible(legacy).as_bool() && GetWindowRect(legacy, &mut bounds).is_ok() {
                    bottom = bounds.bottom - pixel(HEIGHT - BACKDROP_BOTTOM + layout.height + 10.);
                }
            }
        }
        Self {
            origin: POINT {
                x: left,
                y: bottom - pixel(BACKDROP_BOTTOM),
            },
            size: (width, height),
            left: (layout.host_width - layout.width) / 2.,
            top: BACKDROP_BOTTOM - layout.height,
        }
    }

    fn point(&self, point: POINT, scale: f64) -> (f64, f64) {
        (
            (f64::from(point.x - self.origin.x) / scale) - self.left,
            (f64::from(point.y - self.origin.y) / scale) - self.top,
        )
    }
}

struct HoverCaption {
    window: Window,
    canvas: Drawing,
    factory: IDWriteFactory,
    font: IDWriteTextFormat,
    content: Option<(String, bool)>,
    origin: Option<(i32, i32)>,
    base_pos: (i32, i32),
    scale: f32,
    revealed: Option<Instant>,
    hiding: Option<(Instant, f32, f32)>,
    width: i32,
}

impl HoverCaption {
    fn new(instance: HINSTANCE, scale: f32) -> Result<Self> {
        Ok(Self {
            window: Window::new(
                instance,
                w!("Pudding Dock Caption"),
                WS_EX_LAYERED | WS_EX_TRANSPARENT,
            )?,
            canvas: Drawing::new((236. * scale).round() as i32, (28. * scale).round() as i32)?,
            factory: unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? },
            font: crate::popup::font(12., scale, DWRITE_FONT_WEIGHT_MEDIUM)?,
            content: None,
            origin: None,
            base_pos: (0, 0),
            scale,
            revealed: None,
            hiding: None,
            width: 0,
        })
    }

    fn show(
        &mut self,
        name: String,
        work: RECT,
        center: i32,
        top: i32,
        scale: f32,
        light: bool,
        animate: bool,
    ) -> Result<()> {
        let p = |size| size * scale;
        let height = p(28.).round();
        let was_hiding = self.hiding.take().is_some();
        if was_hiding {
            self.revealed = Some(Instant::now());
        }
        let changed = !self
            .content
            .as_ref()
            .is_some_and(|(current, theme)| name == *current && light == *theme);
        if changed {
            let text = utf16(&name);
            let layout = unsafe {
                self.factory
                    .CreateTextLayout(&text, &self.font, p(216.), height)?
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            unsafe { layout.GetMetrics(&mut metrics)? };
            self.width = ((metrics.widthIncludingTrailingWhitespace + p(22.)).ceil() as i32)
                .clamp(1, p(236.).round() as i32);
            let width = self.width as f32;
            let (fill, ink, edge) = if light {
                (
                    [248, 250, 252, 242],
                    [24, 26, 31, 255],
                    [[255, 255, 255, 176], [0, 0, 0, 40], [0, 0, 0, 32]],
                )
            } else {
                (
                    [25, 27, 31, 232],
                    [244, 245, 247, 255],
                    [
                        [255, 255, 255, 56],
                        [255, 255, 255, 28],
                        [255, 255, 255, 18],
                    ],
                )
            };
            self.canvas.begin(None, color(0, 0, 0, 0))?;
            self.canvas
                .tile([0., 0., width, height], p(9.), rgba_color(fill));
            let border = self.canvas.gradient(
                0.,
                height,
                &[(0., edge[0]), (0.45, edge[1]), (1., edge[2])],
            )?;
            self.canvas.outline(
                [p(0.5), p(0.5), width - p(0.5), height - p(0.5)],
                p(8.5),
                p(1.),
                &border,
            );
            self.canvas.formatted_text(
                &text,
                [p(11.), 0., width - p(10.), height],
                rgba_color(ink),
                &self.font,
            );
            self.canvas.finish()?;
            self.content = Some((name, light));
        }
        let x =
            (center - self.width / 2).clamp(work.left, (work.right - self.width).max(work.left));
        let base_y = top.max(work.top);
        self.base_pos = (x, base_y);
        self.scale = scale;
        let (reveal, alpha) = if animate {
            let elapsed = self
                .revealed
                .get_or_insert_with(Instant::now)
                .elapsed()
                .as_secs_f32();
            let t = (elapsed / 0.14).clamp(0., 1.);
            let eased = crate::popup::ease_out_cubic(t);
            ((p(6.) * (1. - eased)).round() as i32, eased)
        } else {
            (0, 1.)
        };
        let y = base_y + reveal;
        let alpha_byte = (alpha * 255.).round().clamp(1., 255.) as u8;
        if changed || was_hiding || self.origin != Some((x, y)) || alpha_byte < 255 {
            let point = POINT { x, y };
            self.canvas.show_alpha(self.window.0, point, None, alpha_byte)?;
            if self.origin.is_none() {
                self.window
                    .place(point, p(236.).round() as i32, height as i32, HWND_TOPMOST)?;
            }
            self.origin = Some((x, y));
        }
        Ok(())
    }

    fn begin_hide(&mut self) {
        if self.origin.is_none() || self.hiding.is_some() {
            return;
        }
        let now = Instant::now();
        let (from_offset, from_alpha) = if let Some(started) = self.revealed {
            let t = (now.saturating_duration_since(started).as_secs_f32() / 0.14).clamp(0., 1.);
            let eased = crate::popup::ease_out_cubic(t);
            (6. * (1. - eased), eased)
        } else {
            (0., 1.)
        };
        self.hiding = Some((now, from_offset, from_alpha));
    }

    fn tick(&mut self, now: Instant) -> Result<bool> {
        if let Some((started, from_offset, from_alpha)) = self.hiding {
            let t = (now.saturating_duration_since(started).as_secs_f32() / 0.10).clamp(0., 1.);
            if t >= 1. {
                self.hide();
                return Ok(false);
            }
            let eased = crate::popup::ease_out_quad(t);
            let offset = from_offset + (4. - from_offset) * eased;
            let alpha = from_alpha * (1. - eased);
            let point = POINT {
                x: self.base_pos.0,
                y: self.base_pos.1 + (offset * self.scale).round() as i32,
            };
            let alpha_byte = (alpha * 255.).round().clamp(1., 255.) as u8;
            self.canvas.show_alpha(self.window.0, point, None, alpha_byte)?;
            self.origin = Some((point.x, point.y));
            return Ok(true);
        }
        if let Some(started) = self.revealed
            && self.origin.is_some()
        {
            let t = (now.saturating_duration_since(started).as_secs_f32() / 0.14).clamp(0., 1.);
            if t < 1. {
                let eased = crate::popup::ease_out_cubic(t);
                let point = POINT {
                    x: self.base_pos.0,
                    y: self.base_pos.1 + (6. * self.scale * (1. - eased)).round() as i32,
                };
                let alpha_byte = (eased * 255.).round().clamp(1., 255.) as u8;
                self.canvas.show_alpha(self.window.0, point, None, alpha_byte)?;
                self.origin = Some((point.x, point.y));
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn hide(&mut self) {
        self.revealed = None;
        self.hiding = None;
        if self.origin.take().is_some() {
            let _ = unsafe { ShowWindow(self.window.0, SW_HIDE) };
        }
    }
}

enum ClosingOverlay {
    Menu(Menu),
    Quick(Panel),
    Status(status_panels::Panel),
    Tray(crate::tray_overflow::Panel),
}

impl ClosingOverlay {
    fn tick(&mut self, now: Instant) -> Result<bool> {
        match self {
            Self::Menu(menu) => menu.tick(now),
            Self::Quick(panel) => panel.tick(now),
            Self::Status(panel) => panel.tick(now),
            Self::Tray(panel) => panel.tick(now),
        }
    }

    fn is_closed(&self) -> bool {
        match self {
            Self::Menu(menu) => menu.is_closed(),
            Self::Quick(panel) => panel.is_closed(),
            Self::Status(panel) => panel.is_closed(),
            Self::Tray(panel) => panel.is_closed(),
        }
    }
}

struct TileIcon {
    source: String,
    icon: Icon,
    bitmap: Option<ID2D1Bitmap>,
    plate: crate::graphics::IconPlate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowMode {
    Windowed,
    Maximized,
    Fullscreen,
}

impl WindowMode {
    fn classify(covers_screen: bool, maximized_here: bool, style: u32) -> Self {
        // A maximized window's resize borders can extend beyond the work area.
        let has_frame = style & WS_CAPTION.0 == WS_CAPTION.0 || style & WS_THICKFRAME.0 != 0;
        if covers_screen && !(maximized_here && has_frame) {
            Self::Fullscreen
        } else if maximized_here {
            Self::Maximized
        } else {
            Self::Windowed
        }
    }
}

#[cfg(test)]
mod foreground_tests {
    use super::*;

    #[test]
    fn distinguishes_maximized_frames_from_borderless_fullscreen() {
        let framed = WS_OVERLAPPEDWINDOW.0;
        assert_eq!(WindowMode::classify(false, false, framed), WindowMode::Windowed);
        assert_eq!(WindowMode::classify(false, true, framed), WindowMode::Maximized);
        assert_eq!(WindowMode::classify(true, true, framed), WindowMode::Maximized);
        assert_eq!(WindowMode::classify(true, false, WS_POPUP.0), WindowMode::Fullscreen);
        assert_eq!(WindowMode::classify(true, true, WS_POPUP.0), WindowMode::Fullscreen);
    }
}

struct Dock {
    instance: HINSTANCE,
    preview: Preview,
    glass: Option<Glass>,
    backdrop: Window,
    surface: Window,
    visuals: Visuals,
    settings: Settings,
    tiles: Vec<Tile>,
    all_tiles: Vec<Tile>,
    overflow_tiles: Vec<Tile>,
    window_scan: Option<Receiver<WindowScan>>,
    pin_prune: Option<Receiver<Vec<String>>>,
    start_mouse_down: bool,
    suppress_left_click: bool,
    menu_slot: Option<usize>,
    tray_menu: Option<NativeMenu>,
    launches: shell::Launches,
    icons: HashMap<String, TileIcon>,
    layout: Layout,
    position: Position,
    scale: f64,
    work: RECT,
    screen: RECT,
    light: bool,
    surface_light: bool,
    backdrop_samples: [[u8; 3]; BACKDROP_SAMPLE_STOPS.len()],
    next_backdrop_sample: Instant,
    auto_hide_offset: f64,
    auto_hide_revealed: bool,
    window_mode: WindowMode,
    maximized_scan: Option<(Instant, bool)>,
    status: Status,
    hover: Vec<Hover>,
    slots: Vec<IconPlacement>,
    resting_slots: Vec<IconPlacement>,
    caption: Option<HoverCaption>,
    caption_resume: Option<Instant>,
    native_popup_pending: Option<Instant>,
    native_popup_visible: bool,
    hovered: Option<(usize, Instant)>,
    context_press: Option<Option<usize>>,
    control_hover: Option<Control>,
    pressed: Option<Press>,
    launch_bounces: HashMap<String, LaunchBounce>,
    preview_slot: Option<usize>,
    preview_leave: Option<Instant>,
    preview_suppressed_slot: Option<usize>,
    notice_preview: Option<NoticePreview>,
    media_preview: Option<(u32, MediaPreview)>,
    cached_media_preview: Option<MediaPreview>,
    wave: [f32; BANDS],
    wave_smoothed: [f32; BANDS],
    wave_peaks: [f32; BANDS],
    wave_phase: f32,
    has_music: bool,
    media_controller: Option<media_control::Controller>,
    netease_window: Option<(HWND, u32)>,
    music_track: Option<media_control::Track>,
    music_intent: Option<(bool, Instant)>,
    music_cover: Option<ID2D1Bitmap>,
    music_accent: Option<[u8; 3]>,
    next_music_read: Instant,
    music_failures: u32,
    music_commands: u32,
    music_tracks_followed: u32,
    editable: bool,
    drag: Option<Drag>,
    reload_tray: bool,
    running_order: HashMap<String, usize>,
    flashing: HashSet<usize>,
    wechat_badge: WeChatBadge,
    menu: Option<Menu>,
    submenu: Option<Menu>,
    submenu_close_at: Option<Instant>,
    quick: Option<Panel>,
    quick_snapshot: QuickSnapshot,
    quick_prefetch: Option<Receiver<QuickSnapshot>>,
    status_popup: Option<status_panels::Panel>,
    tray_popup: Option<crate::tray_overflow::Panel>,
    closing_overlays: Vec<ClosingOverlay>,
    notice_snapshot: status_panels::NoticeStatus,
    seen_notices: HashSet<NoticeKey>,
    notice_visits: HashMap<String, i64>,
    focused_notice_app: Option<String>,
    notice_prefetch: Option<Receiver<status_panels::NoticeStatus>>,
    next_notice_prefetch: Instant,
    fast_notice_until: Instant,
    popup_keys: [bool; 6],
    close_preview: Option<Vec<shell::OpenWindow>>,
    exiting: HashMap<String, Receiver<bool>>,
    active_tip: Option<(String, Instant)>,
    taskbar_guard: Option<taskbar::Guard>,
    taskbar_error: Option<String>,
    enabled: bool,
    native: bool,
    fixture: bool,
    main_window: Option<AppWindow>,
    settings_message: Option<(&'static str, bool)>,
    settings_error: Option<String>,
    settings_startup: bool,
    appbar: Option<app_runtime::AppBar>,
    reservation_controls: Option<Controls>,
    entrance: Option<Instant>,
    entrance_offset: i32,
    seasonal_overlay: Option<SeasonalOverlay>,
    seasonal_music_playing: bool,
    next_seasonal_frame: Instant,
}

impl Drop for Dock {
    fn drop(&mut self) {
        self.appbar = None;
        self.taskbar_guard = None;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    Pinned,
    Running,
    Background,
}

struct WindowScan {
    started: Instant,
    pins: Vec<App>,
    wallpaper: bool,
    tiles: Vec<Tile>,
    status: Status,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Music(MusicCommand),
    Tray,
    Input,
    Quick,
    Notices,
    Calendar,
    ShowDesktop,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    Tile(usize),
    Control(Control),
}

struct LaunchBounce {
    app: App,
    previous_windows: HashSet<(usize, u32)>,
    previous_foreground: HWND,
    receipt: Option<shell::AppLaunch>,
    requested_at: Instant,
    cold_started_at: Arc<OnceLock<Instant>>,
    landing: Option<LaunchLanding>,
    animated: bool,
    watch_background_process: bool,
}

struct LaunchLanding {
    contact: Instant,
    rebound: Duration,
}

impl LaunchBounce {
    const CYCLE: Duration = Duration::from_millis(580);
    const FLIGHT: Duration = Duration::from_millis(430);
    const HEIGHT: f64 = 11.;
    const REBOUND: Duration = Duration::from_millis(270);
    const REBOUND_HEIGHT: f64 = 2.8;
    const TIMEOUT: Duration = Duration::from_secs(60);

    fn phase(&self, now: Instant) -> Duration {
        let Some(&started) = self.cold_started_at.get() else {
            return Duration::ZERO;
        };
        let elapsed = now.saturating_duration_since(started);
        Duration::from_nanos((elapsed.as_nanos() % Self::CYCLE.as_nanos()) as u64)
    }

    fn finish(&mut self, now: Instant, rebound: bool) {
        if self.landing.is_none() {
            let phase = self.phase(now);
            let remaining = if self.animated && !phase.is_zero() {
                Self::FLIGHT.saturating_sub(phase)
            } else {
                Duration::ZERO
            };
            self.landing = Some(LaunchLanding {
                contact: now + remaining,
                rebound: if rebound && !remaining.is_zero() {
                    Self::REBOUND
                } else {
                    Duration::ZERO
                },
            });
        }
    }

    fn observe(&mut self, scan_started: Instant, tiles: &[Tile], now: Instant) {
        if self.landing.is_some()
            || self
                .cold_started_at
                .get()
                .is_none_or(|&started| scan_started < started)
        {
            return;
        }
        let foreground = unsafe { GetForegroundWindow() };
        let opened = tiles.iter().any(|tile| {
            let same_tile = tile.app.id == self.app.id;
            (same_tile && self.watch_background_process && tile.indicator == Indicator::Background)
                || tile.windows.iter().any(|window| {
                    let newly_visible = !self
                        .previous_windows
                        .contains(&(window.handle.0 as usize, window.owner));
                    let newly_activated = self.receipt.is_some()
                        && window.handle == foreground
                        && foreground != self.previous_foreground;
                    (newly_visible || newly_activated)
                        && (same_tile
                            || self
                                .receipt
                                .as_ref()
                                .is_some_and(|receipt| receipt.matches_window(&self.app, window)))
                        && window.valid()
                        && unsafe { IsWindowVisible(window.handle).as_bool() }
                })
        });
        if opened {
            self.finish(now, true);
        }
    }

    fn offset(&self, now: Instant) -> f64 {
        if !self.animated {
            return 0.;
        }
        if let Some(landing) = &self.landing
            && let Some(elapsed) = now.checked_duration_since(landing.contact)
        {
            if elapsed >= landing.rebound {
                return 0.;
            }
            // The rebound peaks at one third of the interval and comes to rest at zero velocity.
            let t = elapsed.div_duration_f64(landing.rebound);
            return -Self::REBOUND_HEIGHT * (27. / 4.) * t * (1. - t).powi(2);
        }
        let t = self.phase(now).div_duration_f64(Self::FLIGHT).min(1.);
        -4. * Self::HEIGHT * t * (1. - t)
    }
}

#[cfg(test)]
mod launch_bounce_tests {
    use super::*;

    fn pending(started: Instant) -> LaunchBounce {
        LaunchBounce {
            app: App::new("test.app", "Test App", "test.exe"),
            previous_windows: HashSet::new(),
            previous_foreground: HWND::default(),
            receipt: None,
            requested_at: started,
            cold_started_at: Arc::new(OnceLock::from(started)),
            landing: None,
            animated: true,
            watch_background_process: false,
        }
    }

    #[test]
    fn accepted_launch_keeps_bouncing_then_lands_with_a_small_rebound() {
        let started = Instant::now();
        let mut bounce = pending(started);
        bounce.receipt = Some(shell::AppLaunch::default());
        let opened = started + Duration::from_millis(1400);
        bounce.observe(opened, &[], opened);
        assert!(bounce.landing.is_none());
        assert!(bounce.offset(opened) < -10.);

        let offset_at_open = bounce.offset(opened);
        bounce.finish(opened, true);
        let contact = started + Duration::from_millis(1590);
        assert_eq!(bounce.landing.as_ref().unwrap().contact, contact);
        assert_eq!(bounce.offset(opened), offset_at_open);
        assert!(bounce.offset(contact - Duration::from_millis(20)) < 0.);
        assert_eq!(bounce.offset(contact), 0.);
        assert!((bounce.offset(contact + Duration::from_millis(90)) + 2.8).abs() < 0.001);
        assert!(bounce.offset(contact + Duration::from_millis(250)).abs() < 0.1);
        assert_eq!(bounce.offset(contact + LaunchBounce::REBOUND), 0.);
    }

    #[test]
    fn finish_only_rebounds_after_a_successful_animated_flight() {
        let started = Instant::now();
        let paused = started + Duration::from_millis(500);
        let mut bounce = pending(started);
        bounce.finish(paused, true);
        assert_eq!(bounce.offset(paused + LaunchBounce::REBOUND), 0.);
        assert!(bounce.landing.unwrap().rebound.is_zero());

        let mut bounce = pending(started);
        bounce.finish(started + Duration::from_millis(200), false);
        assert_eq!(bounce.offset(started + LaunchBounce::FLIGHT), 0.);
        assert!(bounce.landing.unwrap().rebound.is_zero());

        let mut bounce = pending(started);
        bounce.animated = false;
        let opened = started + Duration::from_millis(200);
        bounce.finish(opened, true);
        assert_eq!(bounce.offset(opened), 0.);
        let landing = bounce.landing.unwrap();
        assert_eq!(landing.contact, opened);
        assert!(landing.rebound.is_zero());
    }

    #[test]
    fn stays_at_rest_until_the_launch_worker_confirms_a_cold_start() {
        let requested = Instant::now();
        let mut bounce = pending(requested);
        bounce.cold_started_at = Arc::new(OnceLock::new());
        let started = requested + Duration::from_millis(100);
        assert_eq!(bounce.offset(started), 0.);
        bounce.cold_started_at.set(started).unwrap();
        assert_eq!(bounce.offset(started), 0.);
        assert!(bounce.offset(started + Duration::from_millis(100)) < 0.);
    }

    #[test]
    fn only_cold_background_pins_finish_on_a_fresh_process_scan() {
        let started = Instant::now();
        let now = started + Duration::from_millis(100);
        let mut bounce = pending(started);
        let tiles = [Tile {
            app: bounce.app.clone(),
            windows: Vec::new(),
            indicator: Indicator::Background,
        }];
        bounce.observe(now, &tiles, now);
        assert!(bounce.landing.is_none());

        bounce.watch_background_process = true;
        bounce.observe(started - Duration::from_millis(1), &tiles, now);
        assert!(bounce.landing.is_none());
        bounce.observe(now, &tiles, now);
        assert!(bounce.landing.is_some());
    }
}

struct Drag {
    id: String,
    origin: POINT,
    section: Section,
    active: bool,
    image: Option<DragImage>,
    tray_hover_since: Option<Instant>,
    over_tray: bool,
    target: Option<(usize, f64)>,
}

impl Dock {
    fn new(options: &Options, media: &Media) -> Result<Self> {
        let local = options.data_dir.clone().unwrap_or_else(|| {
            std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join("Pudding")
        });
        let style = options.style_file.clone().unwrap_or_else(|| {
            std::env::current_exe()
                .unwrap_or_default()
                .with_file_name("dock-style.json")
        });
        let seen_notices = std::fs::read(local.join(status_panels::SEEN_FILE))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let settings = Settings::new(local, style);
        let (work, screen, scale) = display_info();
        let light = light_theme(settings.preferences.theme);
        let enabled = !options.native_app || settings.preferences.dock_enabled;
        let all_tiles = shell::tiles(&settings.pins, settings.preferences.show_wallpaper_engine);
        let tiles: Vec<_> = all_tiles.iter().filter(|tile| !tile.app.in_tray).cloned().collect();
        let has_music = media.player.is_some();
        let layout = Layout::new(
            &settings.appearance,
            tiles.len() + 1,
            f64::from(work.right - work.left) / scale,
            strip_width(settings.preferences.show_notification_bell, has_music),
        );
        let position = Position::new(
            &layout,
            work,
            scale,
            settings.appearance.controls.bottom_gap,
            !options.native_app,
        );
        let instance = desktop::register_class()?;
        let measuring = if options.duration.is_some() {
            WS_EX_TRANSPARENT
        } else {
            WINDOW_EX_STYLE(0)
        };
        let backdrop = Window::new(
            instance,
            if options.native_app && options.data_dir.is_none() {
                w!("Pudding Dock Glass")
            } else {
                w!("Pudding Rust Dock Comparison Glass")
            },
            WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP,
        )?;
        let surface = Window::new(
            instance,
            if options.native_app && options.data_dir.is_none() {
                w!("Pudding Dock")
            } else {
                w!("Pudding Rust Dock Comparison")
            },
            WS_EX_LAYERED | measuring,
        )?;
        let preview = Preview::new(instance, measuring)?;
        let visuals = Visuals::new(position.size, scale)?;
        let glass = Glass::styled(
            backdrop.0,
            (layout.width * scale).round() as i32,
            (layout.height * scale).round() as i32,
            (settings.appearance.corner_radius * scale) as f32,
            [0; 4],
        )
        .ok();
        if glass.is_some() {
            desktop::set_u32(backdrop.0, DWMWA_WINDOW_CORNER_PREFERENCE, 1);
            desktop::set_u32(backdrop.0, DWMWA_BORDER_COLOR, 0xffff_fffe);
        }
        let count = tiles.len() + 1;
        let editable =
            (options.data_dir.is_some() || options.native_app) && options.duration.is_none();
        let pin_prune = (editable && !settings.pins.is_empty())
            .then(|| shell::missing_pins(settings.pins.clone()));
        let mut dock = Self {
            instance,
            preview,
            glass,
            backdrop,
            surface,
            visuals,
            settings,
            all_tiles,
            overflow_tiles: Vec::new(),
            tiles,
            window_scan: None,
            pin_prune,
            start_mouse_down: false,
            suppress_left_click: false,
            menu_slot: None,
            tray_menu: None,
            launches: shell::Launches::default(),
            icons: HashMap::new(),
            layout,
            position,
            scale,
            work,
            screen,
            light,
            surface_light: light,
            backdrop_samples: [if light { [220; 3] } else { [40; 3] }; BACKDROP_SAMPLE_STOPS.len()],
            next_backdrop_sample: Instant::now(),
            auto_hide_offset: 0.,
            auto_hide_revealed: true,
            window_mode: WindowMode::Windowed,
            maximized_scan: None,
            status: Status::read(unsafe { GetLocalTime() }),
            hover: vec![Hover::default(); count],
            slots: Vec::with_capacity(count),
            resting_slots: Vec::with_capacity(count),
            caption: None,
            caption_resume: None,
            native_popup_pending: None,
            native_popup_visible: false,
            hovered: None,
            context_press: None,
            control_hover: None,
            pressed: None,
            launch_bounces: HashMap::new(),
            preview_slot: None,
            preview_leave: None,
            preview_suppressed_slot: None,
            notice_preview: None,
            media_preview: None,
            cached_media_preview: None,
            wave: [0.; BANDS],
            wave_smoothed: [0.; BANDS],
            wave_peaks: [0.; BANDS],
            wave_phase: 0.,
            has_music,
            media_controller: None,
            netease_window: None,
            music_track: None,
            music_intent: None,
            music_cover: None,
            music_accent: None,
            next_music_read: Instant::now(),
            music_failures: 0,
            music_commands: 0,
            music_tracks_followed: 0,
            editable,
            drag: None,
            reload_tray: false,
            running_order: HashMap::new(),
            flashing: HashSet::new(),
            wechat_badge: WeChatBadge::new(),
            menu: None,
            submenu: None,
            submenu_close_at: None,
            quick: None,
            quick_snapshot: QuickSnapshot::default(),
            quick_prefetch: (options.native_app && enabled).then(QuickSnapshot::read),
            status_popup: None,
            tray_popup: None,
            closing_overlays: Vec::new(),
            notice_snapshot: status_panels::NoticeStatus::default(),
            seen_notices,
            notice_visits: HashMap::new(),
            focused_notice_app: None,
            notice_prefetch: enabled.then(status_panels::prefetch_notices),
            next_notice_prefetch: Instant::now() + Duration::from_secs(12),
            fast_notice_until: Instant::now(),
            popup_keys: [false; 6],
            close_preview: None,
            exiting: HashMap::new(),
            active_tip: None,
            taskbar_guard: None,
            taskbar_error: None,
            enabled,
            native: options.native_app,
            fixture: options.data_dir.is_some(),
            main_window: None,
            settings_message: None,
            settings_error: None,
            settings_startup: app_runtime::startup_enabled(),
            appbar: None,
            reservation_controls: None,
            entrance: None,
            entrance_offset: 0,
            seasonal_overlay: None,
            seasonal_music_playing: false,
            next_seasonal_frame: Instant::now(),
        };
        if dock.enabled {
            let (mode, _) = dock.window_obstruction(Instant::now());
            dock.set_window_mode(mode);
        }
        if dock.editable {
            unsafe { DragAcceptFiles(dock.surface.0, true) };
        }
        if dock.native && dock.enabled {
            dock.start_entrance();
            if dock.settings.preferences.hide_windows_taskbar {
                let _ = dock.taskbar(true);
            } else {
                dock.reflow()?;
            }
        }
        dock.refresh_icons();
        dock.layout.arrange(&dock.hover, &mut dock.slots);
        dock.resting_slots.extend_from_slice(&dock.slots);
        dock.sample_backdrop();
        dock.place(false)?;
        Ok(dock)
    }

    fn place(&self, keep_z_order: bool) -> Result<()> {
        if !self.enabled || self.window_mode == WindowMode::Fullscreen {
            return Ok(());
        }
        let origin = self.animated_origin();
        let place = |window: &Window, point, width, height| {
            if (keep_z_order || (self.native && self.taskbar_guard.is_none()))
                && unsafe { IsWindowVisible(window.0).as_bool() }
            {
                window.move_to(point, width, height)
            } else {
                window.place(point, width, height, HWND_TOPMOST)
            }
        };
        if let Some(glass) = &self.glass {
            let width = (self.layout.width * self.scale).round() as i32;
            let height = (self.layout.height * self.scale).round() as i32;
            glass.update(
                width,
                height,
                (self.settings.appearance.corner_radius * self.scale) as f32,
                [0; 4],
            )?;
            let where_at = POINT {
                x: origin.x + (self.position.left * self.scale).round() as i32,
                y: origin.y + (self.position.top * self.scale).round() as i32,
            };
            place(&self.backdrop, where_at, width, height)?;
        }
        place(
            &self.surface,
            origin,
            self.position.size.0,
            self.position.size.1,
        )
    }

    fn place_motion(&self) -> Result<()> {
        let origin = self.animated_origin();
        if self.glass.is_some() {
            let width = (self.layout.width * self.scale).round() as i32;
            let height = (self.layout.height * self.scale).round() as i32;
            let where_at = POINT {
                x: origin.x + (self.position.left * self.scale).round() as i32,
                y: origin.y + (self.position.top * self.scale).round() as i32,
            };
            self.backdrop.move_to(where_at, width, height)?;
        }
        self.surface
            .move_to(origin, self.position.size.0, self.position.size.1)
    }

    fn reflow(&mut self) -> Result<()> {
        let (work, screen, scale) = if self.settings.preferences.follow_cursor_monitor {
            let mut cursor = POINT::default();
            let _ = unsafe { GetCursorPos(&mut cursor) };
            monitor_info_at(cursor)
        } else {
            display_info()
        };
        self.reflow_on(work, screen, scale)
    }

    fn reflow_on(&mut self, mut work: RECT, screen: RECT, new_scale: f64) -> Result<()> {
        let scale_changed = (new_scale - self.scale).abs() > 0.001;
        if scale_changed {
            self.scale = new_scale;
            self.caption = None;
            self.dismiss_all_popups();
        }
        self.screen = screen;
        if self.native && self.enabled && self.taskbar_guard.is_some()
            && !self.settings.preferences.auto_hide_dock
            && !self.settings.preferences.smart_hide_dock
            && !self.settings.preferences.follow_cursor_monitor
        {
            let appbar = self.appbar.get_or_insert_with(|| app_runtime::AppBar::new(self.surface.0));
            let mut appearance = self.settings.appearance.clone();
            if let Some(controls) = self.reservation_controls {
                appearance.controls = controls;
            }
            let px = |dip: f64| (dip * self.scale).round() as i32;
            let reserved = px(appearance.controls.bottom_gap) + px(BACKDROP_BOTTOM)
                - px(BACKDROP_BOTTOM - appearance.height()) + MAXIMIZED_WINDOW_GAP_PX;
            if let Some(bounds) = appbar.reserve(screen, reserved) {
                work.left = bounds.left;
                work.right = bounds.right;
            }
        } else if self.appbar.take().is_some() {
            // Removing our AppBar changes rcWork. Use the shell's new edge immediately.
            work = monitor_info_at(POINT { x: screen.left, y: screen.top }).0;
        }
        if self.taskbar_guard.is_some() {
            work.bottom = screen.bottom;
        }
        self.work = work;
        let system = strip_width(
            self.settings.preferences.show_notification_bell,
            self.has_music,
        );
        self.partition_overflow(
            f64::from(self.work.right - self.work.left) / self.scale,
            system,
        );
        self.layout = Layout::new(
            &self.settings.appearance,
            self.tiles.len() + 1,
            f64::from(self.work.right - self.work.left) / self.scale,
            system,
        );
        let position = Position::new(
            &self.layout,
            self.work,
            self.scale,
            self.settings.appearance.controls.bottom_gap,
            !self.native,
        );
        if scale_changed || position.size != self.position.size {
            self.visuals = Visuals::new(position.size, self.scale)?;
            for entry in self.icons.values_mut() {
                if let Ok((bmp, plate)) =
                    self.visuals.drawing.bitmap_from_icon_classified(entry.icon.0)
                {
                    entry.bitmap = Some(bmp);
                    entry.plate = plate;
                } else {
                    entry.bitmap = None;
                    entry.plate = crate::graphics::IconPlate::Light;
                }
            }
            let cover = self
                .music_track
                .as_ref()
                .and_then(|track| self.visuals.drawing.bitmap_and_accent(&track.cover).ok());
            self.music_cover = cover.as_ref().map(|(bmp, _)| bmp.clone());
            self.music_accent = cover.and_then(|(_, accent)| accent);
        }
        self.position = position;
        self.hover.resize(self.tiles.len() + 1, Hover::default());
        self.layout.arrange(&self.hover, &mut self.slots);
        self.layout.arrange(
            &vec![Hover::default(); self.hover.len()],
            &mut self.resting_slots,
        );
        self.next_seasonal_frame = Instant::now();
        // Resizing the glass must not raise it in front of the icon surface or an open popup.
        self.place(true)
    }

    fn sample_backdrop(&mut self) -> bool {
        if self.entrance.is_some() || self.auto_hide_offset >= 2. * self.scale
            || !unsafe { IsWindowVisible(self.surface.0).as_bool() }
        {
            return false;
        }
        let bottom = self.animated_origin().y + (BACKDROP_BOTTOM * self.scale).round() as i32;
        let dock_left =
            self.position.origin.x + (self.position.left * self.scale).round() as i32;
        let dock_w = (self.layout.width * self.scale).round().max(1.) as i32;
        let mut samples = self.backdrop_samples;
        unsafe {
            let dc = GetDC(None);
            if !dc.is_invalid() {
                for (sample, frac) in samples.iter_mut().zip(BACKDROP_SAMPLE_STOPS) {
                    let x = (dock_left + (dock_w as f32 * frac) as i32)
                        .clamp(self.screen.left, (self.screen.right - 1).max(self.screen.left));
                    let mut sum = [0u16; 3];
                    let mut count = 0;
                    // Read the composited glass inside the lower padding, below the indicator
                    // row and above the rim. Pixels above the Dock can belong to a different app.
                    for offset in [2.75, 3.5] {
                        let y = bottom - (offset * self.scale).round() as i32;
                        if self.native && self.editable && WindowFromPoint(POINT { x, y }) != self.surface.0 {
                            continue;
                        }
                        let pixel = GetPixel(dc, x, y).0;
                        if pixel != 0xFFFF_FFFF {
                            let [r, g, b, _] = pixel.to_le_bytes();
                            sum[0] += u16::from(r);
                            sum[1] += u16::from(g);
                            sum[2] += u16::from(b);
                            count += 1;
                        }
                    }
                    if count != 0 {
                        *sample = sum.map(|channel| (channel / count) as u8);
                    }
                }
                let _ = ReleaseDC(None, dc);
            }
        }
        let strip_left = self.strip_left() - self.position.left;
        let strip_center = (strip_left / self.layout.width + 1.) * 0.5;
        let surface_luma = dock_luma_at(&samples, strip_center);
        let next = surface_luma >= if self.surface_light { 126. } else { 142. };
        let changed = self.surface_light != next || self.backdrop_samples != samples;
        self.surface_light = next;
        self.backdrop_samples = samples;
        changed
    }

    fn animated_origin(&self) -> POINT {
        POINT {
            x: self.position.origin.x,
            y: self.position.origin.y + self.entrance_offset + self.auto_hide_offset.round() as i32,
        }
    }

    fn animate_seasonal_overlay(&mut self, now: Instant, media: &Media) {
        if self.window_mode != WindowMode::Windowed {
            return;
        }
        let season = self.settings.preferences.dock_season();
        if season == Season::Off
            || self.entrance_offset > 0
            || self.auto_hide_offset >= 2. * self.scale
        {
            self.seasonal_overlay = None;
            return;
        }
        let music_playing = self.has_music && self.music_playing(media);
        if now < self.next_seasonal_frame && music_playing == self.seasonal_music_playing {
            return;
        }
        self.seasonal_music_playing = music_playing;
        self.next_seasonal_frame = now + seasonal::FRAME_INTERVAL;
        let origin = self.animated_origin();
        let dock_left = (self.position.left * self.scale).round();
        let left = origin.x + dock_left as i32;
        let bottom = origin.y + (self.position.top * self.scale).round() as i32;
        let width = (self.layout.width * self.scale).round() as i32;
        let height = (f64::from(seasonal::BAND_HEIGHT) * self.scale).round() as i32;
        let bounds = RECT {
            left,
            top: bottom - height,
            right: left + width,
            bottom,
        };
        let spectrum = music_playing.then(|| {
            let (x, width) = self.wave_span();
            // Include subpixel differences between full and partial spectrum repaints.
            SpectrumArea {
                left: ((x * self.scale).floor() - dock_left) as f32 - 1.,
                top: (height as f64 - (MUSIC_WAVE_HEIGHT * self.scale).ceil()) as f32 - 1.,
                right: (((x + width) * self.scale).ceil() - dock_left) as f32 + 1.,
            }
        });
        let surface = self.surface.0;
        let scale = self.scale as f32;
        let result = match &mut self.seasonal_overlay {
            Some(overlay) => overlay.paint(surface, bounds, scale, season, spectrum),
            None => SeasonalOverlay::new(self.instance, (width, height)).and_then(|mut overlay| {
                overlay.paint(surface, bounds, scale, season, spectrum)?;
                self.seasonal_overlay = Some(overlay);
                Ok(())
            }),
        };
        if result.is_err() {
            self.seasonal_overlay = None;
            self.next_seasonal_frame = now + Duration::from_secs(1);
        }
    }

    fn set_window_mode(&mut self, mode: WindowMode) {
        let previous = std::mem::replace(&mut self.window_mode, mode);
        if previous == mode {
            return;
        }
        self.next_seasonal_frame = Instant::now();
        if mode != WindowMode::Windowed {
            self.seasonal_overlay = None;
            self.clear_wave();
        }
        // Deployment checks distinguish deliberate foreground suppression from a failed start.
        let property = w!("Pudding.HiddenForForegroundApp");
        unsafe {
            if mode == WindowMode::Fullscreen {
                let value = windows::Win32::Foundation::HANDLE(1usize as *mut _);
                let _ = SetPropW(self.surface.0, property, Some(value));
            } else if previous == WindowMode::Fullscreen {
                let _ = RemovePropW(self.surface.0, property);
            }
        }
    }

    fn foreground_obscures(&self) -> (WindowMode, bool) {
        let clear = (WindowMode::Windowed, false);
        let fg = unsafe { GetForegroundWindow() };
        if fg.0.is_null() || unsafe { IsIconic(fg).as_bool() } {
            return clear;
        }
        let pid = shell::window_owner(fg);
        if pid == 0
            || (pid == std::process::id() && self.main_window.as_ref().is_none_or(|w| w.hwnd() != fg))
        {
            return clear;
        }
        let ex_style = unsafe { GetWindowLongPtrW(fg, GWL_EXSTYLE) } as u32;
        if ex_style & WS_EX_NOACTIVATE.0 != 0 {
            return clear;
        }
        if shell::is_desktop_surface(fg) {
            return clear;
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(fg, &mut rect) }.is_err() {
            return clear;
        }
        let covers_screen = rect.left <= self.screen.left
            && rect.top <= self.screen.top
            && rect.right >= self.screen.right
            && rect.bottom >= self.screen.bottom;
        let center = POINT {
            x: self.screen.left + (self.screen.right - self.screen.left) / 2,
            y: self.screen.top + (self.screen.bottom - self.screen.top) / 2,
        };
        let maximized_here = unsafe {
            IsZoomed(fg).as_bool()
                && MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST)
                    == MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST)
        };
        let style = unsafe { GetWindowLongPtrW(fg, GWL_STYLE) } as u32;
        let mode = WindowMode::classify(covers_screen, maximized_here, style);
        if mode == WindowMode::Windowed
            && ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) != 0
        {
            return clear;
        }
        let dock_left =
            self.position.origin.x + (self.position.left * self.scale).round() as i32;
        let dock_right = dock_left + (self.layout.width * self.scale).round() as i32;
        let dock_top = self.position.origin.y + (self.position.top * self.scale).round() as i32;
        let dock_bottom =
            self.position.origin.y + (BACKDROP_BOTTOM * self.scale).round() as i32;
        let overlapping = rect.right > dock_left
            && rect.left < dock_right
            && rect.bottom > dock_top
            && rect.top < dock_bottom;
        (mode, overlapping)
    }

    fn window_obstruction(&mut self, now: Instant) -> (WindowMode, bool) {
        let (foreground, overlapping) = self.foreground_obscures();
        if foreground != WindowMode::Windowed {
            // Check the other windows immediately when this window loses focus.
            self.maximized_scan = None;
            return (foreground, overlapping);
        }
        let maximized = match self.maximized_scan {
            Some((next_check, found)) if now < next_check => found,
            _ => {
                let found = shell::has_maximized_window();
                self.maximized_scan = Some((now + Duration::from_millis(250), found));
                found
            }
        };
        let mode = if maximized { WindowMode::Maximized } else { WindowMode::Windowed };
        (mode, overlapping)
    }

    fn update_auto_hide(&mut self, now: Instant, elapsed: f64) -> Result<bool> {
        let hide_distance =
            (self.layout.height + self.settings.appearance.controls.bottom_gap + 6.) * self.scale;
        let (mode, overlapping) = self.window_obstruction(now);
        let previous = self.window_mode;
        self.set_window_mode(mode);
        if mode == WindowMode::Fullscreen {
            if previous != mode {
                self.dismiss_all_popups();
                self.closing_overlays.clear();
                self.preview.hide();
                self.hide_caption();
                self.hovered = None;
                self.control_hover = None;
                self.pressed = None;
                self.context_press = None;
                if self.drag.take().is_some() {
                    let _ = unsafe { ReleaseCapture() };
                }
                unsafe {
                    let _ = ShowWindow(self.surface.0, SW_HIDE);
                    let _ = ShowWindow(self.backdrop.0, SW_HIDE);
                }
            }
            return Ok(false);
        }
        let should_hide = self.settings.preferences.auto_hide_dock
            || (self.settings.preferences.smart_hide_dock && overlapping);
        let target = if !should_hide {
            self.auto_hide_revealed = true;
            0.
        } else {
            let mut cursor = POINT::default();
            let _ = unsafe { GetCursorPos(&mut cursor) };
            let near_bottom = cursor.y >= self.screen.bottom - 4
                && (self.screen.left..self.screen.right).contains(&cursor.x);
            let over_dock = self.auto_hide_revealed && {
                let (x, y) = self.position.point(cursor, self.scale);
                (-16. ..self.layout.width + 16.).contains(&x)
                    && (-18. ..self.layout.height + self.settings.appearance.controls.bottom_gap + 12.)
                        .contains(&y)
            };
            let keep_open = near_bottom
                || over_dock
                || self.popup_open()
                || self.drag.is_some()
                || self.visible_launch_bounce();
            self.auto_hide_revealed = keep_open;
            if keep_open { 0. } else { hide_distance }
        };
        if previous == WindowMode::Fullscreen {
            self.auto_hide_offset = target;
            self.place(false)?;
            return Ok(true);
        }
        if (self.auto_hide_offset - target).abs() < 0.5 {
            if self.auto_hide_offset != target {
                self.auto_hide_offset = target;
                self.place_motion()?;
                return Ok(true);
            }
            // A full repaint also clears any spectrum pixels left above the Dock.
            return Ok(previous != mode);
        }
        let rate = if target < self.auto_hide_offset { 18. } else { 12. };
        let alpha = 1. - (-rate * elapsed).exp();
        self.auto_hide_offset += (target - self.auto_hide_offset) * alpha;
        self.place_motion()?;
        Ok(true)
    }

    fn sync_display(&mut self) -> Result<bool> {
        let (work, screen, scale) = if self.settings.preferences.follow_cursor_monitor {
            if self.popup_open() || self.drag.is_some() {
                return Ok(false);
            }
            let mut cursor = POINT::default();
            let _ = unsafe { GetCursorPos(&mut cursor) };
            monitor_info_at(cursor)
        } else {
            display_info()
        };
        if (scale - self.scale).abs() > 0.001
            || screen != self.screen
            || (self.appbar.is_none() && work != self.work)
        {
            self.reflow_on(work, screen, scale)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn start_entrance(&mut self) {
        if Self::animations_enabled() {
            self.entrance = Some(Instant::now());
            self.entrance_offset =
                ((self.settings.appearance.height() + 2.) * self.scale).round() as i32;
        }
    }

    fn animations_enabled() -> bool {
        let mut enabled = windows::core::BOOL(0);
        unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut enabled as *mut windows::core::BOOL).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok()
            && enabled.as_bool()
    }

    fn animate_entrance(&mut self, now: Instant) -> Result<bool> {
        let Some(start) = self.entrance else {
            return Ok(false);
        };
        let remaining = (1. - now.duration_since(start).as_secs_f64() / 0.28).clamp(0., 1.);
        if remaining == 0. {
            self.entrance = None;
            self.next_backdrop_sample = now;
        }
        let offset = ((self.layout.height + 2.) * self.scale * remaining.powi(3)).round() as i32;
        if offset == self.entrance_offset {
            return Ok(false);
        }
        self.entrance_offset = offset;
        self.place(false)?;
        Ok(true)
    }

    fn partition_overflow(&mut self, work_width: f64, system_width: f64) {
        let max_tiles =
            Layout::max_visible_slots(&self.settings.appearance, work_width, system_width)
                .saturating_sub(1);
        self.tiles.clear();
        self.tiles.extend(self.all_tiles.iter().filter(|tile| !tile.app.in_tray).cloned());
        if self.tiles.len() <= max_tiles || self.tiles.len() <= 3 {
            self.overflow_tiles.clear();
            return;
        }
        let first = self.tiles[0].clone();
        let last = self.tiles[self.tiles.len() - 1].clone();
        let middle = &self.tiles[1..self.tiles.len() - 1];
        let keep_mid = max_tiles.saturating_sub(3);
        let mut visible = Vec::with_capacity(keep_mid + 3);
        let mut hidden = Vec::new();
        visible.push(first);
        let mut kept_indices: Vec<usize> = (0..middle.len().min(keep_mid)).collect();
        if keep_mid > 0 {
            for (idx, tile) in middle.iter().enumerate().skip(keep_mid) {
                let urgent = tile.indicator == Indicator::Active
                    || self.wechat_badge.unread_for(tile) == Some(true)
                    || tile
                        .windows
                        .iter()
                        .any(|w| self.flashing.contains(&(w.handle.0 as usize)));
                if urgent
                    && let Some(pos) = kept_indices.iter().rposition(|&k| {
                        middle[k].indicator != Indicator::Active
                            && self.wechat_badge.unread_for(&middle[k]) != Some(true)
                            && !middle[k]
                                .windows
                                .iter()
                                .any(|w| self.flashing.contains(&(w.handle.0 as usize)))
                    })
                {
                    kept_indices[pos] = idx;
                }
            }
        }
        for (idx, tile) in middle.iter().enumerate() {
            if kept_indices.contains(&idx) {
                visible.push(tile.clone());
            } else {
                hidden.push(tile.clone());
            }
        }
        let has_running = hidden.iter().any(|t| !t.windows.is_empty());
        let overflow_tile = Tile {
            app: App::new(
                shell::OVERFLOW_ID,
                &format!("更多应用 (+{})", hidden.len()),
                "",
            ),
            windows: Vec::new(),
            indicator: if has_running {
                Indicator::Open
            } else {
                Indicator::Closed
            },
        };
        visible.push(overflow_tile);
        visible.push(last);
        self.tiles = visible;
        self.overflow_tiles = hidden;
    }

    fn refresh_icons(&mut self) {
        let ids: std::collections::HashSet<_> = self
            .all_tiles
            .iter()
            .map(|tile| tile.app.id.as_str())
            .collect();
        self.icons.retain(|id, _| ids.contains(id.as_str()));
        for tile in &self.all_tiles {
            if tile.app.id == shell::SETTINGS_ID || tile.app.id == shell::OVERFLOW_ID {
                continue;
            }
            let source = if tile.app.id == shell::RECYCLE_ID {
                shell::recycle_count().to_string()
            } else {
                format!(
                    "{}:{}",
                    tile.app.launch_item,
                    tile.windows.first().map_or(0, |window| window.owner)
                )
            };
            if self
                .icons
                .get(&tile.app.id)
                .is_none_or(|entry| entry.source != source || entry.icon.0.is_invalid())
            {
                let icon = shell::icon(tile);
                let (bitmap, plate) = self
                    .visuals
                    .drawing
                    .bitmap_from_icon_classified(icon.0)
                    .map(|(bmp, plate)| (Some(bmp), plate))
                    .unwrap_or((None, crate::graphics::IconPlate::Light));
                self.icons.insert(
                    tile.app.id.clone(),
                    TileIcon {
                        source,
                        icon,
                        bitmap,
                        plate,
                    },
                );
            }
        }
    }

    fn queue_window_scan(&mut self) {
        if self.window_scan.is_some() {
            return;
        }
        let pins = self.settings.pins.clone();
        let wallpaper = self.settings.preferences.show_wallpaper_engine;
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        self.window_scan = Some(receive);
        std::thread::spawn(move || {
            use windows::Win32::System::WinRT::{
                RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
            };
            if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
                let started = Instant::now();
                let tiles = shell::tiles(&pins, wallpaper);
                let status = Status::read(unsafe { GetLocalTime() });
                unsafe { RoUninitialize() };
                let _ = send.send(WindowScan {
                    started,
                    pins,
                    wallpaper,
                    tiles,
                    status,
                });
            }
        });
    }

    fn poll_window_scan(&mut self, media: &Media) -> Result<bool> {
        let Some(receiver) = &self.window_scan else {
            return Ok(false);
        };
        let scan = receiver.try_recv();
        if matches!(scan, Err(TryRecvError::Empty)) {
            return Ok(false);
        }
        self.window_scan = None;
        let Ok(scan) = scan else { return Ok(false) };
        let now = Instant::now();
        for bounce in self.launch_bounces.values_mut() {
            bounce.observe(scan.started, &scan.tiles, now);
        }
        if self.drag.is_some() || self.menu.is_some() {
            return Ok(false);
        }
        self.refresh(media, Some(scan))
    }

    fn refresh(&mut self, media: &Media, scan: Option<WindowScan>) -> Result<bool> {
        let lighting_enabled = self.settings.preferences.lighting_enabled;
        let settings_changed = self.settings.refresh();
        if lighting_enabled != self.settings.preferences.lighting_enabled {
            self.lighting_preference_changed();
            self.sync_main();
        }
        let (mut tiles, status) = if let Some(scan) = scan {
            if scan.pins != self.settings.pins
                || scan.wallpaper != self.settings.preferences.show_wallpaper_engine
            {
                self.queue_window_scan();
                return Ok(false);
            }
            (scan.tiles, scan.status)
        } else {
            self.window_scan = None;
            (
                shell::tiles(
                    &self.settings.pins,
                    self.settings.preferences.show_wallpaper_engine,
                ),
                Status::read(unsafe { GetLocalTime() }),
            )
        };
        if let Some(window) = &self.main_window
            && let Some(tile) = tiles.first_mut()
        {
            let hwnd = window.hwnd();
            tile.indicator = unsafe {
                if IsIconic(hwnd).as_bool() {
                    Indicator::Minimized
                } else if GetForegroundWindow() == hwnd {
                    Indicator::Active
                } else {
                    Indicator::Open
                }
            };
        }
        let start = 1 + self
            .settings
            .pins
            .iter()
            .filter(|pin| !pin.background)
            .count();
        let end = tiles[start..]
            .iter()
            .position(|tile| tile.app.background || tile.app.id == shell::RECYCLE_ID)
            .map_or(tiles.len(), |offset| start + offset);
        self.running_order
            .retain(|id, _| tiles[start..end].iter().any(|tile| &tile.app.id == id));
        tiles[start..end].sort_by_key(|tile| {
            self.running_order
                .get(&tile.app.id)
                .copied()
                .unwrap_or(usize::MAX)
        });
        let structure_changed = !tiles
            .iter()
            .map(|tile| (&tile.app.id, tile.app.in_tray))
            .eq(self.all_tiles.iter().map(|tile| (&tile.app.id, tile.app.in_tray)));
        let tiles_changed = tiles != self.all_tiles;
        let preview_app = self.preview_slot.and_then(|index| {
            self.tiles.get(index - 1).map(|tile| (index, tile.app.id.clone()))
        });
        let preview_windows_changed = self.media_preview.is_none()
            && self.preview_slot.is_some_and(|index| {
                self.tiles.get(index - 1).is_some_and(|old| {
                    tiles
                        .iter()
                        .find(|tile| tile.app.id == old.app.id)
                        .is_none_or(|new| {
                            old.windows.len() != new.windows.len()
                                || old.windows.iter().any(|window| {
                                    !new.windows.iter().any(|new| {
                                        new.handle == window.handle && new.owner == window.owner
                                    })
                                })
                        })
                })
            });
        if structure_changed {
            self.preview.hide();
            self.hovered = None;
            self.preview_suppressed_slot = None;
            self.reload_tray |= self.tray_popup.is_some();
        }
        if tiles_changed {
            self.all_tiles = tiles;
        }
        let notices_changed = self.observe_notice_focus(unsafe { GetForegroundWindow() });
        let has_music = media.player.is_some();
        let music_changed = self.has_music != has_music;
        self.has_music = has_music;
        let light = light_theme(self.settings.preferences.theme);
        let theme_changed = self.light != light;
        self.light = light;
        if theme_changed {
            self.sample_backdrop();
        }
        let status_changed = self.status != status;
        self.status = status;
        let layout_changed = structure_changed || settings_changed || music_changed || theme_changed;
        if layout_changed || preview_windows_changed {
            self.dismiss_preview();
        }
        self.refresh_icons();
        if layout_changed {
            self.reflow()?;
        } else if tiles_changed {
            let system = strip_width(self.settings.preferences.show_notification_bell, has_music);
            self.partition_overflow((self.work.right - self.work.left) as f64 / self.scale, system);
        }
        if preview_app.is_some_and(|(index, id)| {
            self.tiles.get(index - 1).is_none_or(|tile| tile.app.id != id)
        }) {
            self.dismiss_preview();
            self.hovered = None;
        }
        Ok(layout_changed
            || tiles_changed
            || status_changed
            || preview_windows_changed
            || notices_changed)
    }

    fn pointer(&self, point: POINT) -> (Option<usize>, f64) {
        let (x, y) = self.position.point(point, self.scale);
        let hit = |slots: &[IconPlacement]| {
            slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| {
                    let p = slot.hit_padding;
                    x >= slot.left - p
                        && x < slot.left + slot.size + p
                        && y >= slot.top - p
                        && y < slot.top + slot.size + p
                })
                .min_by(|(_, a), (_, b)| {
                    let distance = |slot: &IconPlacement| (x - (slot.left + slot.size / 2.)).abs();
                    distance(a).total_cmp(&distance(b))
                })
                .map(|(index, _)| index)
        };
        let slot = hit(&self.slots).or_else(|| hit(&self.resting_slots));
        let over_row = (0. ..self.layout.row_width
            - self.settings.appearance.horizontal_padding.min(4.))
            .contains(&x)
            && (0. ..self.layout.height).contains(&y);
        (
            slot,
            if over_row || slot.is_some() {
                x
            } else {
                f64::INFINITY
            },
        )
    }

    fn hover(&mut self, now: Instant, elapsed: f64, media: &Media) -> bool {
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            return false;
        }
        // A native taskbar flyout can cover a Dock slot. Only react to the actual hit surface.
        let receives_hover = !self.native || self.taskbar_guard.is_some()
            || unsafe { WindowFromPoint(cursor) } == self.surface.0;
        let (slot, pointer) = if receives_hover { self.pointer(cursor) } else { (None, f64::INFINITY) };
        if self.preview_suppressed_slot != slot {
            self.preview_suppressed_slot = None;
        }
        let mut changed = slot != self.hovered.map(|(i, _)| i);
        if changed {
            self.hovered = slot.map(|index| (index, now));
        }
        let control = if receives_hover { self.control_at(cursor) } else { None };
        changed |= self.control_hover != control;
        self.control_hover = control;
        let over_preview = if let Some(panel) = &mut self.notice_preview {
            panel.hover(cursor, now).unwrap_or(false)
        } else if let Some((_, panel)) = &mut self.media_preview {
            panel.hover(cursor).unwrap_or(false)
        } else if self.preview.is_open() {
            let _ = self.preview.feedback(cursor, false);
            self.preview.contains(cursor)
        } else {
            false
        };
        let open = self.preview_open();
        let candidate = self.hovered.filter(|(index, _)| {
            *index > 0
                && self.preview_suppressed_slot != Some(*index)
                && self.can_preview(*index, media)
        });
        if over_preview {
            self.preview_leave = None;
        } else if let Some((index, since)) = candidate {
            self.preview_leave = None;
            let delay = if open { 110 } else { 240 };
            let has_notice = self.tile_attention(&self.tiles[index - 1]).is_some();
            if (self.preview_slot != Some(index) || self.notice_preview.is_some() != has_notice)
                && now.duration_since(since) >= Duration::from_millis(delay)
            {
                self.open_hover_preview(index, media);
                if !self.preview_open() {
                    self.preview_suppressed_slot = Some(index);
                }
                changed = true;
            }
        } else if open && slot.is_some() && self.preview_slot == slot {
            self.preview_leave = None;
        } else if open
            && now.duration_since(*self.preview_leave.get_or_insert(now))
                >= Duration::from_millis(300)
        {
            self.dismiss_preview();
            changed = true;
        }
        if !self.preview_open() || candidate.is_some_and(|(index, _)| self.preview_slot != Some(index))
        {
            for (index, state) in self.hover.iter_mut().enumerate() {
                changed |= state.advance(self.layout.target(index, pointer), elapsed);
            }
        }
        if changed {
            self.layout.arrange(&self.hover, &mut self.slots);
        }
        changed
    }

    fn settle_popup_hover(&mut self, elapsed: f64) -> bool {
        let target_x = self
            .menu
            .as_ref()
            .and_then(|_| self.menu_slot)
            .and_then(|slot| self.resting_slots.get(slot))
            .map_or(f64::INFINITY, |slot| slot.left + slot.size / 2.);
        let mut changed = if target_x.is_finite() {
            false
        } else {
            self.hovered.take().is_some()
        };
        for (index, state) in self.hover.iter_mut().enumerate() {
            changed |= state.advance(self.layout.target(index, target_x), elapsed);
        }
        if changed {
            self.layout.arrange(&self.hover, &mut self.slots);
        }
        changed
    }

    fn preview_open(&self) -> bool {
        self.notice_preview.is_some() || self.media_preview.is_some() || self.preview.is_open()
    }

    fn dismiss_preview(&mut self) {
        self.notice_preview = None;
        self.preview.begin_hide();
        self.park_media_preview();
        self.preview_slot = None;
        self.preview_leave = None;
    }

    fn park_media_preview(&mut self) {
        if let Some((_, mut panel)) = self.media_preview.take() {
            panel.hide();
            self.cached_media_preview = Some(panel);
        }
    }

    fn can_preview_media(&self, index: usize, media: &Media) -> bool {
        media.player.as_ref().is_some_and(|player| {
            self.tiles.get(index - 1).is_some_and(|tile| {
                tile.windows.len() < 2 && player.matches_tile(tile)
            })
        })
    }

    fn settings_preview_window(&self) -> Option<HWND> {
        let window = self.main_window.as_ref()?.hwnd();
        unsafe { IsWindowVisible(window).as_bool() }.then_some(window)
    }

    fn can_preview(&self, index: usize, media: &Media) -> bool {
        self.tiles.get(index - 1).is_some_and(|tile| {
            if tile.app.id == shell::SETTINGS_ID {
                self.settings_preview_window().is_some()
            } else {
                !tile.windows.is_empty()
                    || self.can_preview_media(index, media)
                    || self.tile_attention(tile).is_some()
            }
        })
    }

    fn tile_attention(&self, tile: &Tile) -> Option<notice_preview::Attention<'_>> {
        notice_preview::attention(
            tile,
            &self.notice_snapshot,
            &self.seen_notices,
            &self.wechat_badge,
            &self.flashing,
        )
    }

    fn media_preview_content<'a>(
        &'a self,
        index: usize,
        caption: &'a str,
        media: &Media,
    ) -> media_preview::Content<'a> {
        let tile = &self.tiles[index - 1];
        let track = self.music_track.as_ref();
        media_preview::Content {
            title: track
                .map(|track| track.title.as_str())
                .filter(|title| !title.is_empty())
                .or_else(|| (!caption.is_empty()).then_some(caption))
                .unwrap_or(&tile.app.name),
            artist: track.map_or("", |track| track.artist.as_str()),
            cover: track.map(|track| &track.cover),
            playing: self.music_playing(media),
            icon: self.icons.get(&tile.app.id).map(|icon| icon.icon.0),
        }
    }

    fn preview_anchor(&self, index: usize) -> POINT {
        let mut anchor = self.tile_anchor(index);
        anchor.x += (self.slots[index].size * self.scale / 2.).round() as i32;
        anchor
    }

    fn open_hover_preview(&mut self, index: usize, media: &Media) {
        self.notice_preview = None;
        let tile = &self.tiles[index - 1];
        if let Some(unread) = self.tile_attention(tile) {
            let mut anchor = self.preview_anchor(index);
            anchor.y -= (crate::popup::POPUP_GAP * self.scale).round() as i32;
            let icon = self.icons.get(&tile.app.id).map(|entry| entry.icon.0);
            if let Ok(panel) =
                NoticePreview::show(anchor, self.work, self.scale, self.light, tile, icon, unread)
            {
                self.hide_caption();
                self.preview.hide();
                self.park_media_preview();
                self.close_preview = None;
                self.preview_slot = Some(index);
                self.notice_preview = Some(panel);
                return;
            }
        }
        if self.can_preview_media(index, media) {
            self.park_media_preview();
            let cached = self.cached_media_preview.take();
            let mut anchor = self.preview_anchor(index);
            anchor.y -= (crate::popup::POPUP_GAP * self.scale).round() as i32;
            let caption = String::from_utf16_lossy(&media.title);
            let content = self.media_preview_content(index, &caption, media);
            if let Ok(panel) =
                MediaPreview::show(anchor, self.work, self.scale, self.light, &content, cached)
            {
                self.hide_caption();
                self.preview.hide();
                self.close_preview = None;
                self.preview_slot = Some(index);
                self.media_preview = Some((media.pid, panel));
                return;
            }
        }
        self.open_preview(index);
    }

    fn refresh_notice_preview(&mut self) {
        let Some(mut panel) = self.notice_preview.take() else {
            return;
        };
        if let Some(tile) = self
            .preview_slot
            .and_then(|index| self.tiles.get(index - 1))
            && tile.app.id == panel.app_id
            && let Some(unread) = self.tile_attention(tile)
            && panel.update(unread).is_ok()
        {
            self.notice_preview = Some(panel);
        } else {
            self.dismiss_preview();
        }
    }

    fn act_on_notice(&mut self, action: NoticeAction) {
        let slot = self.preview_slot;
        let app_id = self.notice_preview.as_ref().map(|panel| panel.app_id.clone());
        self.dismiss_preview();
        self.preview_suppressed_slot = slot;
        if action == NoticeAction::Open
            && let Some(tile) = slot.and_then(|index| self.tiles.get(index - 1))
            && app_id.as_deref() == Some(&tile.app.id)
        {
            if !shell::activate_running(tile, false)
                && !self.launch_app(tile.app.clone(), false)
            {
                self.tip("无法打开应用");
            }
        }
    }

    fn refresh_media_preview(&mut self, media: &Media) {
        let Some((pid, mut panel)) = self.media_preview.take() else {
            return;
        };
        if pid == media.pid
            && let Some(index) = self.preview_slot
            && self.can_preview_media(index, media)
        {
            let caption = String::from_utf16_lossy(&media.title);
            let content = self.media_preview_content(index, &caption, media);
            if panel.update(self.light, &content).is_ok() {
                self.media_preview = Some((pid, panel));
                return;
            }
        }
        self.dismiss_preview();
    }

    fn open_preview(&mut self, index: usize) {
        self.notice_preview = None;
        self.hide_caption();
        self.park_media_preview();
        self.close_preview = None;
        let tile = &self.tiles[index - 1];
        let windows: Vec<_> = if tile.app.id == shell::SETTINGS_ID {
            self.settings_preview_window().into_iter().collect()
        } else {
            tile.windows
                .iter()
                .filter(|window| window.visible())
                .map(|window| window.handle)
                .collect()
        };
        let icon = self.icons.get(&tile.app.id).map(|entry| entry.icon.0);
        self.preview.set_light(self.light);
        let anchor = self.preview_anchor(index);
        self.preview_slot = (self
            .preview
            .show_app_in(&windows, anchor, self.work, self.scale, icon, &tile.app.name)
            > 0)
        .then_some(index);
    }

    fn click(&mut self, hwnd: HWND, screen_point: POINT, media: &Media) -> Result<()> {
        if self.entrance.is_some() {
            return Ok(());
        }
        if hwnd == self.preview.window.0 {
            if let Some(action) = self.preview.click_at(screen_point)? {
                match action {
                    desktop::PreviewClick::Close(target) => {
                        let _ = unsafe {
                            PostMessageW(
                                Some(target),
                                WM_CLOSE,
                                windows::Win32::Foundation::WPARAM(0),
                                windows::Win32::Foundation::LPARAM(0),
                            )
                        };
                        self.queue_window_scan();
                    }
                    desktop::PreviewClick::Activate(target) => {
                        if let Some(close) = self.close_preview.take() {
                            if let Some(window) = close.iter().find(|window| window.handle == target) {
                                let _ = shell_actions::close(window);
                            }
                        } else {
                            desktop::activate(target);
                        }
                    }
                }
                self.dismiss_preview();
                self.hovered = None;
            }
        } else if hwnd == self.surface.0 {
            let slot = self.pointer(screen_point).0;
            match slot {
                Some(0) => self.toggle_start(),
                Some(index) if self.tiles[index - 1].app.id.starts_with(crate::tray_overflow::PIN_PREFIX) => {
                    if !self.launch_app(self.tiles[index - 1].app.clone(), false) {
                        self.tip("托盘应用当前不可用");
                    }
                }
                Some(index)
                    if self.tiles[index - 1].windows.iter().filter(|w| w.visible()).nth(1).is_some()
                        && shell::chat_tray_labels(&self.tiles[index - 1].app).is_none()
                        && self.tiles[index - 1].indicator != Indicator::Active =>
                {
                    self.open_preview(index)
                }
                Some(index) if self.tiles[index - 1].app.id == shell::SETTINGS_ID => {
                    let _ = self.open_main(Feature::Dock);
                }
                Some(index) if self.tiles[index - 1].app.id == shell::OVERFLOW_ID => {
                    let _ = self.open_context(Some(index), screen_point, false);
                }
                Some(index) => {
                    self.dismiss_preview();
                    self.preview_suppressed_slot = Some(index);
                    let tile = &self.tiles[index - 1];
                    if !shell::activate_running(tile, true)
                        && !self
                            .launch_app(tile.app.clone(), false)
                    {
                        self.tip("无法打开应用");
                    }
                }
                None => self.click_music(screen_point, media),
            }
        }
        Ok(())
    }

    fn launch_app(&mut self, app: App, new_window: bool) -> bool {
        let tile = self.all_tiles.iter().find(|tile| tile.app.id == app.id);
        let known_running = tile.is_some_and(|t| t.indicator != Indicator::Closed);
        let track = tile.is_some_and(|tile| {
            tile.indicator == Indicator::Closed
                && !tile.windows.iter().any(|window| window.valid())
                && !matches!(
                    app.id.as_str(),
                    shell::SETTINGS_ID | shell::RECYCLE_ID | shell::OVERFLOW_ID
                )
                && !std::path::Path::new(&app.launch_item)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("url"))
        });
        let requested_at = Instant::now();
        if let Some(bounce) = self.launch_bounces.get_mut(&app.id) {
            if track && bounce.landing.is_none() {
                return true;
            }
            if !track {
                bounce.finish(requested_at, false);
            }
        }
        let cold_started_at = track.then(|| Arc::new(OnceLock::new()));
        let cold_signal = cold_started_at.clone();
        let previous_foreground = unsafe { GetForegroundWindow() };
        let launching = app.clone();
        if !self
            .launches
            .submit_app(format!("app:{}", app.id), move || {
                let running = known_running || shell::app_is_running(&launching);
                if let Some(signal) = cold_signal && !running {
                    let _ = signal.set(Instant::now());
                }
                let reopen = running && (!new_window || shell::chat_tray_labels(&launching).is_some());
                shell::open_app(&launching, reopen).ok()
            })
        {
            return false;
        }
        if let Some(cold_started_at) = cold_started_at {
            let previous_windows = self
                .all_tiles
                .iter()
                .flat_map(|tile| &tile.windows)
                .map(|window| (window.handle.0 as usize, window.owner))
                .collect();
            self.launch_bounces.insert(
                app.id.clone(),
                LaunchBounce {
                    watch_background_process: app.background,
                    app,
                    previous_windows,
                    previous_foreground,
                    receipt: None,
                    requested_at,
                    cold_started_at,
                    landing: None,
                    animated: Self::animations_enabled(),
                },
            );
        }
        true
    }

    fn waiting_for_launch_window(&self) -> bool {
        self.launch_bounces
            .values()
            .any(|bounce| bounce.cold_started_at.get().is_some() && bounce.landing.is_none())
    }

    fn visible_launch_bounce(&self) -> bool {
        !self.launch_bounces.is_empty()
            && self.tiles.iter().any(|tile| {
                self.launch_bounces
                    .get(&tile.app.id)
                    .is_some_and(|bounce| bounce.animated && bounce.cold_started_at.get().is_some())
            })
    }

    fn tick_launch_bounces(&mut self, now: Instant) -> bool {
        let repaint = self.visible_launch_bounce();
        self.launch_bounces.retain(|id, bounce| {
            if now.saturating_duration_since(bounce.requested_at) >= LaunchBounce::TIMEOUT {
                bounce.finish(now, false);
            }
            bounce
                .landing
                .as_ref()
                .is_none_or(|landing| now < landing.contact + landing.rebound)
                && self.all_tiles.iter().any(|tile| tile.app.id == *id)
        });
        repaint
    }

    fn poll_launch_results(&mut self, now: Instant) -> bool {
        let mut failed = false;
        for (key, result) in self.launches.take_results() {
            failed |= result.is_none();
            if let Some(bounce) = key
                .strip_prefix("app:")
                .and_then(|id| self.launch_bounces.get_mut(id))
            {
                if result.is_some() && bounce.cold_started_at.get().is_some() {
                    bounce.receipt = result;
                } else {
                    bounce.finish(now, false);
                }
            }
        }
        failed
    }

    fn begin_native_popup(&mut self) {
        self.hide_caption();
        if !self.native_popup_visible {
            self.native_popup_pending = Some(Instant::now() + Duration::from_millis(1500));
        }
        crate::start_placement::set_overhang(
            self.backdrop.0,
            (self.layout.menu_overhang() * self.scale).ceil() as i32,
        );
    }

    fn toggle_start(&mut self) {
        self.preview.hide();
        self.dismiss_preview();
        if std::mem::take(&mut self.start_mouse_down) && !shell::start_foreground() {
            return;
        }
        self.begin_native_popup();
        if self
            .taskbar_guard
            .as_ref()
            .is_some_and(taskbar::Guard::open_start)
        {
            return;
        }
        crate::start_placement::toggle_native();
    }

    fn open_main(&mut self, feature: Feature) -> Result<()> {
        let feature = if feature == Feature::Lighting && !self.settings.preferences.lighting_enabled {
            Feature::Home
        } else {
            feature
        };
        self.dismiss_all_popups();
        if let Some(window) = &mut self.main_window {
            window.navigate(feature);
            window.raise();
        } else {
            self.main_window = Some(AppWindow::open(
                self.instance,
                feature,
                self.work,
                self.scale as f32,
                self.light,
            )?);
        }
        Ok(())
    }

    fn main_action(&mut self, action: app_window::Action) -> Result<bool> {
        use app_window::Action;
        match action {
            Action::Close => {
                self.save_appearance()?;
                self.main_window = None;
            }
            Action::Exit => {
                self.save_appearance()?;
                unsafe { PostQuitMessage(0) };
            }
            Action::Dock => self.set_enabled(!self.enabled)?,
            Action::DesktopClock(config) => {
                let saved = self.settings.set_preference("DesktopClock", serde_json::json!(config)).is_ok();
                self.settings_message = (!saved).then_some(("未能保存桌面时钟设置。", true));
            }
            Action::LightingEnabled => {
                let next = !self.settings.preferences.lighting_enabled;
                if self.settings.set_preference("LightingEnabled", next.into()).is_ok() {
                    self.settings_message = None;
                    self.lighting_preference_changed();
                } else {
                    self.settings_message = Some(("未能保存米家灯光设置。", true));
                }
            }
            Action::Taskbar => {
                if self.enabled {
                    self.taskbar(self.taskbar_guard.is_none())?;
                }
            }
            Action::Bell => {
                let enabled = !self.settings.preferences.show_notification_bell;
                let result = self
                    .settings
                    .set_preference("ShowNotificationBell", enabled.into());
                let saved = result.is_ok();
                self.settings_error = result.err().map(|error| error.to_string());
                self.settings_message = (!saved).then_some(("未能保存通知图标设置。", true));
                self.reflow()?;
            }
            Action::Startup => {
                let next = !self.settings_startup;
                let saved = if self.fixture {
                    true
                } else {
                    app_runtime::startup(next)
                };
                if saved {
                    self.settings_startup = next;
                }
                self.settings_message = (!saved).then_some(("无法保存登录启动设置。", true));
            }
            Action::Theme(theme) => {
                let saved = self.settings.set_preference("Theme", theme.into()).is_ok();
                self.settings_message = (!saved).then_some(("未能保存主题设置。", true));
                self.light = light_theme(self.settings.preferences.theme);
                self.sample_backdrop();
                self.reflow()?;
            }
            Action::DockSeason(season) => {
                let saved = self
                    .settings
                    .set_preference("DockSeason", serde_json::json!(season))
                    .is_ok();
                self.settings_message = (!saved).then_some(("未能保存四季动效设置。", true));
                self.next_seasonal_frame = Instant::now();
            }
            Action::WaveStyle(style) => {
                let style = style.min(7);
                let saved = self
                    .settings
                    .set_preference("WaveStyle", style.into())
                    .is_ok();
                self.settings_message = (!saved).then_some(("未能保存频谱样式设置。", true));
            }
            Action::WaveColorFromCover => {
                let next = !self.settings.preferences.wave_color_from_cover;
                let saved = self
                    .settings
                    .set_preference("WaveColorFromCover", next.into())
                    .is_ok();
                self.settings_message = (!saved).then_some(("未能保存频谱取色设置。", true));
            }
            Action::Appearance(controls, commit) => {
                return self.adjust_appearance(controls, commit);
            }
            Action::Pins(pins) => {
                let saved = self.settings.save_pins(pins).is_ok();
                self.settings_message = Some(if saved {
                    ("已保存", false)
                } else {
                    ("无法保存固定应用，请重试。", true)
                });
            }
        }
        self.sync_main();
        Ok(true)
    }

    fn lighting_preference_changed(&mut self) {
        self.dismiss_quick();
        if !self.settings.preferences.lighting_enabled {
            crate::lighting::recipes::stop();
        }
    }

    fn sync_main(&mut self) {
        if let Some(window) = &mut self.main_window {
            let model = app_window::Model {
                settings: &self.settings,
                enabled: self.enabled,
                taskbar: self.taskbar_guard.is_some(),
                startup: self.settings_startup,
                light: self.light,
                saved: self.settings_message,
            };
            window.sync(&model);
        }
    }

    fn adjust_appearance(&mut self, controls: Controls, commit: bool) -> Result<bool> {
        let changed = self.settings.appearance.controls != controls;
        if changed {
            if self.editable {
                self.settings.pending_controls = Some(controls);
                self.settings_message = Some(("正在保存…", false));
            }
            if self.quick.as_ref().is_some_and(Panel::adjusting_appearance) {
                self.reservation_controls.get_or_insert(self.settings.appearance.controls);
            }
            self.settings.appearance.controls = controls;
            self.reflow()?;
            if let Some(window) = &mut self.main_window {
                window.invalidate();
            }
        }
        if commit {
            self.save_appearance()?;
        }
        Ok(changed)
    }

    fn save_appearance(&mut self) -> Result<()> {
        if let Some(controls) = self.settings.pending_controls.take() {
            let result = self.settings.set_controls(controls);
            let saved = result.is_ok();
            self.settings_error = result.err().map(|error| error.to_string());
            self.settings_message = Some(if saved {
                ("已保存", false)
            } else {
                ("无法保存外观设置，已恢复上次保存的值。", true)
            });
            if !saved {
                self.settings.refresh();
                self.reflow()?;
            }
            self.sync_main();
        }
        Ok(())
    }

    fn set_enabled(&mut self, enabled: bool) -> Result<()> {
        if self.enabled == enabled {
            return Ok(());
        }
        self.enabled = enabled;
        if enabled {
            self.maximized_scan = None;
            let (mode, _) = self.window_obstruction(Instant::now());
            self.set_window_mode(mode);
        }
        if !enabled {
            self.cancel_dock_drag();
            self.appbar = None;
            self.seasonal_overlay = None;
            self.entrance = None;
            self.entrance_offset = 0;
            if self.taskbar_guard.take().is_some() {
                self.work = display().0;
            }
            self.menu = None;
            self.submenu = None;
            self.quick = None;
            self.status_popup = None;
            self.tray_popup = None;
            self.closing_overlays.clear();
            self.preview.hide();
            self.dismiss_preview();
            if let Some(caption) = &mut self.caption {
                caption.hide();
            }
            self.media_controller = None;
            self.music_track = None;
            self.music_cover = None;
            self.music_accent = None;
            unsafe {
                let _ = ShowWindow(self.surface.0, SW_HIDE);
                let _ = ShowWindow(self.backdrop.0, SW_HIDE);
            }
        } else if self.native {
            self.start_entrance();
        }
        let saved = self
            .settings
            .set_preference("DockEnabled", enabled.into())
            .is_ok();
        let taskbar_saved = enabled
            || self
                .settings
                .set_preference("HideWindowsTaskbar", false.into())
                .is_ok();
        self.settings_message =
            (!(saved && taskbar_saved)).then_some(("无法保存 Dock 设置。", true));
        let _ = unsafe {
            SetTimer(
                Some(self.surface.0),
                1,
                if enabled { 16 } else { 100 },
                None,
            )
        };
        self.reflow()?;
        self.sync_main();
        Ok(())
    }

    fn taskbar(&mut self, hidden: bool) -> Result<bool> {
        let result = if hidden {
            if self.taskbar_guard.is_some() {
                true
            } else {
                match taskbar::Guard::hide() {
                    Ok(guard) => {
                        self.taskbar_guard = Some(guard);
                        true
                    }
                    Err(error) => {
                        self.taskbar_error = Some(error.message());
                        false
                    }
                }
            }
        } else if self.taskbar_guard.take().is_some() {
            true
        } else if self.native {
            true
        } else {
            taskbar::restore_any()
        };
        if result {
            let saved = !self.editable
                || self
                    .settings
                    .set_preference("HideWindowsTaskbar", hidden.into())
                    .is_ok();
            self.settings_message = (!saved).then_some(("无法保存任务栏设置。", true));
            self.work = display().0;
            self.reflow()?;
        } else {
            self.settings_message = Some(("未能切换 Windows 任务栏。", true));
        }
        self.sync_main();
        Ok(result)
    }

    fn dock_anchor(&self) -> POINT {
        POINT {
            x: self.position.origin.x
                + ((self.position.left + self.layout.width) * self.scale).round() as i32,
            y: self.position.origin.y
                + ((self.position.top - crate::popup::POPUP_GAP) * self.scale).round() as i32,
        }
    }

    fn tile_anchor(&self, index: usize) -> POINT {
        let slot = self.slots[index];
        POINT {
            x: self.position.origin.x
                + ((self.position.left + slot.left) * self.scale).round() as i32,
            y: self.position.origin.y
                + ((self.position.top + (slot.top - slot.hit_padding).min(0.)) * self.scale)
                    .round() as i32,
        }
    }

    fn menu_tile_anchor(&self, index: usize) -> POINT {
        let mut slot = self.slots[index];
        if let Some(resting) = self.resting_slots.get(index) {
            let center = resting.left + resting.size / 2.;
            let target_states: Vec<Hover> = (0..self.hover.len())
                .map(|i| Hover::at(self.layout.target(i, center)))
                .collect();
            let mut target_slots = Vec::with_capacity(self.slots.len());
            self.layout.arrange(&target_states, &mut target_slots);
            if let Some(target) = target_slots.get(index) {
                slot = *target;
            }
        }
        POINT {
            x: self.position.origin.x
                + ((self.position.left + slot.left) * self.scale).round() as i32,
            y: self.position.origin.y
                + ((self.position.top + (slot.top - slot.hit_padding).min(0.)) * self.scale)
                    .round() as i32,
        }
    }

    fn dismiss_quick(&mut self) {
        if let Some(mut panel) = self.quick.take() {
            panel.begin_close();
            self.closing_overlays.push(ClosingOverlay::Quick(panel));
        }
    }

    fn dismiss_status(&mut self) {
        if let Some(mut panel) = self.status_popup.take() {
            panel.begin_close();
            self.closing_overlays.push(ClosingOverlay::Status(panel));
        }
    }

    fn dismiss_tray(&mut self) {
        if let Some(mut panel) = self.tray_popup.take() {
            panel.begin_close();
            self.closing_overlays.push(ClosingOverlay::Tray(panel));
        }
    }

    fn finish_tray_press(&mut self, point: POINT, right: bool, shift: bool, media: &Media) -> Result<()> {
        use crate::tray_overflow::Action;
        let Some(panel) = self.tray_popup.as_mut() else { return Ok(()) };
        let Some(action) = panel.release(point, right) else { return Ok(()) };
        match action {
            Action::Pin(app, point) => {
                let Some((index, _)) = self.drop_slot(point, Section::Pinned) else {
                    return self.tray_popup.as_mut().unwrap().paint();
                };
                self.dismiss_tray();
                if pins::pin_tray(&mut self.settings, app, index).is_ok() {
                    self.refresh(media, None)?;
                    self.sync_main();
                } else {
                    self.tip("未能保存固定应用");
                }
            }
            Action::Stored(id) => {
                self.dismiss_tray();
                self.menu_action(MenuAction::OpenApp(id))?;
            }
            Action::LeftClick(target, cell) => {
                self.dismiss_tray();
                self.launches.submit(format!("tray:left:{}", target.name), move || target.click(point, cell));
            }
            Action::Context(entry) => {
                let (anchor, parent) = panel.menu_anchor(point);
                let panel_hwnd = panel.hwnd();
                if !shift && let Some(target) = entry.target.clone() {
                    let previous = self.tray_menu.take();
                    self.dismiss_menu();
                    if let Some(previous) = previous {
                        previous.cancel(panel_hwnd);
                    }
                    let menu_point = tray_overflow::icon_menu_point(entry.cell);
                    if self.open_native_tray_menu(
                        target,
                        menu_point,
                        entry.cell,
                        NativeMenuAnchor::Beside(parent),
                    ) {
                        return Ok(());
                    }
                }
                let work = monitor_info_at(point).0;
                let exit_image = entry.stored.as_ref().and_then(|id| {
                    self.all_tiles.iter().find(|tile| tile.app.id == *id)
                        .and_then(tray_overflow::stored_exit_image)
                }).or(entry.exit_image);
                let exiting = exit_image.as_ref().is_some_and(|image| self.exiting.contains_key(image));
                let open = if let Some(id) = &entry.stored {
                    Some(MenuAction::OpenApp(id.clone()))
                } else {
                    entry.target.map(|target| MenuAction::OpenTrayIcon(target, entry.cell))
                };
                let rows = menus::tray_app(&entry.name, entry.image.as_deref(), open, entry.stored, exit_image, exiting);
                if !rows.is_empty() {
                    self.open_tray_menu(rows, anchor, parent, work)?;
                }
            }
        }
        Ok(())
    }

    fn open_tray_menu(&mut self, rows: Vec<menus::Item>, anchor: POINT, parent: RECT, work: RECT) -> Result<()> {
        let previous = self.tray_menu.take();
        self.dismiss_menu();
        let mut menu = Menu::open(self.instance, rows, self.scale as f32,
            self.light, work, anchor, false, menus::Placement::Beside(parent))?;
        menu.paint(|_| None)?;
        if let Some(previous) = previous {
            previous.cancel(menu.hwnd());
        }
        self.menu = Some(menu);
        Ok(())
    }

    fn poll_tray_drag(&mut self, media: &Media) -> Result<bool> {
        let Some(panel) = self.tray_popup.as_mut().filter(|p| p.tracking_press()) else {
            return Ok(false);
        };
        if unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } < 0 {
            panel.cancel_press();
            panel.paint()?;
            return Ok(true);
        }
        let mut point = POINT::default();
        unsafe { GetCursorPos(&mut point)? };
        // Inside the popup, the queued mouse-up carries the actual release coordinates.
        // A later cursor sample can already be on a different row.
        if panel.contains(point) && unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } >= 0 {
            return Ok(false);
        }
        if unsafe { GetCapture() } != panel.hwnd() && !panel.contains(point) {
            panel.cancel_press();
            panel.paint()?;
            return Ok(true);
        }
        if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } < 0 {
            return panel.hover(point);
        }
        // A no-activate popup can stop receiving mouse messages outside the Dock.
        self.finish_tray_press(point, false, false, media)?;
        Ok(true)
    }

    fn dismiss_menu(&mut self) {
        self.menu_slot = None;
        self.submenu_close_at = None;
        if let Some(mut menu) = self.submenu.take() {
            menu.begin_close();
            self.closing_overlays.push(ClosingOverlay::Menu(menu));
        }
        if let Some(mut menu) = self.menu.take() {
            menu.begin_close();
            self.closing_overlays.push(ClosingOverlay::Menu(menu));
        }
    }

    fn dismiss_all_popups(&mut self) {
        self.dismiss_native_tray_menu();
        self.dismiss_quick();
        self.dismiss_status();
        self.dismiss_tray();
        self.dismiss_menu();
        self.dismiss_preview();
    }

    fn dismiss_native_tray_menu(&mut self) -> bool {
        let Some(menu) = self.tray_menu.take() else { return false };
        menu.cancel(self.surface.0);
        if self.menu.is_none() {
            self.menu_slot = None;
        }
        true
    }

    fn dismiss_native_tray_menu_outside(&mut self, point: POINT) -> bool {
        self.tray_menu.as_ref().is_some_and(|menu| !menu.contains(point))
            && self.dismiss_native_tray_menu()
    }

    fn open_native_tray_menu(
        &mut self, target: tray_overflow::TrayTarget, point: POINT, cell: RECT, anchor: NativeMenuAnchor,
    ) -> bool {
        let (work, _, scale) = monitor_info_at(point);
        let gap = (6. * scale).round() as i32;
        self.tray_menu = NativeMenu::open(target, point, cell, anchor, work, gap);
        self.tray_menu.is_some()
    }

    fn dock_tile_bounds(&self, index: usize) -> RECT {
        let slot = self.slots[index];
        let x = |value: f64| self.position.origin.x + ((self.position.left + value) * self.scale).round() as i32;
        let y = |value: f64| self.position.origin.y + ((self.position.top + value) * self.scale).round() as i32;
        RECT {
            left: x(slot.left), top: y(slot.top),
            right: x(slot.left + slot.size), bottom: y(slot.top + slot.size),
        }
    }

    fn open_quick(&mut self, page: QuickPage) -> Result<()> {
        if page == QuickPage::Lighting && !self.settings.preferences.lighting_enabled {
            return self.open_main(Feature::Home);
        }
        self.hide_caption();
        if let Some(snapshot) = quick_controls::poll_job(&mut self.quick_prefetch) {
            self.quick_snapshot = snapshot;
        }
        self.dismiss_status();
        self.dismiss_tray();
        self.dismiss_menu();
        self.dismiss_preview();
        let was_open = self
            .quick
            .as_ref()
            .is_some_and(|panel| panel.page() == page);
        self.dismiss_quick();
        if !was_open {
            self.quick = Some(Panel::open(
                self.instance,
                page,
                self.scale as f32,
                self.light,
                self.work,
                self.dock_anchor(),
                &self.settings,
                self.quick_snapshot.clone(),
            )?);
        }
        Ok(())
    }

    fn open_context(&mut self, slot: Option<usize>, point: POINT, shift: bool) -> Result<()> {
        let mut previous = self.tray_menu.take();
        self.hide_caption();
        self.dismiss_status();
        self.dismiss_tray();
        self.dismiss_quick();
        self.dismiss_menu();
        self.dismiss_preview();
        self.hovered = slot.map(|index| (index, Instant::now()));
        self.menu_slot = slot;
        let native_target = if shift {
            slot.filter(|&index| index > 0)
                .and_then(|index| self.tiles.get(index - 1).map(|tile| (index, tile)))
                .filter(|(_, tile)| {
                    tile.app.id != shell::SETTINGS_ID
                        && tile.app.id != shell::OVERFLOW_ID
                        && tile.app.id != shell::RECYCLE_ID
                })
                .and_then(|(index, tile)| {
                    tray_overflow::target_for_tile(tile).map(|target| (index, target))
                })
        } else {
            None
        };
        if let Some((index, target)) = native_target {
            if let Some(previous) = previous.take() {
                previous.cancel(self.surface.0);
            }
            let cell = self.dock_tile_bounds(index);
            let menu_point = tray_overflow::icon_menu_point(cell);
            if self.open_native_tray_menu(
                target,
                menu_point,
                cell,
                NativeMenuAnchor::Above(cell),
            ) {
                return Ok(());
            }
        }
        let mut work = self.work;
        let anchor = if let Some(index) = slot {
            let mut anchor = self.menu_tile_anchor(index);
            anchor.y -= (crate::popup::POPUP_GAP * self.scale).round() as i32;
            anchor
        } else {
            let right = self.dock_anchor().x;
            work.left = self.position.origin.x + (self.position.left * self.scale).round() as i32;
            work.right = right;
            POINT {
                x: point.x,
                y: self.dock_anchor().y,
            }
        };
        let simple = slot == Some(0);
        let rows = match slot {
            Some(0) => menus::start_links(),
            Some(index) => {
                let tile = &self.tiles[index - 1];
                if tile.app.id == shell::SETTINGS_ID {
                    menus::dock(
                        self.settings.preferences.theme,
                        !taskbar::visible(),
                        self.settings.preferences.auto_hide_dock,
                        self.settings.preferences.smart_hide_dock,
                        self.settings.preferences.follow_cursor_monitor,
                        &self.settings.pins,
                    )
                } else if tile.app.id == shell::OVERFLOW_ID {
                    menus::overflow(&self.overflow_tiles)
                } else if tile.app.id == shell::RECYCLE_ID {
                    menus::recycle()
                } else {
                    let pinned = self
                        .settings
                        .pins
                        .iter()
                        .any(|item| item.id.eq_ignore_ascii_case(&tile.app.id));
                    menus::app(tile, pinned, self.exiting.contains_key(&tile.app.id))
                }
            }
            None => menus::dock(
                self.settings.preferences.theme,
                !taskbar::visible(),
                self.settings.preferences.auto_hide_dock,
                self.settings.preferences.smart_hide_dock,
                self.settings.preferences.follow_cursor_monitor,
                &self.settings.pins,
            ),
        };
        let mut menu = Menu::open(
            self.instance,
            rows,
            self.scale as f32,
            self.light,
            work,
            anchor,
            simple,
            menus::Placement::AboveLeft,
        )?;
        let icon = |id: &str| self.icons.get(id).map(|entry| entry.icon.0);
        menu.paint(icon)?;
        if let Some(previous) = previous {
            previous.cancel(menu.hwnd());
        }
        self.menu = Some(menu);
        Ok(())
    }

    fn choose_menu(&mut self, choice: Option<Selection>) -> Result<()> {
        match choice {
            Some(Selection::Submenu(rows, point, parent)) => {
                let mut menu = Menu::open(
                    self.instance,
                    rows,
                    self.scale as f32,
                    self.light,
                    self.work,
                    point,
                    true,
                    menus::Placement::Beside(parent),
                )?;
                menu.paint(|_| None)?;
                self.submenu = Some(menu);
            }
            Some(Selection::Action(action)) => {
                self.dismiss_menu();
                self.menu_action(action)?;
            }
            None => {}
        }
        Ok(())
    }

    fn menu_action(&mut self, action: MenuAction) -> Result<()> {
        let ok = match action {
            MenuAction::Home => {
                self.open_main(Feature::Home)?;
                true
            }
            MenuAction::DockSettings => {
                self.open_main(Feature::Dock)?;
                true
            }
            MenuAction::Background => {
                self.open_quick(QuickPage::Background)?;
                true
            }
            MenuAction::Theme(theme) => {
                self.light = light_theme(theme);
                self.sample_backdrop();
                let _ = self.place(false);
                if self.editable {
                    self.settings.set_preference("Theme", theme.into()).is_ok()
                } else {
                    true
                }
            }
            MenuAction::TaskManager => shell_actions::task_manager(),
            MenuAction::AutoHide => {
                let next = !self.settings.preferences.auto_hide_dock;
                self.settings.preferences.auto_hide_dock = next;
                if next {
                    self.settings.preferences.smart_hide_dock = false;
                }
                let saved = if self.editable {
                    let _ = self
                        .settings
                        .set_preference("SmartHideDock", self.settings.preferences.smart_hide_dock.into());
                    self.settings
                        .set_preference("AutoHideDock", next.into())
                        .is_ok()
                } else {
                    true
                };
                if !next {
                    self.auto_hide_offset = 0.;
                    self.auto_hide_revealed = true;
                }
                self.reflow()?;
                saved
            }
            MenuAction::SmartHide => {
                let next = !self.settings.preferences.smart_hide_dock;
                self.settings.preferences.smart_hide_dock = next;
                if next {
                    self.settings.preferences.auto_hide_dock = false;
                }
                let saved = if self.editable {
                    let _ = self
                        .settings
                        .set_preference("AutoHideDock", self.settings.preferences.auto_hide_dock.into());
                    self.settings
                        .set_preference("SmartHideDock", next.into())
                        .is_ok()
                } else {
                    true
                };
                if !next {
                    self.auto_hide_offset = 0.;
                    self.auto_hide_revealed = true;
                }
                self.reflow()?;
                saved
            }
            MenuAction::FollowMonitor => {
                let next = !self.settings.preferences.follow_cursor_monitor;
                self.settings.preferences.follow_cursor_monitor = next;
                let saved = if self.editable {
                    self.settings
                        .set_preference("FollowCursorMonitor", next.into())
                        .is_ok()
                } else {
                    true
                };
                self.reflow()?;
                saved
            }
            MenuAction::Taskbar => self.taskbar(taskbar::visible())?,
            MenuAction::CloseDock => {
                if self.native {
                    self.set_enabled(false)?;
                    return Ok(());
                }
                if self.editable {
                    let _ = self.settings.set_preference("DockEnabled", false.into());
                }
                unsafe { PostQuitMessage(0) };
                true
            }
            MenuAction::ExitPudding => {
                unsafe { PostQuitMessage(0) };
                true
            }
            MenuAction::Launch { file, args, verb } => self
                .launches
                .submit(format!("shell:{verb}\n{file}\n{args}"), move || {
                    shell::launch(&file, &args, "", &verb, SW_SHOWNORMAL.0).is_ok()
                }),
            MenuAction::OpenApp(id) => {
                if let Some(tile) = self.all_tiles.iter().find(|tile| tile.app.id == id) {
                    shell::activate_running(tile, false)
                        || self.launch_app(tile.app.clone(), false)
                } else {
                    false
                }
            }
            MenuAction::SetInTray(id, in_tray) => {
                let saved = self.set_tray_placement(&id, in_tray);
                self.queue_window_scan();
                saved
            }
            MenuAction::SetPin(id, pinned) => {
                let item = self
                    .tiles
                    .iter()
                    .find(|tile| tile.app.id == id)
                    .map(|tile| tile.app.clone());
                self.set_pin(item, &id, pinned)
            }
            MenuAction::ChooseWindow(id, close) => {
                if let Some(i) = self.tiles.iter().position(|tile| tile.app.id == id) {
                    self.open_preview(i + 1);
                    self.close_preview = close.then(|| self.tiles[i].windows.clone());
                    true
                } else {
                    false
                }
            }
            MenuAction::CloseAll(id) => self
                .tiles
                .iter()
                .find(|tile| tile.app.id == id)
                .is_some_and(|tile| {
                    let mut ok = true;
                    for window in &tile.windows {
                        ok &= shell_actions::close(window);
                    }
                    ok
                }),
            MenuAction::ExitApp(id) => {
                if let Some(tile) = self.all_tiles.iter().find(|tile| tile.app.id == id) {
                    self.exiting.insert(
                        id,
                        shell_actions::exit_application(&tile.windows, shell::exit_images(tile)),
                    );
                    true
                } else {
                    false
                }
            }
            MenuAction::OpenLocation(path) => {
                self.launches.submit(format!("location:{path}"), move || {
                    shell::launch(
                        "explorer.exe",
                        &format!("/select,\"{path}\""),
                        "",
                        "",
                        SW_SHOWNORMAL.0,
                    )
                    .is_ok()
                })
            }
            MenuAction::CopyPath(path) => {
                let copied = shell_actions::clipboard(self.surface.0, &path).is_ok();
                if copied {
                    self.tip("已复制文件地址");
                }
                copied
            }
            MenuAction::Properties(path) => {
                shell_actions::properties(self.surface.0, &path).is_ok()
            }
            MenuAction::RecycleEmpty => shell_actions::empty_bin(self.surface.0).is_ok(),
            MenuAction::Jump(entry) => self.launches.submit(
                format!("jump:{}\n{}\n{}", entry.target, entry.args, entry.directory),
                move || entry.open().is_ok(),
            ),
            MenuAction::Wallpaper(path, command) => {
                shell_actions::wallpaper(&path, &command).is_ok()
            }
            MenuAction::HideWallpaper => {
                self.editable
                    && self
                        .settings
                        .set_preference("ShowWallpaperEngine", false.into())
                        .is_ok()
            }
            MenuAction::OpenTrayIcon(target, cell) => {
                self.dismiss_tray();
                let point = tray_overflow::icon_menu_point(cell);
                self.launches.submit(format!("tray:left:{}", target.name), move || target.click(point, cell))
            }
            MenuAction::ExitTrayApp(image) => {
                if shell_actions::has_tray_exit_target(&image) {
                    self.exiting.entry(image.clone()).or_insert_with(|| {
                        let windows: Vec<_> = self.all_tiles.iter().flat_map(|tile| &tile.windows)
                            .filter(|window| window.image.as_ref().is_some_and(|path| path.eq_ignore_ascii_case(&image))
                                && shell::process_image(window.owner).is_some_and(|path| path.eq_ignore_ascii_case(&image)))
                            .cloned()
                            .collect();
                        shell_actions::exit_application(&windows, vec![image])
                    });
                    self.tip("正在退出应用…");
                } else {
                    self.reload_tray |= self.tray_popup.is_some();
                    self.tip("应用当前无法退出");
                }
                true
            }
            MenuAction::WindowsShortcut(key) => shell_actions::windows_shortcut(key.into()),
            MenuAction::InputMode(target, chinese) => {
                let changed = target.set_chinese(chinese);
                self.status.input = crate::input_method::Target::current().map_or("", |target| target.badge());
                changed
            }
            MenuAction::InputProfile(target, profile) => {
                crate::input_method::activate(target, &profile).unwrap_or(false)
            }
            MenuAction::Sleep => shell_actions::sleep(),
        };
        if !ok {
            self.tip("操作未完成");
        }
        Ok(())
    }

    fn tip(&mut self, text: &str) {
        self.active_tip = Some((text.into(), Instant::now() + Duration::from_millis(1800)));
    }

    fn set_tray_placement(&mut self, id: &str, in_tray: bool) -> bool {
        let saved = self.editable && self.all_tiles.iter().find(|tile| tile.app.id == id)
            .is_some_and(|tile| pins::set_in_tray(&mut self.settings, &tile.app, in_tray).is_ok());
        if saved {
            self.reload_tray = self.tray_popup.is_some();
            self.sync_main();
        }
        saved
    }

    fn set_pin(&mut self, item: Option<crate::appearance::App>, id: &str, pin: bool) -> bool {
        if !self.editable {
            return false;
        }
        self.settings.refresh();
        let mut pins = self.settings.pins.clone();
        if pin {
            if !pins.iter().any(|app| app.id.eq_ignore_ascii_case(id))
                && let Some(app) = item
            {
                pins.push(app);
            }
        } else {
            pins.retain(|app| !app.id.eq_ignore_ascii_case(id));
        }
        self.settings.save_pins(pins).is_ok()
    }

    fn apply_quick(&mut self, change: Option<QuickChange>, commit: bool) -> Result<()> {
        let Some(change) = change else {
            return Ok(());
        };
        match change {
            QuickChange::Modules(modules) => {
                if self.editable {
                    let _ = self
                        .settings
                        .set_preference("QuickControls", modules.into());
                }
            }
            QuickChange::Background(app, pin) => {
                // Earlier versions saved background entries using the executable path as ID.
                let id = self.settings.pins.iter().find(|p| p.id.eq_ignore_ascii_case(&app.id))
                    .or_else(|| self.settings.pins.iter().find(|p| p.background &&
                        app.image_path.as_deref().is_some_and(|path| p.id.eq_ignore_ascii_case(path))))
                    .map_or_else(|| app.id.clone(), |p| p.id.clone());
                if !self.set_pin(Some(app), &id, pin) {
                    self.tip("无法保存常驻应用设置");
                }
            }
            QuickChange::Appearance(controls) => {
                self.adjust_appearance(controls, commit)?;
            }
        }
        Ok(())
    }

    fn save_seen_notices(&self) {
        if self.editable {
            let _ = self.settings.save_json(status_panels::SEEN_FILE, &self.seen_notices);
        }
    }

    fn observe_notice_focus(&mut self, hwnd: HWND) -> bool {
        let pid = shell::window_owner(hwnd);
        let tile = self
            .all_tiles
            .iter()
            .find(|tile| tile.windows.iter().any(|window| window.handle == hwnd))
            .or_else(|| {
                self.all_tiles.iter().find(|tile| {
                    pid != 0 && tile.windows.iter().any(|window| window.owner == pid)
                })
            })
            .filter(|tile| !tile.app.id.starts_with("pudding:"));
        let id = tile.map(|tile| tile.app.id.as_str());
        if self.focused_notice_app.as_deref() == id {
            return false;
        }
        self.focused_notice_app = id.map(str::to_owned);
        let Some(tile) = tile else {
            return false;
        };
        let time = unsafe { GetSystemTimeAsFileTime() };
        let cutoff = (i64::from(time.dwHighDateTime) << 32) | i64::from(time.dwLowDateTime);
        self.notice_visits.insert(tile.app.id.clone(), cutoff);
        if crate::unread_badge::tile_matches(tile, &["weixin", "wechat"]) {
            self.wechat_badge.check_soon();
        }
        let before = self.flashing.len();
        self.flashing.retain(|&handle| {
            !tile
                .windows
                .iter()
                .any(|window| window.handle.0 as usize == handle)
                && shell::window_owner(HWND(handle as *mut _)) != pid
        });
        let changed = self.notice_snapshot.acknowledge(tile, cutoff, &mut self.seen_notices);
        if changed {
            self.save_seen_notices();
        }
        changed || self.flashing.len() != before
    }

    fn update_notice_snapshot(&mut self, snapshot: status_panels::NoticeStatus) -> bool {
        if snapshot == self.notice_snapshot {
            return false;
        }
        let mut save = snapshot.prune_seen(&mut self.seen_notices);
        for tile in &self.all_tiles {
            if let Some(&before) = self.notice_visits.get(&tile.app.id) {
                save |= snapshot.acknowledge(tile, before, &mut self.seen_notices);
            }
        }
        self.notice_snapshot = snapshot;
        if save {
            self.save_seen_notices();
        }
        true
    }

    fn poll_popups(&mut self, now: Instant, automatic: bool) -> Result<bool> {
        let mut dirty = self.wechat_badge.poll(now, &self.all_tiles);
        if self.tray_menu.as_mut().is_some_and(|menu| !menu.poll(now)) {
            self.tray_menu = None;
            if self.menu.is_none() {
                self.menu_slot = None;
            }
            dirty = true;
        }
        if dirty && self.notice_prefetch.is_none() {
            self.next_notice_prefetch = now;
        }
        if self
            .taskbar_guard
            .as_mut()
            .is_some_and(|guard| !guard.poll())
        {
            self.taskbar_guard = None;
            if self.editable {
                let _ = self
                    .settings
                    .set_preference("HideWindowsTaskbar", false.into());
            }
            self.work = display().0;
            self.reflow()?;
            dirty = true;
        }
        let mut failed = false;
        let mut exit_finished = false;
        self.exiting
            .retain(|_, receiver| match receiver.try_recv() {
                Ok(success) => {
                    failed |= !success;
                    exit_finished = true;
                    false
                }
                Err(TryRecvError::Disconnected) => {
                    failed = true;
                    exit_finished = true;
                    false
                }
                Err(TryRecvError::Empty) => true,
            });
        if exit_finished {
            self.reload_tray |= self.tray_popup.is_some();
            if !failed && self.active_tip.as_ref().is_some_and(|(text, _)| text == "正在退出应用…") {
                self.active_tip = None;
            }
            dirty = true;
        }
        if failed {
            self.tip("应用尚未退出");
            dirty = true;
        }
        if self
            .active_tip
            .as_ref()
            .is_some_and(|(_, until)| now >= *until)
        {
            self.active_tip = None;
            dirty = true;
        }
        if let Some(menu) = &mut self.menu {
            menu.tick(now)?;
        }
        if let Some(submenu) = &mut self.submenu {
            submenu.tick(now)?;
            if self.submenu_close_at.is_some_and(|until| now >= until) {
                self.submenu_close_at = None;
                if let Some(mut old) = self.submenu.take() {
                    old.begin_close();
                    self.closing_overlays.push(ClosingOverlay::Menu(old));
                }
            }
        }
        self.preview.tick(now);
        if let Some(caption) = &mut self.caption {
            caption.tick(now)?;
        }
        for overlay in &mut self.closing_overlays {
            let _ = overlay.tick(now);
        }
        self.closing_overlays
            .retain(|overlay| !overlay.is_closed());
        if let Some(panel) = &mut self.quick {
            let appearance = panel.poll(now)?;
            self.quick_snapshot = panel.snapshot();
            if let Some((controls, commit)) = appearance {
                dirty |= self.adjust_appearance(controls, commit)?;
            }
        }
        if let Some(panel) = &mut self.status_popup {
            panel.poll(now)?;
            if let Some(snapshot) = panel.notice_snapshot() {
                dirty |= self.update_notice_snapshot(snapshot);
                self.next_notice_prefetch = now + Duration::from_secs(12);
            }
        } else {
            if let Some(snapshot) = quick_controls::poll_job(&mut self.notice_prefetch) {
                dirty |= self.update_notice_snapshot(snapshot);
            }
            if self.notice_prefetch.is_none() && now >= self.next_notice_prefetch {
                self.notice_prefetch = Some(status_panels::prefetch_notices());
                let interval = if now < self.fast_notice_until {
                    Duration::from_millis(600)
                } else {
                    Duration::from_secs(12)
                };
                self.next_notice_prefetch = now + interval;
            }
        }
        if let Some(panel) = &mut self.tray_popup {
            panel.tick(now)?;
        }
        if automatic
            || (self.menu.is_none()
                && self.tray_menu.is_none()
                && self.quick.is_none()
                && self.status_popup.is_none()
                && self.tray_popup.is_none())
        {
            return Ok(dirty);
        }
        let mut cursor = POINT::default();
        let _ = unsafe { GetCursorPos(&mut cursor) };
        if let Some(panel) = &mut self.status_popup {
            panel.feedback(
                cursor,
                unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } < 0,
            )?;
        }
        let control = self.control_at(cursor);
        dirty |= self.control_hover != control;
        self.control_hover = control;
        let keys = [VK_ESCAPE, VK_UP, VK_DOWN, VK_RETURN, VK_LBUTTON, VK_RBUTTON]
            .map(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0);
        let changed = std::array::from_fn::<_, 6, _>(|i| keys[i] && !self.popup_keys[i]);
        self.popup_keys = keys;
        if changed[0] && self.dismiss_native_tray_menu() {
            return Ok(true);
        }
        if changed[4] || changed[5] {
            dirty |= self.dismiss_native_tray_menu_outside(cursor);
        }
        let in_popup = self.tray_menu.as_ref().is_some_and(|menu| menu.contains(cursor))
            || self.menu.as_ref().is_some_and(|menu| menu.contains(cursor))
            || self
                .submenu
                .as_ref()
                .is_some_and(|menu| menu.contains(cursor))
            || self
                .quick
                .as_ref()
                .is_some_and(|panel| panel.contains(cursor) || panel.dragging_volume());
        let in_popup = in_popup
            || self
                .status_popup
                .as_ref()
                .is_some_and(|panel| panel.contains(cursor) || panel.dragging())
            || self
                .tray_popup
                .as_ref()
                .is_some_and(|panel| panel.contains(cursor) || panel.tracking_press());
        let (x, y) = self.position.point(cursor, self.scale);
        let in_dock = ((0. ..self.layout.width).contains(&x)
            && (0. ..self.layout.height).contains(&y))
            || self.pointer(cursor).0.is_some();
        if changed[0] && self.tray_popup.is_some() && self.menu.is_some() {
            self.dismiss_menu();
            return Ok(true);
        }
        if changed[0] && !self.quick.as_ref().is_some_and(|panel| panel.typing())
            || (changed[4] || changed[5]) && !(in_popup || in_dock)
        {
            self.dismiss_all_popups();
            return Ok(true);
        }
        let icon = |id: &str| self.icons.get(id).map(|entry| entry.icon.0);
        let mut selection = None;
        if let Some(menu) = self.submenu.as_mut().or(self.menu.as_mut()) {
            if changed[1] || changed[2] {
                if menu.step(if changed[1] { -1 } else { 1 }) {
                    menu.paint(icon)?;
                }
            } else if changed[3] {
                selection = menu.selected();
            }
        }
        self.choose_menu(selection)?;
        Ok(dirty)
    }

    fn control_at(&self, point: POINT) -> Option<Control> {
        let (x, y) = self.position.point(point, self.scale);
        let x = x - (self.strip_left() - self.position.left);
        let hit = |left, right, half_height| {
            (left..right).contains(&x) && (y - self.layout.content_center()).abs() <= half_height
        };
        if self.has_music {
            for (command, left, right) in [
                (MusicCommand::Previous, 142., 166.),
                (MusicCommand::Toggle, 166., 194.),
                (MusicCommand::Next, 194., 218.),
            ] {
                if hit(left, right, 15.) {
                    return Some(Control::Music(command));
                }
            }
        }
        let offset = if self.has_music { MUSIC_WIDTH } else { 0. };
        let tray_left = offset + TRAY_BUTTON_LEFT;
        if hit(
            tray_left,
            tray_left + STATUS_BUTTON_SIZE,
            STATUS_BUTTON_SIZE / 2.,
        ) {
            return Some(Control::Tray);
        }
        let status = offset + TRAY_WIDTH;
        if hit(
            status + INPUT_BUTTON_LEFT,
            status + INPUT_BUTTON_RIGHT,
            STATUS_BUTTON_SIZE / 2.,
        ) {
            return Some(Control::Input);
        }
        if hit(status + 38., status + 93., 15.) {
            return Some(Control::Quick);
        }
        let bell = self.settings.preferences.show_notification_bell;
        if bell && hit(status + 97., status + 127., 15.) {
            return Some(Control::Notices);
        }
        let clock = status + if bell { 134. } else { 100. };
        if hit(clock, clock + 76., 18.) {
            return Some(Control::Calendar);
        }
        hit(clock + 84., clock + 100., 16.).then_some(Control::ShowDesktop)
    }

    fn status_click(&mut self, point: POINT, media: &Media) -> Result<bool> {
        match self.control_at(point) {
            Some(Control::Tray) => self.open_tray_overflow(media)?,
            Some(Control::Input) => {
                self.hide_caption();
                self.dismiss_all_popups();
                let rows = crate::input_method::Target::current()
                    .map(menus::input_methods).unwrap_or_default();
                if rows.is_empty() {
                    self.tip("无法读取当前输入法");
                } else {
                    let music = if self.has_music { MUSIC_WIDTH } else { 0. };
                    let center = self.strip_left() + music + TRAY_WIDTH
                        + (INPUT_BUTTON_LEFT + INPUT_BUTTON_RIGHT) / 2.;
                    let anchor = POINT {
                        x: self.position.origin.x + (center * self.scale).round() as i32,
                        y: self.dock_anchor().y,
                    };
                    let mut menu = Menu::open(self.instance, rows, self.scale as f32, self.light,
                        self.work, anchor, true, menus::Placement::AboveCenter)?;
                    menu.paint(|_| None)?;
                    self.menu = Some(menu);
                }
            }
            Some(Control::Quick) => self.open_quick(QuickPage::Overview)?,
            Some(Control::Notices) => self.open_status(StatusKind::Notices)?,
            Some(Control::Calendar) => self.open_status(StatusKind::Calendar)?,
            Some(Control::ShowDesktop) => {
                self.hide_caption();
                self.dismiss_all_popups();
                let _ = shell_actions::windows_shortcut(b'D'.into());
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn open_tray_overflow(&mut self, media: &Media) -> Result<()> {
        self.hide_caption();
        self.dismiss_quick();
        self.dismiss_status();
        self.dismiss_menu();
        self.dismiss_preview();
        if self.tray_popup.is_some() {
            self.dismiss_tray();
            return Ok(());
        }
        self.show_tray_overflow(media)
    }

    fn show_tray_overflow(&mut self, _media: &Media) -> Result<()> {
        let stored: Vec<_> = self.all_tiles.iter().filter(|tile| tile.app.in_tray).collect();
        let offset = if self.has_music { MUSIC_WIDTH } else { 0. };
        let left_x = self.position.origin.x
            + ((self.strip_left() + offset + TRAY_BUTTON_LEFT) * self.scale).round() as i32;
        let anchor = POINT {
            x: left_x,
            y: self.dock_anchor().y,
        };
        let panel = crate::tray_overflow::Panel::open(
            self.instance,
            anchor,
            self.work,
            self.scale as f32,
            self.light,
            self.settings.appearance.status_tint(self.light),
            &stored,
            |tile| self.tile_attention(tile).is_some(),
        )?;
        self.tray_popup = Some(panel);
        Ok(())
    }

    fn open_status(&mut self, kind: StatusKind) -> Result<()> {
        self.hide_caption();
        if let Some(snapshot) = quick_controls::poll_job(&mut self.notice_prefetch) {
            self.update_notice_snapshot(snapshot);
        }
        self.dismiss_quick();
        self.dismiss_tray();
        self.dismiss_menu();
        self.dismiss_preview();
        let open = self
            .status_popup
            .as_ref()
            .is_some_and(|panel| panel.kind() == kind);
        self.dismiss_status();
        if !open {
            self.status_popup = Some(status_panels::Panel::open(
                kind,
                self.instance,
                self.dock_anchor(),
                self.work,
                self.scale as f32,
                self.light,
                self.settings.appearance.status_tint(self.light),
                self.notice_snapshot.clone(),
            )?);
        }
        Ok(())
    }

    fn click_music(&mut self, point: POINT, media: &Media) {
        let Some(Control::Music(command)) = self.control_at(point) else {
            return;
        };
        self.command_music(command, media);
    }

    fn command_music(&mut self, command: MusicCommand, media: &Media) {
        let Some(player) = &media.player else {
            return;
        };
        let playing = self.music_playing(media);
        if let Some(worker) = &mut self.media_controller
            && worker.dispatch(player, media.window, command, playing)
        {
            let now = Instant::now();
            if command == MusicCommand::Toggle {
                self.music_intent = Some((!playing, now + Duration::from_millis(2500)));
            }
            self.next_music_read = now;
        }
    }

    fn music_playing(&self, media: &Media) -> bool {
        self.music_intent
            .map(|(playing, _)| playing)
            .or_else(|| self.music_track.as_ref().and_then(|track| track.playing))
            .unwrap_or_else(|| {
                if self.wave_visible() {
                    self.wave.iter().any(|&value| value > 0.)
                } else {
                    media.audio.as_ref().is_some_and(|audio| {
                        audio.spectrum().iter().any(|&level| level > 0.015)
                    })
                }
            })
    }

    fn poll_music(&mut self, now: Instant, media: &mut Media, caption_changed: bool) -> Result<bool> {
        let mut changed = false;
        if caption_changed {
            self.next_music_read = now;
        }
        self.media_controller
            .get_or_insert_with(media_control::Controller::start);
        while let Some(reply) = self
            .media_controller
            .as_mut()
            .and_then(media_control::Controller::receive)
        {
            match reply {
                media_control::Reply::Read(reading) => {
                    let (player, track) = reading.map_or((None, None), |reading| {
                        (Some(reading.player), reading.track)
                    });
                    changed |= self.update_music_player(media, player)?;
                    let caption = String::from_utf16_lossy(&media.title);
                    let track = track.filter(|track| {
                        track.id != 0
                            || !matches!(media.player, Some(media_control::Player::NetEase(_)))
                            || caption
                                .rsplit_once(" - ")
                                .is_none_or(|(title, _)| title.trim() == track.title.trim())
                    });
                    if self.music_track != track {
                        if let (Some(last), Some(current)) = (&self.music_track, &track) {
                            self.music_tracks_followed += u32::from(
                                !last.title.is_empty()
                                    && !current.title.is_empty()
                                    && (last.title != current.title
                                        || last.artist != current.artist
                                        || (last.id != 0
                                            && current.id != 0
                                            && last.id != current.id)),
                            );
                        }
                        if self.music_track.as_ref().map(|track| &track.cover)
                            != track.as_ref().map(|track| &track.cover)
                        {
                            let cover = track.as_ref().and_then(|track| {
                                self.visuals.drawing.bitmap_and_accent(&track.cover).ok()
                            });
                            self.music_cover = cover.as_ref().map(|(bmp, _)| bmp.clone());
                            self.music_accent = cover.and_then(|(_, accent)| accent);
                        }
                        self.music_track = track;
                        changed = true;
                    }
                }
                media_control::Reply::Completed(player, sent)
                    if media.player.as_ref().is_some_and(|current| current.same_source(&player)) =>
                {
                    self.music_commands += u32::from(sent);
                    self.music_failures += u32::from(!sent);
                    if !sent {
                        self.music_intent = None;
                    }
                    self.next_music_read = now;
                    changed = true;
                }
                _ => {}
            }
        }
        let worker = self.media_controller.as_mut().unwrap();
        if self.music_intent.is_some_and(|(target, deadline)| {
            (!worker.pending()
                && self.music_track.as_ref().and_then(|track| track.playing) == Some(target))
                || now >= deadline
        }) {
            self.music_intent = None;
            changed = true;
        }
        if now >= self.next_music_read {
            if self
                .netease_window
                .is_none_or(|(window, pid)| shell::window_owner(window) != pid)
            {
                self.netease_window = desktop::player();
            }
            worker.read(self.netease_window.map_or(0, |(_, pid)| pid));
            self.next_music_read = now
                + Duration::from_millis(if worker.pending() || self.music_intent.is_some() {
                    125
                } else {
                    750
                });
        }
        Ok(changed)
    }

    fn update_music_player(
        &mut self,
        media: &mut Media,
        player: Option<media_control::Player>,
    ) -> Result<bool> {
        let source_changed = match (&media.player, &player) {
            (Some(old), Some(new)) => !old.same_source(new),
            (None, None) => false,
            _ => true,
        };
        let source = match player.as_ref() {
            Some(media_control::Player::NetEase(pid)) => {
                self.netease_window.filter(|(_, owner)| owner == pid)
            }
            Some(player) => self
                .all_tiles
                .iter()
                .flat_map(|tile| tile.windows.iter())
                .find(|window| player.matches_window(window) && window.valid())
                .or_else(|| {
                    self.all_tiles
                        .iter()
                        .filter(|tile| player.matches_tile(tile))
                        .flat_map(|tile| tile.windows.iter())
                        .find(|window| window.valid())
                })
                .map(|window| (window.handle, window.app_process())),
            None => None,
        };
        let old_pid = media.pid;
        media.player = player;
        media.set_window(source);
        let title_changed = media.refresh_title();
        let has_music = media.player.is_some();
        let layout_changed = self.has_music != has_music;
        if source_changed || old_pid != media.pid {
            self.clear_wave();
            if self.media_preview.is_some() {
                self.dismiss_preview();
            }
        }
        if source_changed {
            self.music_track = None;
            self.music_cover = None;
            self.music_accent = None;
            self.music_intent = None;
        }
        if layout_changed {
            self.has_music = has_music;
            self.dismiss_preview();
            self.reflow()?;
        }
        Ok(source_changed || title_changed || layout_changed || old_pid != media.pid)
    }

    fn drag_begin(&mut self, point: POINT) {
        if !self.editable {
            return;
        }
        let Some(index) = self.pointer(point).0.filter(|index| *index > 1) else {
            return;
        };
        let app = &self.tiles[index - 1].app;
        if matches!(app.id.as_str(), shell::RECYCLE_ID | shell::OVERFLOW_ID) {
            return;
        }
        let pinned = self
            .settings
            .pins
            .iter()
            .any(|pin| pin.id.eq_ignore_ascii_case(&app.id));
        let section = match (pinned, app.background) {
            (_, true) => Section::Background,
            (true, false) => Section::Pinned,
            (false, false) => Section::Running,
        };
        self.drag = Some(Drag {
            id: app.id.clone(),
            origin: point,
            section,
            active: false,
            image: None,
            tray_hover_since: None,
            over_tray: false,
            target: None,
        });
        unsafe { SetCapture(self.surface.0) };
    }

    fn drop_slot(&self, point: POINT, section: Section) -> Option<(usize, f64)> {
        let (x, y) = self.position.point(point, self.scale);
        if !(0. ..self.layout.height).contains(&y)
            || !(0. ..self.layout.row_width - self.settings.appearance.horizontal_padding.min(4.))
                .contains(&x)
        {
            return None;
        }
        // Hidden slots still count in the saved pin order. Use only visible cells
        // for the insertion marker and look up their positions in the saved section.
        let mut destination = 0;
        let mut left_slot = 1;
        let mut running = 0;
        for (i, tile) in self.tiles.iter().enumerate().skip(1) {
            if matches!(tile.app.id.as_str(), shell::OVERFLOW_ID | shell::RECYCLE_ID) {
                break;
            }
            let pin = self.settings.pins.iter().filter(|p| p.background == tile.app.background)
                .position(|p| p.id.eq_ignore_ascii_case(&tile.app.id));
            let (group, index) = match (tile.app.background, pin) {
                (false, Some(index)) => (Section::Pinned, index),
                (true, Some(index)) => (Section::Background, index),
                (true, None) => continue,
                (false, None) => {
                    running += 1;
                    (Section::Running, running - 1)
                }
            };
            if group > section {
                break;
            }
            if group == section {
                let slot = self.slots.get(i + 1)?;
                if x < slot.left + slot.size / 2. {
                    destination = index;
                    break;
                }
                destination = index + 1;
            }
            left_slot = i + 1;
        }
        let previous = self.slots.get(left_slot)?;
        let right = previous.left + previous.size;
        let next = self.slots.get(left_slot + 1).map_or(right + 7., |slot| slot.left);
        Some((destination, (right + next) / 2.))
    }

    fn drag_move(&mut self, point: POINT) -> bool {
        let Some(drag) = self.drag.as_ref() else {
            return false;
        };
        let threshold = || unsafe {
            (point.x - drag.origin.x).abs() >= GetSystemMetrics(SM_CXDRAG)
                || (point.y - drag.origin.y).abs() >= GetSystemMetrics(SM_CYDRAG)
        };
        let just_started = !drag.active && threshold();
        if !drag.active && !just_started {
            return false;
        }
        let section = drag.section;
        if just_started {
            let icon = self.icons.get(&drag.id).map(|entry| entry.icon.0);
            let name = self.tiles.iter().find(|tile| tile.app.id == drag.id)
                .map_or("", |tile| tile.app.name.as_str());
            let size = (self.settings.appearance.controls.icon_size + 4.).clamp(32., 72.);
            let image = DragImage::show(self.instance, point, (size * self.scale).round() as i32,
                icon, name, self.surface_light).ok();
            self.drag.as_mut().unwrap().image = image;
            self.hide_caption();
            self.preview.hide();
            self.dismiss_preview();
            self.hovered = None;
            self.hover.fill(Hover::default());
            self.layout.arrange(&self.hover, &mut self.slots);
        }
        let target = self.drop_slot(point, section);
        let over_tray = self.tray_drop_target(point);
        let drag = self.drag.as_mut().unwrap();
        if let Some(image) = &mut drag.image {
            image.follow(point);
        }
        if over_tray && !drag.over_tray {
            drag.tray_hover_since = Some(Instant::now());
        } else if !over_tray {
            drag.tray_hover_since = None;
        }
        let changed = just_started || drag.target != target || drag.over_tray != over_tray;
        drag.over_tray = over_tray;
        drag.active = true;
        drag.target = target;
        changed
    }

    fn tray_drop_target(&self, point: POINT) -> bool {
        self.control_at(point) == Some(Control::Tray)
            || self.tray_popup.as_ref().is_some_and(|panel| panel.contains(point))
    }

    fn cancel_dock_drag(&mut self) {
        if self.drag.take().is_some() {
            self.pressed = None;
            self.suppress_left_click = true;
            if unsafe { GetCapture() } == self.surface.0 {
                let _ = unsafe { ReleaseCapture() };
            }
        }
    }

    fn poll_dock_drag(&mut self, now: Instant, media: &Media) -> Result<bool> {
        let Some(drag) = &self.drag else { return Ok(false) };
        if unsafe { GetCapture() } != self.surface.0 || unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } < 0 {
            self.cancel_dock_drag();
            return Ok(true);
        }
        let mut point = POINT::default();
        unsafe { GetCursorPos(&mut point)? };
        if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } >= 0 {
            // Outside our window a no-activate capture may never receive the button-up.
            if drag.active && unsafe { WindowFromPoint(point) } != self.surface.0 {
                self.drag_end(point);
                self.pressed = None;
                self.suppress_left_click = true;
                self.refresh(media, None)?;
                return Ok(true);
            }
            return Ok(false);
        }
        let changed = self.drag_move(point);
        if self.tray_popup.is_none() && self.drag.as_ref().and_then(|d| d.tray_hover_since)
            .is_some_and(|since| now.saturating_duration_since(since) >= Duration::from_millis(300)) {
            self.show_tray_overflow(media)?;
            if let Some(image) = self.drag.as_ref().and_then(|d| d.image.as_ref()) {
                image.raise();
            }
            return Ok(true);
        }
        Ok(changed)
    }

    fn drag_end(&mut self, point: POINT) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        let _ = unsafe { ReleaseCapture() };
        if drag.active && self.tray_drop_target(point) {
            if !self.set_tray_placement(&drag.id, true) {
                self.tip("无法将图标移入托盘");
            }
        } else if drag.active && let Some((index, _)) = self.drop_slot(point, drag.section) {
            if drag.section == Section::Running {
                let mut running: Vec<_> = self
                    .tiles
                    .iter()
                    .skip(1)
                    .filter(|tile| {
                        !tile.app.background
                            && tile.app.id != shell::RECYCLE_ID
                            && !self.settings.pins.iter().any(|pin| pin.id == tile.app.id)
                    })
                    .map(|tile| tile.app.id.clone())
                    .collect();
                if let Some(from) = running.iter().position(|id| id == &drag.id) {
                    let id = running.remove(from);
                    let index = index - usize::from(from < index);
                    running.insert(index.min(running.len()), id);
                    self.running_order = running
                        .into_iter()
                        .enumerate()
                        .map(|(index, id)| (id, index))
                        .collect();
                }
            } else {
                let _ = pins::reorder(
                    &mut self.settings,
                    &drag.id,
                    drag.section == Section::Background,
                    index,
                );
            }
        }
        drag.active
    }

    fn external_drop(&mut self, drop: HDROP, point: POINT) {
        let files = pins::dropped_files(drop);
        if self.editable
            && let Some((index, _)) = self.drop_slot(point, Section::Pinned)
        {
            let _ = pins::pin_files(&mut self.settings, &self.tiles, &files, index);
        }
    }

    fn clear_wave(&mut self) {
        self.wave.fill(0.);
        self.wave_smoothed.fill(0.);
        self.wave_peaks.fill(0.);
    }

    fn update_wave(&mut self, media: &Media) -> bool {
        let mut changed = false;
        let target = media
            .audio
            .as_ref()
            .map_or([0.; BANDS], crate::audio::Audio::spectrum);
        for i in 0..BANDS {
            let speed = if target[i] > self.wave_smoothed[i] {
                0.58
            } else {
                0.18
            };
            let mut next = self.wave_smoothed[i] + (target[i] - self.wave_smoothed[i]) * speed;
            if (next - target[i]).abs() < 0.004 {
                next = target[i];
            }
            self.wave_smoothed[i] = next;
            let rendered = if next > 0.015 {
                (next * 96.).round() / 96.
            } else {
                0.
            };
            let next_peak = if rendered >= self.wave_peaks[i] {
                rendered
            } else {
                (self.wave_peaks[i] - 0.015).max(rendered)
            };
            let next_peak = if next_peak > 0.015 { next_peak } else { 0. };
            changed |= rendered != self.wave[i] || (next_peak - self.wave_peaks[i]).abs() > 0.001;
            self.wave[i] = rendered;
            self.wave_peaks[i] = next_peak;
        }
        if self.wave.iter().any(|&v| v > 0.) || self.wave_peaks.iter().any(|&v| v > 0.) {
            self.wave_phase = (self.wave_phase + 0.055) % std::f32::consts::TAU;
            if matches!(self.settings.preferences.wave_style, 2 | 4 | 6 | 7) {
                changed = true;
            }
        }
        changed
    }

    fn strip_left(&self) -> f64 {
        self.position.left + self.layout.row_width
            - self.settings.appearance.horizontal_padding.min(4.)
    }

    fn wave_span(&self) -> (f64, f64) {
        let wave_x = self.strip_left() + 8.;
        let wave_right = self.position.left + self.layout.width
            - self.settings.appearance.corner_radius.max(12.);
        (wave_x, (wave_right - wave_x).max(120.))
    }

    fn wave_visible(&self) -> bool {
        self.has_music && self.window_mode == WindowMode::Windowed
    }

    fn paint(&mut self, media: &Media) -> Result<()> {
        if !self.enabled || self.window_mode == WindowMode::Fullscreen {
            return Ok(());
        }
        self.animate_seasonal_overlay(Instant::now(), media);
        self.refresh_notice_preview();
        self.refresh_media_preview(media);
        let origin = self.animated_origin();
        let p = |number| (number * self.scale) as f32;
        let left = self.position.left;
        let top = self.position.top;
        let bottom = BACKDROP_BOTTOM;
        let right = left + self.layout.width;
        let radius = self.settings.appearance.corner_radius;
        let indicator_y = p(top + self.layout.indicator_center());
        let wave_visible = self.wave_visible();
        let (wave_x, wave_w) = self.wave_span();
        let canvas = &mut self.visuals.drawing;
        canvas.begin(None, color(0, 0, 0, 0))?;
        // Paint the tint over the live blur so the theme also applies to windows behind the Dock.
        let tint = if self.glass.is_some() {
            self.settings.appearance.tint(self.light)
        } else {
            self.settings.appearance.fallback(self.light)
        };
        let bounds = [p(left), p(top), p(right), p(bottom)];
        canvas.tile(bounds, p(radius), rgba_color(tint));
        let sheen_stops = if self.light {
            [
                (0., [240, 255, 248, 8]),
                (0.32, [240, 255, 248, 0]),
                (1., [240, 255, 248, 4]),
            ]
        } else {
            [
                (0., [228, 248, 238, 5]),
                (0.45, [0, 0, 0, 0]),
                (1., [0, 0, 0, 10]),
            ]
        };
        let sheen = canvas.gradient(p(top), p(bottom), &sheen_stops)?;
        canvas.fill_gradient(bounds, p(radius), &sheen);
        draw_dock_rim(
            canvas,
            bounds,
            p(radius),
            self.backdrop_samples,
            self.light,
        )?;
        if wave_visible {
            let accent = self
                .settings
                .preferences
                .wave_color_from_cover
                .then_some(self.music_accent)
                .flatten();
            draw_wave(
                canvas,
                p(wave_x),
                p(top - MUSIC_WAVE_HEIGHT),
                p(wave_w),
                p(MUSIC_WAVE_HEIGHT),
                self.wave,
                self.wave_peaks,
                self.wave_phase,
                self.settings.preferences.wave_style,
                self.light,
                accent,
            )?;
        }
        let now = Instant::now();
        let needs_attention = |tile: &Tile| {
            notice_preview::attention(
                tile,
                &self.notice_snapshot,
                &self.seen_notices,
                &self.wechat_badge,
                &self.flashing,
            )
                .is_some()
        };
        let face = |index: usize, slot: &IconPlacement| {
            let offset = index
                .checked_sub(1)
                .and_then(|index| self.tiles.get(index))
                .and_then(|tile| self.launch_bounces.get(&tile.app.id))
                .map_or(0., |bounce| bounce.offset(now));
            (left + slot.left, top + slot.top + offset, slot.size)
        };
        for (index, slot) in self.slots.iter().enumerate() {
            let (x, y, size) = face(index, slot);
            let dark_indicators = dock_luma_at(
                &self.backdrop_samples, (x + size * 0.5 - left) / self.layout.width,
            ) >= 134.;
            if index == 0 {
                if self.native_popup_visible
                    || self.native_popup_pending.is_some()
                    || self.menu_slot == Some(0)
                {
                    let pad = 4.5;
                    let (shade, alpha) = if self.surface_light { (0, 22) } else { (255, 32) };
                    canvas.tile(
                        [p(x - pad), p(y - pad), p(x + size + pad), p(y + size + pad)],
                        p(size * 0.28),
                        color(shade, shade, shade, alpha),
                    );
                }
                draw_start(canvas, &self.visuals.start_mark, p(x), p(y), p(size))?;
            } else {
                let tile = &self.tiles[index - 1];
                if self.drag.as_ref().is_some_and(|d| d.image.is_some() && d.id == tile.app.id) {
                    let shade = if dark_indicators { 0 } else { 255 };
                    canvas.tile([p(x), p(y), p(x + size), p(y + size)], p(size * 0.24), color(shade, shade, shade, 24));
                    continue;
                }
                if index > 1 {
                    let prev = &self.tiles[index - 2];
                    let before_utility = tile.app.id == shell::OVERFLOW_ID
                        || (tile.app.id == shell::RECYCLE_ID
                            && prev.app.id != shell::OVERFLOW_ID);
                    if before_utility {
                        let prev_slot = self.slots[index - 1];
                        let mid_x = left + (prev_slot.left + prev_slot.size + slot.left) * 0.5;
                        let cy = top + self.layout.content_center();
                        draw_feathered_divider(
                            canvas,
                            p(mid_x),
                            p(cy - 11.),
                            p(cy + 11.),
                            p(1.),
                            dark_indicators,
                            if self.light { 94 } else { 102 },
                        )?;
                    }
                }
                if tile.app.id == shell::SETTINGS_ID {
                    // Pudding.png has ~4.7% transparent outer margin on each side; bleed
                    // slightly so its visible squircle matches neighboring full-bleed icons.
                    let bleed = size * 0.047;
                    canvas.bitmap(
                        &self.visuals.pudding,
                        [
                            p(x - bleed),
                            p(y - bleed),
                            p(x + size + bleed),
                            p(y + size + bleed),
                        ],
                    );
                } else if tile.app.id == shell::OVERFLOW_ID {
                    draw_icon_plate(
                        canvas,
                        p(x),
                        p(y),
                        p(size),
                        if self.surface_light {
                            crate::graphics::IconPlate::Light
                        } else {
                            crate::graphics::IconPlate::Dark
                        },
                    )?;
                    let dot = if self.surface_light {
                        [35, 39, 48, 220]
                    } else {
                        [244, 245, 247, 235]
                    };
                    let r = p(size * 0.08).max(1.8);
                    let cy = p(y + size * 0.5);
                    for offset in [-0.24, 0.0, 0.24] {
                        let cx = p(x + size * (0.5 + offset));
                        canvas.tile([cx - r, cy - r, cx + r, cy + r], r, rgba_color(dot));
                    }
                } else if let Some(entry) = self.icons.get(&tile.app.id) {
                    if let Some(bitmap) = &entry.bitmap {
                        if tile.app.id == shell::RECYCLE_ID {
                            // Match macOS Trash: floats cleanly without a square tile behind it.
                            let ix = p(x).round();
                            let iy = p(y).round();
                            let isize = p(size).round();
                            canvas.bitmap(bitmap, [ix, iy, ix + isize, iy + isize]);
                        } else if entry.plate == crate::graphics::IconPlate::FullBleed {
                            let ix = p(x).round();
                            let iy = p(y).round();
                            let isize = p(size).round();
                            canvas.rounded_bitmap(
                                bitmap,
                                [ix, iy, ix + isize, iy + isize],
                                p(size * 0.24),
                            );
                        } else {
                            draw_icon_plate(canvas, p(x), p(y), p(size), entry.plate)?;
                            let pad = size
                                * if entry.plate == crate::graphics::IconPlate::Dark {
                                    0.15
                                } else {
                                    0.13
                                };
                            let ix = p(x + pad).round();
                            let iy = p(y + pad).round();
                            let isize = p(size - 2. * pad).round();
                            canvas.rounded_bitmap(
                                bitmap,
                                [ix, iy, ix + isize, iy + isize],
                                p(size * 0.14),
                            );
                        }
                    } else if tile.app.id != shell::RECYCLE_ID {
                        draw_icon_plate(canvas, p(x), p(y), p(size), entry.plate)?;
                    }
                } else if self
                    .icons
                    .get(&tile.app.id)
                    .is_none_or(|entry| entry.icon.0.is_invalid())
                {
                    let initials: String = tile.app.name.chars().take(1).collect();
                    let accent = if self.light {
                        [35, 39, 48, 255]
                    } else {
                        [244, 245, 247, 255]
                    };
                    canvas.text(
                        &utf16(&initials),
                        [
                            p(x + size * 0.25),
                            p(y + size * 0.1),
                            p(x + size),
                            p(y + size),
                        ],
                        rgba_color(accent),
                        false,
                    );
                }
                let attention = if tile.app.id == shell::OVERFLOW_ID {
                    self.overflow_tiles.iter().any(needs_attention)
                } else {
                    needs_attention(tile)
                };
                if attention {
                    draw_attention_dot(
                        canvas,
                        [p(x + size - 0.45), p(y + 0.65)],
                        p((size * 0.125).clamp(3.4, 5.)),
                        p(1.2),
                        dark_indicators,
                    );
                }
                draw_indicator(
                    canvas,
                    dark_indicators,
                    tile.indicator,
                    p(x + size / 2.),
                    indicator_y,
                    p(1.),
                );
            }
        }
        let mut stored = self.all_tiles.iter().filter(|tile| tile.app.in_tray);
        let tray_unread = if let Some(panel) = &mut self.tray_popup {
            let unread: HashSet<_> = stored.filter(|tile| needs_attention(tile))
                .map(|tile| tile.app.id.as_str()).collect();
            panel.update_unread(&unread)?;
            !unread.is_empty()
        } else {
            stored.any(needs_attention)
        };
        self.paint_status(media, tray_unread)?;
        if !self.popup_open()
            && let Some((text, _)) = &self.active_tip
        {
            let center = left + self.layout.width / 2.;
            let (tip_bg, tip_ink) = if self.light {
                (color(248, 250, 253, 242), color(24, 28, 36, 255))
            } else {
                (color(27, 29, 33, 235), color(244, 245, 247, 255))
            };
            self.visuals.drawing.tile(
                [p(center - 84.), p(top - 30.), p(center + 84.), p(top - 7.)],
                p(7.),
                tip_bg,
            );
            self.visuals.drawing.text(
                &utf16(text),
                [p(center - 73.), p(top - 27.), p(center + 77.), p(top - 7.)],
                tip_ink,
                true,
            );
        }
        let tray_target = self.tray_popup.as_ref().and_then(|panel| panel.drag_point())
            .and_then(|point| self.drop_slot(point, Section::Pinned));
        if let Some((_, marker)) = tray_target.or_else(|| self.drag.as_ref().and_then(|drag| drag.target)) {
            let x = left + marker;
            let shade = if self.surface_light { 25 } else { 235 };
            self.visuals.drawing.tile(
                [p(x - 1.), p(top + 12.), p(x + 1.), p(bottom - 12.)],
                p(1.),
                color(shade, shade, shade, 145),
            );
        }
        let canvas = &self.visuals.drawing;
        canvas.finish()?;
        for (index, (tile, slot)) in self.tiles.iter().zip(self.slots.iter().skip(1)).enumerate() {
            if let Some(entry) = self.icons.get(&tile.app.id)
                && entry.bitmap.is_none()
                && !self.drag.as_ref().is_some_and(|d| d.image.is_some() && d.id == tile.app.id)
            {
                let (x, y, size) = face(index + 1, slot);
                let pad = size * 0.14;
                canvas.icon(
                    entry.icon.0,
                    p(x + pad).round() as i32,
                    p(y + pad).round() as i32,
                    p(size - 2. * pad).round() as i32,
                );
            }
        }
        canvas.show(self.surface.0, origin, None)?;
        self.paint_caption(origin, media)
    }

    fn hide_caption(&mut self) {
        if let Some(caption) = &mut self.caption {
            caption.hide();
        }
        self.caption_resume = Some(Instant::now() + Duration::from_millis(180));
    }

    fn popup_open(&self) -> bool {
        self.native_popup_pending.is_some()
            || self.native_popup_visible
            || self.tray_menu.is_some()
            || self.menu.is_some()
            || self.submenu.is_some()
            || self.quick.is_some()
            || self.status_popup.is_some()
            || self.tray_popup.is_some()
            || self.preview_open()
    }

    fn poll_native_popup(&mut self, now: Instant) {
        if self.hovered.is_none()
            && self.native_popup_pending.is_none()
            && !self.native_popup_visible
        {
            return;
        }
        let native = if self.taskbar_guard.is_some() {
            // The guard exposes a transparent taskbar for the lifetime of either
            // native menu, including the transition between Start and Search.
            taskbar::primary()
                .is_some_and(|bar| unsafe { IsWindowVisible(bar).as_bool() })
        } else {
            let foreground = unsafe { GetForegroundWindow() };
            let mut class = [0u16; 48];
            let len = unsafe { GetClassNameW(foreground, &mut class) }.max(0) as usize;
            let class = &class[..len];
            if class
                .iter()
                .copied()
                .eq("Windows.UI.Core.CoreWindow".encode_utf16())
            {
                shell::start_foreground()
            } else if class.iter().copied().eq("Shell_TrayWnd".encode_utf16()) {
                crate::quick_link::popup(foreground).is_some()
            } else {
                false
            }
        };
        if native || self.native_popup_pending.is_some_and(|until| now >= until) {
            self.native_popup_pending = None;
        }
        self.native_popup_visible = native;
    }

    fn paint_caption(&mut self, origin: POINT, media: &Media) -> Result<()> {
        let popup_open = self.popup_open();
        let slot = self.hovered.filter(|(index, _)| {
            self.context_press.is_none()
                && self.entrance.is_none()
                && self.caption_resume.is_none()
                && !popup_open
                && (*index == 0
                    || self.preview_suppressed_slot == Some(*index)
                    || !self.can_preview(*index, media))
        });
        let Some((index, _)) = slot else {
            if let Some(caption) = &mut self.caption {
                if popup_open {
                    caption.hide();
                } else {
                    caption.begin_hide();
                }
            }
            return Ok(());
        };
        let name = if index == 0 {
            String::from("开始")
        } else {
            let tile = &self.tiles[index - 1];
            let mut name = tile.app.name.clone();
            if tile.app.id == shell::RECYCLE_ID {
                if let Some(items) = self
                    .icons
                    .get(shell::RECYCLE_ID)
                    .map(|entry| entry.source.as_str())
                    && items != "0"
                {
                    name.push_str(&format!(" · {items} 个项目"));
                }
            } else {
                let count = tile.windows.len();
                let minimized = count > 0
                    && tile
                        .windows
                        .iter()
                        .all(|window| unsafe { IsIconic(window.handle).as_bool() });
                if minimized && count > 1 {
                    name.push_str(&format!(" · {count} 个已最小化窗口"));
                } else if minimized
                    || (tile.app.id == shell::SETTINGS_ID && tile.indicator == Indicator::Minimized)
                {
                    name.push_str(" · 已最小化");
                } else if count > 1 {
                    name.push_str(&format!(" · {count} 个窗口"));
                } else if tile.indicator == Indicator::Background {
                    name.push_str(" · 后台运行");
                }
            }
            name
        };
        let slot = self.slots[index];
        let center = origin.x
            + ((self.position.left + slot.left + slot.size / 2.) * self.scale).round() as i32;
        let top = origin.y + ((self.position.top + slot.top - 33.) * self.scale).round() as i32;
        let scale = self.scale as f32;
        if self.caption.is_none() {
            self.caption = Some(HoverCaption::new(self.instance, scale)?);
        }
        let caption = self.caption.as_mut().unwrap();
        let animate =
            caption.origin.is_none() && Self::animations_enabled() || caption.revealed.is_some();
        caption.show(name, self.work, center, top, scale, self.light, animate)
    }

    fn status_feedback(&self, pressed: bool, hovered: bool) -> D2D1_COLOR_F {
        let light = self.surface_light;
        let shade = if light { 0 } else { 255 };
        let alpha = match (light, pressed, hovered) {
            (true, true, _) => 30,
            (false, true, _) => 38,
            (true, false, true) => 18,
            (false, false, true) => 26,
            (true, false, false) => 22,
            (false, false, false) => 32,
        };
        color(shade, shade, shade, alpha)
    }

    fn paint_status(&self, media: &Media, tray_unread: bool) -> Result<()> {
        let p = |number| (number * self.scale) as f32;
        let visuals = &self.visuals;
        let canvas = &visuals.drawing;
        let center_y = self.position.top + self.layout.content_center();
        let mut x = self.strip_left();
        let selected = if self.quick.is_some() {
            Some(Control::Quick)
        } else if self.tray_popup.is_some() || self.drag.as_ref().is_some_and(|drag| drag.over_tray) {
            Some(Control::Tray)
        } else {
            self.status_popup.as_ref().map(|panel| match panel.kind() {
                StatusKind::Calendar => Control::Calendar,
                StatusKind::Notices => Control::Notices,
            })
        };
        for control in [
            selected.filter(|control| Some(*control) != self.control_hover),
            self.control_hover,
        ]
        .into_iter()
        .flatten()
        {
            let offset = if self.has_music { MUSIC_WIDTH } else { 0. };
            let status = offset + TRAY_WIDTH;
            let bell = self.settings.preferences.show_notification_bell;
            let (left, right, height) = match control {
                Control::Music(MusicCommand::Previous) => (142., 166., 15.),
                Control::Music(MusicCommand::Toggle) => (166., 194., 15.),
                Control::Music(MusicCommand::Next) => (194., 218., 15.),
                Control::Tray => (
                    offset + TRAY_BUTTON_LEFT,
                    offset + TRAY_BUTTON_LEFT + STATUS_BUTTON_SIZE,
                    STATUS_BUTTON_SIZE / 2.,
                ),
                Control::Input => (
                    status + INPUT_BUTTON_LEFT,
                    status + INPUT_BUTTON_RIGHT,
                    STATUS_BUTTON_SIZE / 2.,
                ),
                Control::Quick => (status + 38., status + 93., 15.),
                Control::Notices => (status + 97., status + 127., 15.),
                Control::Calendar => {
                    let start = status + if bell { 134. } else { 100. };
                    (start, start + 76., 18.)
                }
                Control::ShowDesktop => continue,
            };
            canvas.tile(
                [
                    p(x + left),
                    p(center_y - height),
                    p(x + right),
                    p(center_y + height),
                ],
                p(7.),
                self.status_feedback(
                    self.pressed == Some(Press::Control(control)),
                    self.control_hover == Some(control),
                ),
            );
        }
        let ink_light = self.surface_light;
        let ink = rgba_color(if ink_light {
            [28, 32, 42, 255]
        } else {
            [238, 240, 244, 255]
        });
        let divide = |x| -> Result<()> {
            draw_feathered_divider(
                canvas,
                p(x + 0.5),
                p(center_y - 10.),
                p(center_y + 10.),
                p(1.),
                ink_light,
                48,
            )
        };
        let glyph = |shape: &Glyph, x, size, stroke| {
            shape.draw(canvas, [p(x), p(center_y)], p(size), ink, p(stroke))
        };
        if self.has_music {
            divide(x)?;
            let art_x = x + 10.;
            let art_bg = if ink_light {
                color(0, 0, 0, 18)
            } else {
                color(255, 255, 255, 35)
            };
            canvas.tile(
                [
                    p(art_x),
                    p(center_y - 12.5),
                    p(art_x + 25.),
                    p(center_y + 12.5),
                ],
                p(5.),
                art_bg,
            );
            if let Some(cover) = &self.music_cover {
                canvas.rounded_bitmap(
                    cover,
                    [
                        p(art_x),
                        p(center_y - 12.5),
                        p(art_x + 25.),
                        p(center_y + 12.5),
                    ],
                    p(5.),
                );
            } else {
                glyph(&visuals.music, art_x + 12.5, 12., 1.25);
            }
            let caption = String::from_utf16_lossy(&media.title);
            let title = if caption.is_empty() {
                media.player.as_ref().map_or("", media_control::Player::id)
            } else {
                caption.as_str()
            };
            let (title, artist) = self
                .music_track
                .as_ref()
                .filter(|track| {
                    !track.title.trim().is_empty()
                        && (!matches!(media.player, Some(media_control::Player::NetEase(_)))
                            || title.rsplit_once(" - ")
                                .is_none_or(|(caption, _)| caption.trim() == track.title.trim()))
                })
                .map_or_else(
                    || title.rsplit_once(" - ").unwrap_or((title, "")),
                    |track| (track.title.as_str(), track.artist.as_str()),
                );
            let labels = art_x + 32.;
            let music_title_ink = if ink_light {
                color(24, 28, 36, 255)
            } else {
                color(244, 245, 248, 255)
            };
            let artist = artist.trim();
            let title_bottom = if artist.is_empty() { 13.5 } else { 0.5 };
            canvas.formatted_text(
                &utf16(title),
                [
                    p(labels),
                    p(center_y - 13.5),
                    p(labels + 96.),
                    p(center_y + title_bottom),
                ],
                music_title_ink,
                &visuals.title_font,
            );
            if !artist.is_empty() {
                let music_artist_ink = if ink_light {
                    color(76, 84, 100, 235)
                } else {
                    color(202, 206, 216, 235)
                };
                canvas.formatted_text(
                    &utf16(artist),
                    [
                        p(labels),
                        p(center_y + 0.5),
                        p(labels + 96.),
                        p(center_y + 13.5),
                    ],
                    music_artist_ink,
                    &visuals.artist_font,
                );
            }
            glyph(&visuals.previous, labels + 112., 12., 0.);
            glyph(
                if self.music_playing(media) {
                    &visuals.pause
                } else {
                    &visuals.play
                },
                labels + 138.,
                14.,
                0.,
            );
            glyph(&visuals.next, labels + 164., 12., 0.);
            x += MUSIC_WIDTH;
        }
        divide(x)?;
        let cx = p(x + TRAY_BUTTON_LEFT + STATUS_BUTTON_SIZE / 2.);
        let cy = p(center_y);
        canvas.line([cx - p(5.), cy + p(2.5)], [cx, cy - p(2.5)], p(1.4), ink);
        canvas.line([cx, cy - p(2.5)], [cx + p(5.), cy + p(2.5)], p(1.4), ink);
        if tray_unread {
            draw_attention_dot(canvas, [cx + p(7.), cy - p(6.)], p(3.2), p(1.), ink_light);
        }
        x += TRAY_WIDTH;
        let input_left = x + INPUT_BUTTON_LEFT;
        let input_right = x + INPUT_BUTTON_RIGHT;
        if self.status.input.is_empty() {
            glyph(&visuals.input, (input_left + input_right) / 2., 14.75, 0.);
        } else {
            canvas.formatted_text(
                &utf16(self.status.input),
                [
                    p(input_left),
                    p(center_y - 10.),
                    p(input_right),
                    p(center_y + 10.),
                ],
                ink,
                &visuals.input_font,
            );
        }
        x += 38.;
        glyph(
            match self.status.network {
                Network::Offline => &visuals.offline,
                Network::Wifi => &visuals.wifi,
                Network::Ethernet => &visuals.ethernet,
            },
            x + 16.5,
            14.75,
            1.25,
        );
        glyph(
            if self.status.muted {
                &visuals.muted
            } else {
                &visuals.volume
            },
            x + 38.5,
            14.75,
            1.25,
        );
        x += 55.;
        if self.settings.preferences.show_notification_bell {
            glyph(&visuals.bell, x + 19., 11., 1.25);
            x += BELL_WIDTH;
        }
        x += 7.;
        let time_ink = if ink_light {
            [24, 28, 36, 255]
        } else {
            [242, 244, 248, 255]
        };
        let date_ink = if ink_light {
            [78, 86, 102, 240]
        } else {
            [202, 206, 216, 235]
        };
        canvas.formatted_text(
            &utf16(&self.status.time),
            [p(x), p(center_y - 14.5), p(x + 76.), p(center_y + 0.5)],
            rgba_color(time_ink),
            &visuals.clock_font,
        );
        canvas.formatted_text(
            &utf16(&self.status.date),
            [p(x), p(center_y + 0.5), p(x + 76.), p(center_y + 14.5)],
            rgba_color(date_ink),
            &visuals.date_font,
        );
        // Far-right "Show Desktop" sliver hairline (Win+D): ultra-thin 1px feathered line.
        let desktop_cx = x + 93.;
        draw_feathered_divider(
            canvas,
            p(desktop_cx),
            p(center_y - 11.),
            p(center_y + 11.),
            p(1.),
            ink_light,
            58,
        )?;
        Ok(())
    }

    fn paint_wave(&mut self) -> Result<()> {
        let origin = self.animated_origin();
        let (wave_x, wave_w) = self.wave_span();
        let x = (wave_x * self.scale).round() as i32;
        let edge = (self.position.top * self.scale).round() as i32;
        let height = (MUSIC_WAVE_HEIGHT * self.scale).round() as i32;
        let width = (wave_w * self.scale).round() as i32;
        let region = RECT {
            left: x,
            top: edge - height,
            right: x + width,
            bottom: edge,
        };
        let style = self.settings.preferences.wave_style;
        let light = self.light;
        let wave = self.wave;
        let peaks = self.wave_peaks;
        let phase = self.wave_phase;
        let accent = self
            .settings
            .preferences
            .wave_color_from_cover
            .then_some(self.music_accent)
            .flatten();
        let canvas = &mut self.visuals.drawing;
        canvas.begin(Some(region), color(0, 0, 0, 0))?;
        draw_wave(
            canvas,
            0.,
            0.,
            width as f32,
            height as f32,
            wave,
            peaks,
            phase,
            style,
            light,
            accent,
        )?;
        canvas.finish()?;
        canvas.show(self.surface.0, origin, Some(&region))
    }
}

fn strip_width(bell: bool, music: bool) -> f64 {
    BASE_STRIP_WIDTH + if bell { BELL_WIDTH } else { 0. } + if music { MUSIC_WIDTH } else { 0. }
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn start_mark(canvas: &Drawing) -> Result<ID2D1PathGeometry> {
    let mark = canvas.geometry()?;
    // The outer edges share the same perspective across the open gutters.
    let panes = [
        [(7., 13.5), (21.5, 10.7), (21.5, 22.5), (7., 22.5)],
        [(24.5, 10.1), (41., 7.), (41., 22.5), (24.5, 22.5)],
        [(7., 25.5), (21.5, 25.5), (21.5, 37.3), (7., 34.5)],
        [(24.5, 25.5), (41., 25.5), (41., 41.), (24.5, 37.9)],
    ];
    let point = |(x, y)| Vector2 { X: x, Y: y };
    unsafe {
        let sink = mark.Open()?;
        for [first, second, third, last] in panes {
            sink.BeginFigure(point(first), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&[point(second), point(third), point(last)]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        }
        sink.Close()?;
    }
    Ok(mark)
}

fn draw_start(
    canvas: &Drawing,
    _mark: &ID2D1PathGeometry,
    left: f32,
    top: f32,
    size: f32,
) -> Result<()> {
    // Match native Windows 11 Start button proportions & diagonal blue gradient,
    // with soft rounded pane corners to harmonize with the macOS-style Dock.
    let inset = size * 0.03;
    let left = left + inset;
    let top = top + inset;
    let size = size - 2. * inset;
    let gap = (size * 0.055).max(1.2);
    let pane = (size - gap) * 0.5;
    let pr = (pane * 0.18).max(1.5);
    let gradient = canvas.gradient_between(
        [left, top],
        [left + size, top + size],
        &[
            (0., [114, 224, 255, 255]),
            (0.5, [48, 174, 250, 255]),
            (1., [8, 122, 224, 255]),
        ],
    )?;
    for (row, col) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        let px = left + col as f32 * (pane + gap);
        let py = top + row as f32 * (pane + gap);
        canvas.fill_gradient([px, py, px + pane, py + pane], pr, &gradient);
    }
    Ok(())
}

fn draw_icon_plate(
    canvas: &Drawing,
    x: f32,
    y: f32,
    size: f32,
    plate: crate::graphics::IconPlate,
) -> Result<()> {
    let r = size * 0.24;
    match plate {
        crate::graphics::IconPlate::Dark => {
            let fill = canvas.gradient(
                y,
                y + size,
                &[(0., [44, 48, 58, 255]), (1., [22, 25, 32, 255])],
            )?;
            canvas.fill_gradient([x, y, x + size, y + size], r, &fill);
            let rim = canvas.gradient(
                y,
                y + size,
                &[(0., [255, 255, 255, 68]), (1., [255, 255, 255, 16])],
            )?;
            canvas.outline(
                [x + 0.5, y + 0.5, x + size - 0.5, y + size - 0.5],
                (r - 0.5).max(0.),
                1.,
                &rim,
            );
        }
        _ => {
            canvas.tile([x, y, x + size, y + size], r, color(255, 255, 255, 255));
        }
    }
    Ok(())
}

fn luma([r, g, b]: [u8; 3]) -> f32 {
    0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)
}

fn dock_luma_at(samples: &[[u8; 3]; BACKDROP_SAMPLE_STOPS.len()], fraction: f64) -> f32 {
    let x = fraction as f32;
    let right = BACKDROP_SAMPLE_STOPS.partition_point(|&stop| stop < x);
    if right == 0 || right == samples.len() {
        return luma(samples[right.min(samples.len() - 1)]);
    }
    let left = right - 1;
    let blend = (x - BACKDROP_SAMPLE_STOPS[left]) / (BACKDROP_SAMPLE_STOPS[right] - BACKDROP_SAMPLE_STOPS[left]);
    luma(samples[left]) * (1. - blend) + luma(samples[right]) * blend
}

fn rim_highlight(rgb: [u8; 3], light: bool) -> [u8; 4] {
    let (gain, lift, chroma, alpha) = if light {
        (1.43, 43., 2.12, 220)
    } else {
        (1.13, 26., 1.72, 190)
    };
    let average = luma(rgb);
    let brightness = average * gain + lift;
    let [r, g, b] = rgb.map(|channel| {
        (brightness + (f32::from(channel) - average) * chroma)
            .round()
            .clamp(0., 255.) as u8
    });
    [r, g, b, alpha]
}

fn draw_dock_rim(
    canvas: &Drawing,
    [left, top, right, bottom]: [f32; 4],
    radius: f32,
    samples: [[u8; 3]; BACKDROP_SAMPLE_STOPS.len()],
    light: bool,
) -> Result<()> {
    let side = if light { 95 } else { 115 };
    let outline = canvas.gradient(
        top,
        bottom,
        &[
            (0., [243, 255, 249, 20]),
            (0.29, [0, 5, 4, side]),
            (0.71, [0, 5, 4, side]),
            (1., [230, 250, 240, 15]),
        ],
    )?;
    canvas.outline(
        [left + 0.5, top + 0.5, right - 0.5, bottom - 0.5],
        (radius - 0.5).max(0.),
        1.,
        &outline,
    );

    // The two straight edges catch the surrounding colors, with dimmer curved ends.
    let highlights = samples.map(|rgb| rim_highlight(rgb, light));
    let start = left + radius;
    let end = right - radius;
    if start < end {
        let first = highlights[0];
        let last = highlights[highlights.len() - 1];
        let mut stops = Vec::with_capacity(highlights.len() + 2);
        stops.push((0., [first[0], first[1], first[2], 0]));
        stops.extend(BACKDROP_SAMPLE_STOPS.into_iter().zip(highlights));
        stops.push((1., [last[0], last[1], last[2], 0]));
        let highlight = canvas.gradient_between([start, top], [end, top], &stops)?;
        let edge = 1.15;
        canvas.fill_gradient([start, top, end, top + edge], 0., &highlight);
        canvas.fill_gradient([start, bottom - edge, end, bottom], 0., &highlight);
        unsafe { highlight.SetOpacity(0.24) };
        canvas.fill_gradient([start, top + edge, end, top + edge + 1.], 0., &highlight);
        canvas.fill_gradient(
            [start, bottom - edge - 1., end, bottom - edge],
            0.,
            &highlight,
        );
    }
    Ok(())
}

fn draw_feathered_divider(
    canvas: &Drawing,
    x: f32,
    top_y: f32,
    bot_y: f32,
    scale: f32,
    ink_light: bool,
    alpha: u8,
) -> Result<()> {
    let rgb = if ink_light { [35, 39, 48] } else { [255, 255, 255] };
    let grad = canvas.gradient(
        top_y,
        bot_y,
        &[
            (0., [rgb[0], rgb[1], rgb[2], 0]),
            (0.3, [rgb[0], rgb[1], rgb[2], alpha]),
            (0.7, [rgb[0], rgb[1], rgb[2], alpha]),
            (1., [rgb[0], rgb[1], rgb[2], 0]),
        ],
    )?;
    let half = (0.5 * scale).max(0.5);
    canvas.fill_gradient([x - half, top_y, x + half, bot_y], half, &grad);
    Ok(())
}

fn draw_indicator(canvas: &Drawing, light: bool, indicator: Indicator, x: f32, y: f32, scale: f32) {
    let (width, height, color) = match (indicator, light) {
        (Indicator::Closed, _) => return,
        (Indicator::Background, false) => (3., 3., [199, 219, 208, 155]),
        (Indicator::Background, true) => (3., 3., [23, 32, 28, 155]),
        (Indicator::Minimized, false) => (3.5, 3.5, [213, 236, 222, 170]),
        (Indicator::Minimized, true) => (3.5, 3.5, [17, 26, 22, 180]),
        (Indicator::Open, false) => (4., 4., [225, 246, 234, 235]),
        (Indicator::Open, true) => (4., 4., [6, 17, 12, 240]),
        (Indicator::Active, false) => (8., 3., [234, 251, 241, 255]),
        (Indicator::Active, true) => (8., 3., [5, 16, 11, 255]),
    };
    let width = width * scale / 2.;
    let height = height * scale / 2.;
    canvas.tile(
        [x - width, y - height, x + width, y + height],
        height,
        rgba_color(color),
    );
}

fn expand_symmetric(bands: [f32; BANDS]) -> [f32; 32] {
    // Arrange bands symmetrically from center outward with a smooth sine bell
    // envelope so both ends melt seamlessly into 0 at the Dock rim (no steep cliffs).
    let mut out = [0.0f32; 32];
    for i in 0..32 {
        let t = (i as f32 + 0.5) / 32.0; // 0..1 left to right
        let dist = (t - 0.5).abs() * 2.0; // 0 at center, 1 at edges
        let band_pos = (dist * (BANDS - 1) as f32).clamp(0., (BANDS - 1) as f32);
        let lo = band_pos.floor() as usize;
        let hi = (lo + 1).min(BANDS - 1);
        let frac = band_pos - lo as f32;
        let value = bands[lo] * (1. - frac) + bands[hi] * frac;
        let s = (std::f32::consts::PI * t).sin();
        let envelope = s * s; // Hann window: zero slope at both ends for seamless tangential fusion.
        out[i] = (value * envelope).clamp(0., 1.);
    }
    out
}

fn wave_palette(light: bool, accent: Option<[u8; 3]>) -> [u8; 3] {
    // The visualizer floats over the desktop wallpaper (outside the Dock), so it
    // should always read as luminous frosted light rather than dark ink—even in Light Mode.
    let Some([r, g, b]) = accent else {
        return if light { [248, 251, 255] } else { [255, 255, 255] };
    };
    let (rf, gf, bf) = (r as f32, g as f32, b as f32);
    let max = rf.max(gf).max(bf).max(1.);
    let boost = (232. / max).max(1.);
    let white_mix = if light { 0.25 } else { 0.35 };
    let mix = |c: f32| {
        ((c * boost).min(255.) * (1. - white_mix) + 255. * white_mix).clamp(0., 255.) as u8
    };
    [mix(rf), mix(gf), mix(bf)]
}

fn draw_wave(
    canvas: &Drawing,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    levels: [f32; BANDS],
    peaks: [f32; BANDS],
    phase: f32,
    style: u8,
    light: bool,
    accent: Option<[u8; 3]>,
) -> Result<()> {
    let active = levels.iter().any(|&v| v > 0.) || peaks.iter().any(|&v| v > 0.);
    if !active {
        return Ok(());
    }
    let scale = (height / MUSIC_WAVE_HEIGHT as f32).max(0.5);
    let bars = expand_symmetric(levels);
    let peak_bars = expand_symmetric(peaks);
    let bottom = y + height;
    let rgb = wave_palette(light, accent);
    let tint = |alpha: u8| [rgb[0], rgb[1], rgb[2], alpha];
    match style {
        // Style 0: 频谱柱 — 32 slender frosted-glass bars rising cleanly above the Dock rim
        0 => {
            let pad = 6. * scale;
            let inner_w = (width - 2. * pad).max(32.);
            let count = bars.len() as f32;
            let slot = inner_w / count;
            let gap = (slot * 0.44).max(2. * scale);
            let bar_w = (slot - gap).clamp(2.2 * scale, 5.2 * scale);
            let radius = bar_w * 0.5;
            let stops = if light {
                [
                    (0., tint(168)),
                    (0.55, tint(96)),
                    (0.88, tint(22)),
                    (1., tint(0)),
                ]
            } else {
                [
                    (0., tint(205)),
                    (0.55, tint(118)),
                    (0.88, tint(26)),
                    (1., tint(0)),
                ]
            };
            let brush = canvas.gradient(y, bottom, &stops)?;
            let max_h = (height - 2. * scale).max(2.);
            canvas.clip([x, y, x + width, bottom]);
            for (i, &level) in bars.iter().enumerate() {
                if level <= 0.01 {
                    continue;
                }
                let bar_h = (level * max_h).max(2. * scale);
                let left = x + pad + i as f32 * slot + (slot - bar_w) * 0.5;
                let top = bottom - bar_h;
                canvas.fill_gradient([left, top, left + bar_w, bottom + radius], radius, &brush);
            }
            canvas.unclip();
        }
        // Style 1: 双层波浪 — Live frosted wave + lagging echo mist wave
        1 => {
            let max_h = (bottom - y - 2.5 * scale).max(2.);
            let smooth = |src: &[f32; 32]| -> [f32; 32] {
                let mut dst = [0.0f32; 32];
                for i in 0..32usize {
                    let prev = src[i.saturating_sub(1)];
                    let curr = src[i];
                    let next = src[(i + 1).min(31)];
                    dst[i] = (prev * 0.25 + curr * 0.5 + next * 0.25).clamp(0., 1.);
                }
                dst
            };
            let build_wave = |samples: &[f32; 32]| -> Result<(ID2D1PathGeometry, ID2D1PathGeometry)> {
                let mut pts = Vec::with_capacity(samples.len() + 2);
                pts.push(Vector2 { X: x, Y: bottom });
                for (i, &level) in samples.iter().enumerate() {
                    let t = (i as f32 + 0.5) / samples.len() as f32;
                    pts.push(Vector2 {
                        X: x + t * width,
                        Y: bottom - level * max_h,
                    });
                }
                pts.push(Vector2 {
                    X: x + width,
                    Y: bottom,
                });
                let fill_shape = canvas.geometry()?;
                let stroke_shape = canvas.geometry()?;
                unsafe {
                    let fill_sink = fill_shape.Open()?;
                    let stroke_sink = stroke_shape.Open()?;
                    fill_sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
                    stroke_sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
                    for pair in pts.windows(2) {
                        let [from, to] = [pair[0], pair[1]];
                        let tangent = (to.X - from.X) * 0.48;
                        let seg = D2D1_BEZIER_SEGMENT {
                            point1: Vector2 {
                                X: from.X + tangent,
                                Y: from.Y,
                            },
                            point2: Vector2 {
                                X: to.X - tangent,
                                Y: to.Y,
                            },
                            point3: to,
                        };
                        fill_sink.AddBezier(&seg);
                        stroke_sink.AddBezier(&seg);
                    }
                    fill_sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    stroke_sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    fill_sink.Close()?;
                    stroke_sink.Close()?;
                }
                Ok((fill_shape, stroke_shape))
            };
            canvas.clip([x, y, x + width, bottom]);
            let live = smooth(&bars);
            let echo = smooth(&smooth(&peak_bars));
            let (back_fill, back_stroke) = build_wave(&echo)?;
            let back_stops = [
                (0., tint(84)),
                (0.55, tint(36)),
                (0.85, tint(10)),
                (1., tint(0)),
            ];
            let back_brush = canvas.gradient(y, bottom, &back_stops)?;
            canvas.fill_geometry(&back_fill, &back_brush);
            let back_stroke_brush = canvas.gradient_between(
                [x, 0.],
                [x + width, 0.],
                &[
                    (0., tint(0)),
                    (0.24, tint(42)),
                    (0.76, tint(42)),
                    (1., tint(0)),
                ],
            )?;
            canvas.stroke_geometry(&back_stroke, &back_stroke_brush, 1.0);
            let (fill_shape, stroke_shape) = build_wave(&live)?;
            let stops = [
                (0., tint(152)),
                (0.5, tint(72)),
                (0.84, tint(18)),
                (1., tint(0)),
            ];
            let brush = canvas.gradient(y, bottom, &stops)?;
            canvas.fill_geometry(&fill_shape, &brush);
            let stroke_brush = canvas.gradient_between(
                [x, 0.],
                [x + width, 0.],
                &[
                    (0., tint(0)),
                    (0.24, tint(76)),
                    (0.76, tint(76)),
                    (1., tint(0)),
                ],
            )?;
            canvas.stroke_geometry(&stroke_shape, &stroke_brush, 1.0);
            canvas.unclip();
        }
        // Style 2: 极光光晕 — 5 soft breathing radial ambient glows clipped strictly above the Dock rim
        2 => {
            canvas.clip([x, y, x + width, bottom]);
            let avg = |slice: &[f32]| slice.iter().sum::<f32>() / slice.len() as f32;
            let bass = avg(&levels[0..4]);
            let mid_lo = avg(&levels[4..8]);
            let mid_hi = avg(&levels[8..12]);
            let treble = avg(&levels[12..BANDS]);
            let orbs = [
                (0.18 + 0.03 * (phase * 0.7).sin(), treble * 0.85 + mid_hi * 0.35, 0.20),
                (0.35 + 0.035 * (phase * 0.9 + 1.2).cos(), mid_lo * 0.8 + bass * 0.3, 0.24),
                (0.50 + 0.025 * (phase * 0.6 + 2.4).sin(), bass * 0.95 + mid_lo * 0.2, 0.28),
                (0.66 + 0.035 * (phase * 0.85 + 3.6).cos(), mid_hi * 0.8 + bass * 0.3, 0.24),
                (0.82 + 0.03 * (phase * 0.75 + 4.8).sin(), treble * 0.85 + mid_hi * 0.35, 0.20),
            ];
            let max_alpha = 152.0f32;
            for (pos, energy, rx_ratio) in orbs {
                let e = energy.clamp(0., 1.);
                if e <= 0.015 {
                    continue;
                }
                let cx = x + pos * width;
                let rx = width * rx_ratio * (0.78 + 0.38 * e);
                let ry = height * (0.42 + 0.68 * e);
                let a0 = (max_alpha * e).round().clamp(0., 255.) as u8;
                let a1 = (a0 as f32 * 0.42).round() as u8;
                canvas.radial_glow(
                    [cx, bottom],
                    rx,
                    ry,
                    &[(0., tint(a0)), (0.52, tint(a1)), (1., tint(0))],
                )?;
            }
            canvas.unclip();
        }
        // Style 3: 点阵星光 — 32-column Hi-Fi dot matrix with gentle peak dot
        3 => {
            canvas.clip([x, y, x + width, bottom]);
            let pad = 6. * scale;
            let inner_w = (width - 2. * pad).max(32.);
            let count = bars.len() as f32;
            let slot = inner_w / count;
            let rows = 5usize;
            let row_step = (height - 3. * scale) / rows as f32;
            let dot_r = (slot * 0.24).clamp(1.2 * scale, 2.0 * scale);
            let max_alpha = 215.0f32;
            for (i, (&level, &peak)) in bars.iter().zip(peak_bars.iter()).enumerate() {
                let cx = x + pad + (i as f32 + 0.5) * slot;
                let lit = level * rows as f32;
                for row in 0..rows {
                    let frac = (lit - row as f32).clamp(0., 1.);
                    if frac <= 0.04 {
                        continue;
                    }
                    let cy = bottom - (row as f32 + 0.55) * row_step;
                    let height_fade = 0.45 + 0.55 * ((row + 1) as f32 / rows as f32);
                    let alpha = (max_alpha * frac * height_fade).round().clamp(0., 255.) as u8;
                    canvas.tile(
                        [cx - dot_r, cy - dot_r, cx + dot_r, cy + dot_r],
                        dot_r,
                        rgba_color(tint(alpha)),
                    );
                }
                let peak_row = ((peak * rows as f32).floor() as usize).min(rows - 1);
                if peak > 0.08 && (peak_row as f32) >= lit {
                    let cy = bottom - (peak_row as f32 + 0.55) * row_step;
                    let r = dot_r * 0.82;
                    canvas.tile(
                        [cx - r, cy - r, cx + r, cy + r],
                        r,
                        rgba_color(tint(155)),
                    );
                }
            }
            canvas.unclip();
        }
        // Style 4: 声波光丝 — 3 interlaced silk harmonic threads
        4 => {
            canvas.clip([x, y, x + width, bottom]);
            let avg = |slice: &[f32]| slice.iter().sum::<f32>() / slice.len() as f32;
            let bass = avg(&levels[0..4]);
            let mid = avg(&levels[4..10]);
            let treble = avg(&levels[10..BANDS]);
            let threads = [
                (bass, 2.2f32, 0.0f32, 205u8, 1.45 * scale),
                (mid, 3.6f32, 1.9f32, 158u8, 1.15 * scale),
                (treble, 5.2f32, 3.8f32, 120u8, 0.95 * scale),
            ];
            let max_h = (height - 3. * scale).max(2.);
            let steps = 40usize;
            for (energy, freq, offset, alpha, stroke_w) in threads {
                if energy <= 0.01 {
                    continue;
                }
                let shape = canvas.geometry()?;
                unsafe {
                    let sink = shape.Open()?;
                    let mut pts = Vec::with_capacity(steps + 1);
                    for s in 0..=steps {
                        let t = s as f32 / steps as f32;
                        let env = (std::f32::consts::PI * t).sin();
                        let env = env * env;
                        let carrier = (t * freq * std::f32::consts::TAU + phase * 1.4 + offset)
                            .sin()
                            * 0.5
                            + 0.5;
                        let h = env * energy * (0.35 + 0.65 * carrier) * max_h;
                        pts.push(Vector2 {
                            X: x + t * width,
                            Y: bottom - h - 0.5,
                        });
                    }
                    sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
                    for pair in pts.windows(2) {
                        let [from, to] = [pair[0], pair[1]];
                        let tangent = (to.X - from.X) * 0.45;
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                            point1: Vector2 {
                                X: from.X + tangent,
                                Y: from.Y,
                            },
                            point2: Vector2 {
                                X: to.X - tangent,
                                Y: to.Y,
                            },
                            point3: to,
                        });
                    }
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                }
                let brush = canvas.gradient_between(
                    [x, 0.],
                    [x + width, 0.],
                    &[
                        (0., tint(0)),
                        (0.18, tint(alpha)),
                        (0.82, tint(alpha)),
                        (1., tint(0)),
                    ],
                )?;
                canvas.stroke_geometry(&shape, &brush, stroke_w);
            }
            canvas.unclip();
        }
        // Style 5: 悬浮音符 — 32 slender floating capsules levitating above the Dock rim
        5 => {
            canvas.clip([x, y, x + width, bottom]);
            let pad = 6. * scale;
            let inner_w = (width - 2. * pad).max(32.);
            let count = bars.len() as f32;
            let slot = inner_w / count;
            let gap = (slot * 0.46).max(2. * scale);
            let bar_w = (slot - gap).clamp(2.0 * scale, 4.6 * scale);
            let radius = bar_w * 0.5;
            let lift_base = 2.5 * scale;
            let travel = (height - lift_base - bar_w - 2. * scale).max(2.);
            for (i, &level) in bars.iter().enumerate() {
                if level <= 0.015 {
                    continue;
                }
                let cap_h = (bar_w + level * 6.5 * scale).min(height - lift_base - 1. * scale);
                let cy = bottom - lift_base - cap_h * 0.5 - level * travel * 0.62;
                let left = x + pad + i as f32 * slot + (slot - bar_w) * 0.5;
                let top = (cy - cap_h * 0.5).max(y + 1. * scale);
                let bot = (top + cap_h).min(bottom - 1.5 * scale);
                if bot <= top {
                    continue;
                }
                let alpha = (210. * (0.35 + 0.65 * level)).round().clamp(0., 255.) as u8;
                canvas.tile([left, top, left + bar_w, bot], radius, rgba_color(tint(alpha)));
            }
            canvas.unclip();
        }
        // Style 6: 光轨流萤 — 14 luminous drifting firefly particles dancing with music energy
        6 => {
            canvas.clip([x, y, x + width, bottom]);
            let count = 14usize;
            for i in 0..count {
                let seed = i as f32;
                // Smooth continuous horizontal drift with edge fade-in/out.
                let speed = 0.08 + (i % 4) as f32 * 0.025;
                let dir = if i % 2 == 0 { 1. } else { -1. };
                let u = ((seed / count as f32) + dir * phase * speed / std::f32::consts::TAU)
                    .rem_euclid(1.);
                let edge = (std::f32::consts::PI * u).sin();
                let band = levels[(i * 3) % BANDS];
                let peak = peaks[(i * 3) % BANDS];
                let energy = (band * 0.7 + peak * 0.3).clamp(0., 1.);
                if energy <= 0.02 || edge <= 0.05 {
                    continue;
                }
                let halo_r = (3.4 + 4.4 * energy) * scale;
                let core_r = (1.1 + 1.1 * energy) * scale;
                let bob = ((phase * (1.2 + (i % 3) as f32 * 0.35) + seed * 1.7).sin() * 0.5 + 0.5)
                    * 0.35;
                let lift = (0.15 + energy * 0.65 + bob * energy).min(0.95);
                let cx = x + u * width;
                let min_cy = y + halo_r + 1. * scale;
                let max_cy = (bottom - core_r - 1.5 * scale).max(min_cy);
                let cy = (max_cy - lift * (max_cy - min_cy)).clamp(min_cy, max_cy);
                let halo_a = (125. * energy * edge).round().clamp(0., 255.) as u8;
                let core_a = (235. * (0.35 + 0.65 * energy) * edge)
                    .round()
                    .clamp(0., 255.) as u8;
                canvas.radial_glow(
                    [cx, cy],
                    halo_r * 1.35,
                    halo_r,
                    &[(0., tint(halo_a)), (0.5, tint(halo_a / 3)), (1., tint(0))],
                )?;
                canvas.tile(
                    [cx - core_r, cy - core_r, cx + core_r, cy + core_r],
                    core_r,
                    rgba_color(tint(core_a)),
                );
            }
            canvas.unclip();
        }
        // Style 7: 星环脉冲 — Concentric luminous ripple arcs radiating from center on the beat
        _ => {
            canvas.clip([x, y, x + width, bottom]);
            let avg = |slice: &[f32]| slice.iter().sum::<f32>() / slice.len() as f32;
            let bass = avg(&levels[0..4]);
            let mid = avg(&levels[4..10]);
            let treble = avg(&levels[10..BANDS]);
            let total = (bass * 0.5 + mid * 0.35 + treble * 0.15).clamp(0., 1.);
            let cx = x + width * 0.5;
            if total > 0.02 {
                // Soft core glow at the center of the ripple.
                let core_a = (135. * total).round().clamp(0., 255.) as u8;
                canvas.radial_glow(
                    [cx, bottom],
                    width * (0.12 + 0.14 * bass),
                    (height * (0.42 + 0.48 * total)).min(height - 2. * scale),
                    &[(0., tint(core_a)), (0.55, tint(core_a / 3)), (1., tint(0))],
                )?;
            }
            let rings = 4usize;
            let segments = 32usize;
            for r in 0..rings {
                let progress = ((phase / std::f32::consts::TAU) * 1.15 + r as f32 / rings as f32)
                    .rem_euclid(1.);
                let band_e = match r {
                    0 => bass,
                    1 => mid,
                    2 => treble,
                    _ => total,
                };
                let energy = (band_e * 0.65 + total * 0.35).clamp(0., 1.);
                if energy <= 0.02 {
                    continue;
                }
                let rx = width * (0.08 + 0.42 * progress);
                let ry = (height * (0.28 + 0.72 * progress) * (0.55 + 0.55 * energy))
                    .min(height - 2. * scale);
                let fade = (1. - progress).powf(0.85) * (progress * 5.).min(1.);
                let alpha = (210. * fade * (0.35 + 0.65 * energy))
                    .round()
                    .clamp(0., 255.) as u8;
                if alpha < 4 {
                    continue;
                }
                let shape = canvas.geometry()?;
                unsafe {
                    let sink = shape.Open()?;
                    for s in 0..=segments {
                        let angle = std::f32::consts::PI * (s as f32 / segments as f32);
                        let px = cx - rx * angle.cos();
                        let py = bottom - ry * angle.sin();
                        let pt = Vector2 { X: px, Y: py };
                        if s == 0 {
                            sink.BeginFigure(pt, D2D1_FIGURE_BEGIN_HOLLOW);
                        } else {
                            sink.AddLine(pt);
                        }
                    }
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                }
                let brush = canvas.gradient_between(
                    [cx - rx, 0.],
                    [cx + rx, 0.],
                    &[
                        (0., tint(0)),
                        (0.2, tint(alpha)),
                        (0.8, tint(alpha)),
                        (1., tint(0)),
                    ],
                )?;
                let stroke_w = (1.6 - 0.7 * progress).max(0.8) * scale;
                canvas.stroke_geometry(&shape, &brush, stroke_w);
            }
            canvas.unclip();
        }
    }
    Ok(())
}

fn mouse_point(message: &MSG) -> POINT {
    let mut point = POINT {
        x: message.lParam.0 as u16 as i16 as i32,
        y: (message.lParam.0 >> 16) as u16 as i16 as i32,
    };
    if unsafe { ClientToScreen(message.hwnd, &mut point).as_bool() } {
        point
    } else {
        message.pt
    }
}

pub fn run(options: &Options) -> Result<String> {
    let feature = options.initial_feature.unwrap_or(Feature::Home);
    let _instance = if options.native_app {
        let active = app_runtime::instance(
            feature,
            options.quit,
            options.background,
            options.data_dir.is_some(),
        )?;
        if active.is_none() {
            return Ok(
                serde_json::json!({"activated":!options.quit,"quit":options.quit}).to_string(),
            );
        }
        active
    } else {
        None
    };
    if options.native_app {
        crate::tray_notifications::start();
    }
    let mut media = Media::new();
    let mut dock = Dock::new(options, &media)?;
    dock.observe_notice_focus(unsafe { GetForegroundWindow() });
    let mut tray = if options.native_app {
        Some(app_runtime::Tray::new(dock.instance)?)
    } else {
        None
    };
    let activate = app_runtime::activate_message();
    let shell_hook = unsafe {
        let _ = RegisterShellHookWindow(dock.surface.0);
        RegisterWindowMessageW(w!("SHELLHOOK"))
    };
    if options.initial_feature.is_some() {
        dock.open_main(feature)?;
    }
    dock.paint(&media)?;
    if let Some(target) = options.popup.as_deref() {
        let anchor = dock.dock_anchor();
        let left = dock.position.origin.x + (dock.position.left * dock.scale).round() as i32;
        let point = POINT {
            x: left + 20,
            y: anchor.y,
        };
        match target {
            "dock" => dock.open_context(None, point, false)?,
            "start" => dock.open_context(Some(0), point, false)?,
            "quick" => dock.open_quick(QuickPage::Overview)?,
            "wifi" => dock.open_quick(QuickPage::Wifi)?,
            "bluetooth" => dock.open_quick(QuickPage::Bluetooth)?,
            "lighting" => dock.open_quick(QuickPage::Lighting)?,
            "audio" => dock.open_quick(QuickPage::Audio)?,
            "appearance" => dock.open_quick(QuickPage::Dock)?,
            "calendar" => dock.open_status(StatusKind::Calendar)?,
            "notifications" => dock.open_status(StatusKind::Notices)?,
            other if other.starts_with("app:") => {
                if let Some(i) = dock
                    .tiles
                    .iter()
                    .position(|tile| tile.app.id.eq_ignore_ascii_case(&other[4..]))
                {
                    dock.open_context(Some(i + 1), point, false)?;
                }
            }
            _ => {}
        }
    }
    let timer = unsafe {
        SetTimer(
            Some(dock.surface.0),
            1,
            if dock.enabled { 16 } else { 100 },
            None,
        )
    };
    if timer == 0 {
        return Err(Error::from_thread());
    }
    let start = Instant::now();
    let mut last_frame = start;
    let mut last_window_scan = start;
    let mut next_media = start + Duration::from_millis(250);
    let mut last_wave = start;
    let mut message = MSG::default();
    let mut paints = 1u64;
    let mut wave_paints = 0u64;
    let mut next_main = start;
    let mut desktop_clock = crate::desktop_clock::DesktopClock::default();
    loop {
        let status = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
        if status < 0 {
            return Err(Error::from_thread());
        }
        if status == 0 || (message.hwnd == dock.surface.0 && message.message == WM_CLOSE) {
            break;
        }
        if matches!(message.message, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN)
            && dock.tray_menu.is_some()
            && (message.hwnd == dock.surface.0
                || dock.tray_popup.as_ref().is_some_and(|panel| panel.hwnd() == message.hwnd))
        {
            dock.dismiss_native_tray_menu_outside(mouse_point(&message));
        }
        if shell_hook != 0 && message.message == shell_hook {
            let code = message.wParam.0 as u32;
            let hwnd = message.lParam.0 as usize;
            if (dock.waiting_for_launch_window() || dock.taskbar_guard.is_some())
                && matches!(
                    code,
                    HSHELL_WINDOWCREATED
                        | HSHELL_WINDOWDESTROYED
                        | HSHELL_WINDOWACTIVATED
                        | HSHELL_RUDEAPPACTIVATED
                )
            {
                dock.queue_window_scan();
            }
            if code == 0x8006 && hwnd != 0 {
                // HSHELL_FLASH: app requests attention (e.g. WeChat / QQ / DingTalk new message)
                let now = Instant::now();
                let wechat = dock.wechat_badge.on_flash(HWND(hwnd as *mut _), &dock.all_tiles);
                if now >= dock.fast_notice_until {
                    let pid = shell::window_owner(HWND(hwnd as *mut _));
                    if wechat || (pid != 0 && dock.all_tiles.iter().any(|tile| {
                        tile.windows.iter().any(|window| window.owner == pid)
                            && crate::unread_badge::is_messenger(tile)
                    })) {
                        dock.fast_notice_until = now + Duration::from_secs(2);
                        dock.next_notice_prefetch = dock.next_notice_prefetch.min(now + Duration::from_millis(160));
                        dock.wechat_badge.check_soon();
                    }
                }
                if wechat || dock.flashing.insert(hwnd) {
                    dock.paint(&media)?;
                }
            } else if matches!(
                code,
                HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED | HSHELL_WINDOWDESTROYED
            ) {
                let mut dirty = dock.flashing.remove(&hwnd);
                if code != HSHELL_WINDOWDESTROYED {
                    dirty |= dock.observe_notice_focus(unsafe { GetForegroundWindow() });
                }
                if dirty {
                    dock.paint(&media)?;
                }
            }
            continue;
        }
        if message.hwnd == dock.surface.0 && message.message == WM_TIMER {
            if _instance
                .as_ref()
                .is_some_and(app_runtime::Instance::quit_requested)
            {
                break;
            }
            let now = Instant::now();
            if options
                .duration
                .is_some_and(|duration| start.elapsed() >= duration)
            {
                break;
            }
            let elapsed = now
                .duration_since(last_frame)
                .as_secs_f64()
                .clamp(0.001, 0.05);
            last_frame = now;
            if now >= next_main {
                next_main = now + Duration::from_millis(120);
                if options.native_app || options.data_dir.is_some() {
                    desktop_clock.poll(dock.instance, dock.settings.preferences.desktop_clock, now);
                }
                dock.poll_native_popup(now);
                if let Some(tray) = &mut tray {
                    tray.poll(now);
                }
                if let Some(window) = &mut dock.main_window {
                    let model = app_window::Model {
                        settings: &dock.settings,
                        enabled: dock.enabled,
                        taskbar: dock.taskbar_guard.is_some(),
                        startup: dock.settings_startup,
                        light: dock.light,
                        saved: dock.settings_message,
                    };
                    window.poll(now, &model)?;
                }
                let appearance_open = dock.main_window.as_ref().is_some_and(|app| {
                    app.feature() == Feature::Dock
                        && app.section() == app_window::Section::Appearance
                });
                let quick_drag = dock.quick.as_ref().is_some_and(Panel::adjusting_appearance);
                if appearance_open || quick_drag {
                    dock.reservation_controls.get_or_insert(dock.settings.appearance.controls);
                } else if dock.reservation_controls.take().is_some() {
                    dock.reflow()?;
                }
                if !quick_drag && !dock.main_window.as_ref().is_some_and(AppWindow::adjusting_appearance) {
                    dock.save_appearance()?;
                }
            }
            if !dock.enabled {
                if media.player.take().is_some() {
                    media.set_window(None);
                    media.refresh_title();
                }
                continue;
            }
            if dock.context_press.is_some()
                && unsafe { GetAsyncKeyState(i32::from(VK_RBUTTON.0)) } >= 0
            {
                dock.context_press = None;
            }
            let dragging = dock.drag.as_ref().is_some_and(|drag| drag.active);
            let mut dirty = dock.animate_entrance(now)?;
            dirty |= dock.update_auto_hide(now, elapsed)?;
            if dock.enabled && now.duration_since(start).as_millis() % 500 < 20 {
                dirty |= dock.sync_display()?;
            }
            if dock.window_mode != WindowMode::Fullscreen && now >= dock.next_backdrop_sample {
                dock.next_backdrop_sample = now + Duration::from_millis(1200);
                dirty |= dock.sample_backdrop();
            }
            if dock.poll_launch_results(now) {
                dock.tip("无法打开应用");
                dirty = true;
            }
            if dock.pressed.is_some() && unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } >= 0 {
                dock.pressed = None;
                dirty = true;
            }
            if dock.window_mode != WindowMode::Fullscreen && options.duration.is_none() && dock.entrance.is_none() && !dragging {
                if dock.context_press.is_none()
                    && dock.auto_hide_offset < 2. * dock.scale
                    && dock.menu.is_none()
                    && dock.quick.is_none()
                    && dock.status_popup.is_none()
                    && dock.tray_popup.is_none()
                    && dock.native_popup_pending.is_none()
                    && !dock.native_popup_visible
                {
                    dirty |= dock.hover(now, elapsed, &media);
                } else if dock.menu.is_some()
                    || dock.tray_menu.is_some()
                    || dock.quick.is_some()
                    || dock.status_popup.is_some()
                    || dock.tray_popup.is_some()
                    || dock.native_popup_visible
                {
                    dirty |= dock.settle_popup_hover(elapsed);
                }
            }
            dirty |= dock.poll_dock_drag(now, &media)?;
            dirty |= dock.poll_tray_drag(&media)?;
            dirty |= dock.poll_popups(now, options.duration.is_some())?;
            if dock.tray_menu.is_none() && dock.tray_popup.as_ref().is_none_or(|panel| !panel.tracking_press())
                && std::mem::take(&mut dock.reload_tray) && dock.tray_popup.is_some()
            {
                dock.dismiss_menu();
                dock.refresh(&media, None)?;
                dock.show_tray_overflow(&media)?;
                dirty = true;
            } else if dock.tray_menu.is_none() && dock.menu.is_none() && dock.tray_popup.as_ref().is_some_and(|panel| {
                !panel.tracking_press() && panel.registrations_changed()
            }) {
                dock.show_tray_overflow(&media)?;
                dirty = true;
            }
            if dock.popup_open() {
                if dock.caption.as_ref().is_some_and(|caption| caption.origin.is_some()) {
                    dock.hide_caption();
                }
            } else if dock.caption_resume.is_some_and(|until| now >= until) {
                dock.caption_resume = None;
                dirty = true;
            }
            let caption_changed = if now >= next_media {
                let changed = media.refresh_title();
                next_media = now + Duration::from_millis(250);
                changed
            } else {
                false
            };
            dirty |= caption_changed;
            dirty |= dock.poll_music(now, &mut media, caption_changed)?;
            if let Some(receiver) = &dock.pin_prune {
                match receiver.try_recv() {
                    Ok(missing) => {
                        dock.pin_prune = None;
                        if !missing.is_empty() && dock.editable {
                            dock.settings.refresh();
                            let before = dock.settings.pins.len();
                            let kept: Vec<_> = dock
                                .settings
                                .pins
                                .iter()
                                .filter(|pin| {
                                    !missing
                                        .iter()
                                        .any(|id| id.eq_ignore_ascii_case(&pin.id))
                                })
                                .cloned()
                                .collect();
                            if kept.len() != before && dock.settings.save_pins(kept).is_ok() {
                                dock.refresh(&media, None)?;
                                dock.sync_main();
                                dirty = true;
                            }
                        }
                    }
                    Err(TryRecvError::Disconnected) => {
                        dock.pin_prune = None;
                    }
                    Err(TryRecvError::Empty) => {}
                }
            }
            let changed = dock.poll_window_scan(&media)?;
            if changed {
                dock.sync_main();
            }
            dirty |= changed;
            dirty |= dock.tick_launch_bounces(now);
            let waiting = dock.waiting_for_launch_window();
            if waiting || (dock.drag.is_none() && dock.menu.is_none()) {
                let scan_interval = if waiting {
                    Duration::from_millis(200)
                } else {
                    Duration::from_secs(1)
                };
                if now.duration_since(last_window_scan) >= scan_interval {
                    dock.queue_window_scan();
                    last_window_scan = now;
                }
            }
            let wave_changed = if dock.wave_visible() && now.duration_since(last_wave) >= Duration::from_millis(16) {
                last_wave = now;
                dock.update_wave(&media)
            } else {
                false
            };
            if dirty {
                dock.paint(&media)?;
                paints += 1;
            } else {
                dock.animate_seasonal_overlay(now, &media);
                if wave_changed {
                    dock.paint_wave()?;
                    wave_paints += 1;
                }
            }
        } else if tray
            .as_ref()
            .is_some_and(|tray| message.hwnd == tray.hwnd())
        {
            let tray = tray.as_mut().unwrap();
            if message.message == activate {
                if message.wParam.0 == usize::MAX {
                    break;
                }
                if let Some(feature) = Feature::from_code(message.wParam.0) {
                    dock.open_main(feature)?;
                }
            } else if tray.shell_restarted(message.message) {
                if let Some(bar) = &mut dock.appbar {
                    bar.shell_restarted();
                    dock.reflow()?;
                    dock.paint(&media)?;
                }
            } else if message.message == app_runtime::TRAY {
                let action = match message.lParam.0 as u16 as u32 {
                    WM_LBUTTONUP => 1,
                    WM_RBUTTONUP => tray.context(dock.enabled),
                    _ => 0,
                };
                match action {
                    1 => dock.open_main(Feature::Home)?,
                    2 => {
                        dock.set_enabled(!dock.enabled)?;
                        dock.paint(&media)?;
                    }
                    4 => break,
                    _ => (),
                }
            }
        } else if dock
            .main_window
            .as_ref()
            .is_some_and(|app| message.hwnd == app.hwnd())
        {
            let model = app_window::Model {
                settings: &dock.settings,
                enabled: dock.enabled,
                taskbar: dock.taskbar_guard.is_some(),
                startup: dock.settings_startup,
                light: dock.light,
                saved: dock.settings_message,
            };
            let window = dock.main_window.as_mut().unwrap();
            let action = window.window_message(&message, &model)?;
            if let Some(action) = action {
                if dock.main_action(action)? {
                    dock.paint(&media)?;
                }
            }
            if message.message == WM_PAINT
                || message.message == WM_CLOSE
                || message.message == app_window::CLOSED
            {
                continue;
            }
        } else if dock.main_window.as_ref().and_then(AppWindow::lighting_hwnd) == Some(message.hwnd)
        {
            if let Some(window) = &mut dock.main_window {
                window.light_message(&message)?;
            }
            if message.message == WM_PAINT {
                continue;
            }
        } else if dock
            .appbar
            .as_ref()
            .is_some_and(|bar| message.hwnd == dock.surface.0 && bar.message == message.message)
        {
            if let Some(bar) = &mut dock.appbar {
                bar.invalidate();
            }
            dock.reflow()?;
            dock.paint(&media)?;
        } else if message.message == WM_RBUTTONDOWN && message.hwnd == dock.surface.0 {
            let slot = dock.pointer(mouse_point(&message)).0;
            dock.context_press = Some(slot);
            dock.hovered = slot.map(|index| (index, Instant::now()));
            dock.paint(&media)?;
        } else if message.message == WM_RBUTTONUP && message.hwnd == dock.surface.0 {
            let point = mouse_point(&message);
            let shift = unsafe { GetKeyState(i32::from(VK_SHIFT.0)) } < 0;
            let slot = dock
                .context_press
                .take()
                .unwrap_or_else(|| dock.pointer(point).0);
            dock.open_context(slot, point, shift)?;
            dock.paint(&media)?;
        } else if dock
            .submenu
            .as_ref()
            .is_some_and(|menu| message.hwnd == menu.hwnd())
            || dock
                .menu
                .as_ref()
                .is_some_and(|menu| message.hwnd == menu.hwnd())
        {
            let is_submenu = dock
                .submenu
                .as_ref()
                .is_some_and(|menu| message.hwnd == menu.hwnd());
            let active = if is_submenu {
                dock.submenu.as_mut()
            } else {
                dock.menu.as_mut()
            };
            if let Some(menu) = active {
                let icon = |id: &str| dock.icons.get(id).map(|entry| entry.icon.0);
                match message.message {
                    WM_MOUSEMOVE => {
                        if is_submenu {
                            dock.submenu_close_at = None;
                        }
                        if menu.hover(mouse_point(&message)) {
                            let selection = menu
                                .selected()
                                .filter(|selection| matches!(selection, Selection::Submenu(..)));
                            menu.paint(icon)?;
                            if !is_submenu {
                                if selection.is_some() {
                                    dock.submenu_close_at = None;
                                    dock.submenu = None;
                                    dock.choose_menu(selection)?;
                                } else if dock.submenu.is_some() {
                                    // Grace window so diagonal cursor movement into the submenu never closes it.
                                    dock.submenu_close_at =
                                        Some(Instant::now() + Duration::from_millis(260));
                                }
                            }
                        }
                    }
                    WM_LBUTTONDOWN => {
                        menu.press(mouse_point(&message));
                        menu.paint(icon)?;
                    }
                    WM_MOUSEWHEEL
                        if menu.scroll(((message.wParam.0 >> 16) as i16 / 120) as i32) =>
                    {
                        menu.paint(icon)?;
                    }
                    WM_LBUTTONUP => {
                        let selection = menu.release(mouse_point(&message));
                        dock.choose_menu(selection)?;
                        dock.paint(&media)?;
                    }
                    _ => {}
                }
            }
        } else if let Some(panel) = dock
            .quick
            .as_mut()
            .filter(|panel| message.hwnd == panel.hwnd())
        {
            let change = match message.message {
                WM_LBUTTONDOWN => panel.down(mouse_point(&message))?,
                WM_LBUTTONUP => panel.up(mouse_point(&message))?,
                WM_MOUSEMOVE => {
                    let point = mouse_point(&message);
                    panel.hover(point)?;
                    panel.drag(point)?
                }
                WM_MOUSEWHEEL => {
                    panel.wheel(message.pt, (message.wParam.0 >> 16) as i16)?
                }
                WM_CHAR => panel.input_char(message.wParam.0 as u16)?,
                _ => None,
            };
            if change.is_some() {
                dock.apply_quick(
                    change,
                    matches!(message.message, WM_LBUTTONUP | WM_MOUSEWHEEL),
                )?;
                dock.paint(&media)?;
            }
        } else if let Some(panel) = dock
            .tray_popup
            .as_mut()
            .filter(|panel| message.hwnd == panel.hwnd())
        {
            match message.message {
                WM_MOUSEWHEEL => {
                    panel.turn_page((message.wParam.0 >> 16) as i16)?;
                    dock.dismiss_menu();
                }
                WM_MOUSEMOVE => {
                    if panel.hover(mouse_point(&message))? {
                        dock.paint(&media)?;
                    }
                }
                WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                    panel.down(mouse_point(&message), dock.editable && message.message == WM_LBUTTONDOWN)?;
                    dock.dismiss_menu();
                }
                WM_LBUTTONUP | WM_RBUTTONUP => {
                    let shift = unsafe { GetKeyState(i32::from(VK_SHIFT.0)) } < 0;
                    dock.finish_tray_press(mouse_point(&message), message.message == WM_RBUTTONUP, shift, &media)?;
                    dock.paint(&media)?;
                }
                _ => {}
            }
        } else if let Some(panel) = dock
            .status_popup
            .as_mut()
            .filter(|panel| message.hwnd == panel.hwnd())
        {
            if message.message == WM_LBUTTONDOWN {
                panel.down(mouse_point(&message))?;
            } else if message.message == WM_MOUSEMOVE {
                panel.drag(mouse_point(&message))?;
            } else if message.message == WM_LBUTTONUP {
                if panel.click(mouse_point(&message))?.is_some() {
                    dock.open_status(StatusKind::Notices)?;
                }
            } else if message.message == WM_MOUSEWHEEL {
                panel.scroll(((message.wParam.0 >> 16) as i16 / 120) as i32)?;
            } else if message.message == WM_CAPTURECHANGED {
                panel.cancel_drag()?;
            }
        } else if let Some(panel) = dock
            .notice_preview
            .as_mut()
            .filter(|panel| panel.hwnd() == message.hwnd)
        {
            if let Some(action) = panel.action(message.message, mouse_point(&message))? {
                dock.act_on_notice(action);
                dock.paint(&media)?;
            }
            if message.message == WM_PAINT {
                continue;
            }
        } else if let Some((pid, panel)) = dock
            .media_preview
            .as_mut()
            .filter(|(_, panel)| panel.hwnd() == message.hwnd)
        {
            if let Some(command) = panel.message(&message, mouse_point(&message))?
                && *pid == media.pid
            {
                dock.command_music(command, &media);
                dock.paint(&media)?;
            }
            if message.message == WM_PAINT {
                continue;
            }
        } else if message.hwnd == dock.preview.window.0 && message.message == WM_PAINT {
            dock.preview.redraw();
            continue;
        } else if message.hwnd == dock.preview.window.0 && message.message == WM_LBUTTONDOWN {
            dock.preview.feedback(mouse_point(&message), true)?;
        } else if dock.preview.contains(message.pt) && message.message == WM_MOUSEWHEEL {
            let delta = (message.wParam.0 >> 16) as u16 as i16;
            dock.preview.turn_page(-i32::from(delta.signum()))?;
            continue;
        } else if message.hwnd == dock.surface.0 && message.message == WM_MOUSEWHEEL {
            let point = mouse_point(&message);
            if dock.control_at(point) == Some(Control::Quick)
                && let Ok(vol) = crate::quick_devices::read_volume()
            {
                let steps = ((message.wParam.0 >> 16) as i16 / 120) as f32;
                let next = (vol.level + steps * 0.04).clamp(0., 1.);
                if crate::quick_devices::set_volume(next).is_ok() {
                    let pct = (next * 100.).round() as u32;
                    dock.status.muted = pct == 0;
                    dock.tip(&format!("音量 {pct}%"));
                    dock.paint(&media)?;
                }
            }
        } else if message.hwnd == dock.surface.0 && message.message == WM_MBUTTONUP {
            let point = mouse_point(&message);
            if dock.control_at(point) == Some(Control::Quick) {
                if crate::quick_devices::toggle_mute().is_ok() {
                    if let Ok(vol) = crate::quick_devices::read_volume() {
                        dock.status.muted = vol.muted;
                        dock.tip(if vol.muted { "已静音" } else { "已取消静音" });
                    }
                    dock.paint(&media)?;
                }
            } else if let Some(index) = dock.pointer(point).0
                && index > 0
                && let Some(tile) = dock.tiles.get(index - 1)
                && tile.app.id != shell::SETTINGS_ID
                && tile.app.id != shell::RECYCLE_ID
            {
                let app = tile.app.clone();
                if !dock.launch_app(app, true) {
                    dock.tip("无法新开窗口");
                }
                dock.paint(&media)?;
            }
        } else if message.hwnd == dock.surface.0 && message.message == WM_LBUTTONDOWN {
            let point = mouse_point(&message);
            dock.suppress_left_click = false;
            if dock.menu.is_some() || dock.submenu.is_some() {
                dock.dismiss_menu();
                dock.suppress_left_click = true;
                dock.paint(&media)?;
            } else if (dock.quick.is_some()
                || dock.status_popup.is_some()
                || (dock.tray_popup.is_some() && !dock.pointer(point).0.is_some_and(|i| i > 1)))
                && dock.control_at(point).is_none()
            {
                dock.dismiss_quick();
                dock.dismiss_status();
                dock.dismiss_tray();
                dock.suppress_left_click = true;
                dock.paint(&media)?;
            } else {
                let slot = dock.pointer(point).0;
                dock.control_hover = dock.control_at(point);
                dock.start_mouse_down = slot == Some(0) && shell::start_foreground();
                dock.pressed = slot
                    .map(Press::Tile)
                    .or_else(|| dock.control_hover.map(Press::Control));
                dock.drag_begin(point);
                dock.paint(&media)?;
            }
        } else if message.hwnd == dock.surface.0
            && message.message == WM_MOUSEMOVE
            && dock.drag_move(mouse_point(&message))
        {
            dock.paint(&media)?;
        } else if message.hwnd == dock.surface.0 && message.message == WM_DROPFILES {
            dock.external_drop(HDROP(message.wParam.0 as *mut _), message.pt);
            dock.refresh(&media, None)?;
            dock.paint(&media)?;
        } else if message.message == WM_LBUTTONUP {
            dock.pressed = None;
            if std::mem::take(&mut dock.suppress_left_click) {
                dock.paint(&media)?;
            } else if dock.drag_end(mouse_point(&message)) {
                dock.refresh(&media, None)?;
                dock.paint(&media)?;
            } else {
                let point = mouse_point(&message);
                let handled = message.hwnd == dock.surface.0 && dock.status_click(point, &media)?;
                if !handled {
                    dock.dismiss_menu();
                    dock.dismiss_quick();
                    dock.dismiss_status();
                    dock.dismiss_tray();
                    dock.click(message.hwnd, point, &media)?;
                }
                dock.paint(&media)?;
            }
        } else if message.message == WM_KEYDOWN && message.wParam.0 as u32 == 0x1b {
            if dock.dismiss_native_tray_menu() {
                dock.paint(&media)?;
                continue;
            }
            if dock.tray_popup.is_some() && dock.menu.is_some() {
                dock.dismiss_menu();
                continue;
            }
            dock.cancel_dock_drag();
            dock.paint(&media)?;
            dock.dismiss_preview();
            dock.preview_suppressed_slot = dock.hovered.map(|(index, _)| index);
            dock.dismiss_menu();
            dock.dismiss_quick();
            dock.dismiss_status();
            dock.dismiss_tray();
        } else if message.hwnd == dock.surface.0
            && message.message == WM_CAPTURECHANGED
            && dock.drag.take().is_some()
        {
            dock.paint(&media)?;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    dock.save_appearance()?;
    let (private_ws, private_commit, _) = crate::counters();
    let (audio_packets, voiced_frames, audio_error) = media
        .audio
        .as_ref()
        .map(crate::audio::Audio::status)
        .unwrap_or_default();
    Ok(serde_json::json!({
        "duration_ms": start.elapsed().as_millis(),
        "glass": dock.glass.is_some(),
        "configured_pins": dock.settings.pins.len(),
        "tiles": dock.tiles.iter().map(|tile| &tile.app.name).collect::<Vec<_>>(),
        "dpi_scale": dock.scale,
        "appearance": { "width": dock.layout.width, "height": dock.layout.height,
            "icon_size": dock.settings.appearance.controls.icon_size, "bottom_gap": dock.settings.appearance.controls.bottom_gap,
            "hover_scale": dock.settings.appearance.controls.hover_scale, "corner_radius": dock.settings.appearance.corner_radius },
        "full_paints": paints,
        "wave_paints": wave_paints,
        "track_changes": media.changes,
        "music_failures": dock.music_failures,
        "music_commands": dock.music_commands,
        "music_tracks_followed": dock.music_tracks_followed,
        "music_source": media.player.as_ref().map(media_control::Player::id),
        "music_playing": dock.music_playing(&media),
        "music_has_title": dock.music_track.as_ref().is_some_and(|track| !track.title.trim().is_empty()),
        "taskbar_error": dock.taskbar_error,
        "settings_error": dock.settings_error,
        "menu": dock.menu.as_ref().map(Menu::labels),
        "quick": dock.quick.as_ref().map(|panel| (format!("{:?}", panel.page()), panel.status())),
        "quick_state": dock.quick.as_ref().map(|panel| panel.verification()),
        "window": dock.main_window.as_ref().map(|window|serde_json::json!({
            "feature":format!("{:?}",window.feature()),"section":format!("{:?}",window.section()),
            "catalog_count":window.catalog_count(),"dock_enabled":dock.enabled
        })),
        "audio_packets": audio_packets,
        "voiced_frames": voiced_frames,
        "audio_error": audio_error,
        "private_working_set": private_ws,
        "private_commit": private_commit
    }).to_string())
}
