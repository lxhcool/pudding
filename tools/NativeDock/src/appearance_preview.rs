use crate::{
    Media, Options,
    app_runtime::{self, Feature},
    app_window::{self, AppWindow},
    appearance::{App, Controls, Settings},
    desktop::{self, Preview, Window},
    glyphs::{self, Glyph},
    graphics::{Drawing, Glass, color, rgba_color},
    layout::{Hover, IconPlacement, Layout},
    media_control::{self, Command as MusicCommand},
    menus::{self, Action as MenuAction, Menu, Selection},
    pins,
    quick_controls::{
        self, Change as QuickChange, Page as QuickPage, Panel, Snapshot as QuickSnapshot,
    },
    shell::{self, Icon, Indicator, Tile},
    shell_actions,
    spectrum::BANDS,
    status_panels::{self, Kind as StatusKind},
    taskbar,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError},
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
                ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST,
                MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
            },
        },
        Media::Audio::{
            Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia,
            eRender,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            SystemInformation::GetLocalTime,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetKeyboardLayout, ReleaseCapture, SetCapture, VK_DOWN,
                VK_ESCAPE, VK_LBUTTON, VK_RBUTTON, VK_RETURN, VK_UP,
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
const MUSIC_WIDTH: f64 = 227.;
const TRAY_WIDTH: f64 = 26.;
const SHOW_DESKTOP_WIDTH: f64 = 16.;
const BASE_STRIP_WIDTH: f64 = 186. + TRAY_WIDTH + SHOW_DESKTOP_WIDTH;
const BELL_WIDTH: f64 = 34.;

struct Visuals {
    drawing: Drawing,
    pudding: ID2D1Bitmap,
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
        let format = |size: f64, trailing: bool, weight| -> Result<IDWriteTextFormat> {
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
                if trailing {
                    font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                }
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
            input_font: format(13.25, false, DWRITE_FONT_WEIGHT_MEDIUM)?,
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
        let window = unsafe { GetForegroundWindow() };
        let thread = unsafe { GetWindowThreadProcessId(window, None) };
        let language = (unsafe { GetKeyboardLayout(thread) }.0 as usize & 0x3ff) as u16;
        let input = match language {
            4 => "中",
            9 => "英",
            17 => "日",
            18 => "한",
            _ => "",
        };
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

fn display_info() -> (RECT, RECT, f64) {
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
}

impl ClosingOverlay {
    fn tick(&mut self, now: Instant) -> Result<bool> {
        match self {
            Self::Menu(menu) => menu.tick(now),
            Self::Quick(panel) => panel.tick(now),
            Self::Status(panel) => panel.tick(now),
        }
    }

    fn is_closed(&self) -> bool {
        match self {
            Self::Menu(menu) => menu.is_closed(),
            Self::Quick(panel) => panel.is_closed(),
            Self::Status(panel) => panel.is_closed(),
        }
    }
}

struct TileIcon {
    source: String,
    icon: Icon,
    bitmap: Option<ID2D1Bitmap>,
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
    window_scan: Option<Receiver<WindowScan>>,
    pin_prune: Option<Receiver<Vec<String>>>,
    start_mouse_down: bool,
    suppress_left_click: bool,
    menu_slot: Option<usize>,
    launches: shell::Launches,
    icons: HashMap<String, TileIcon>,
    layout: Layout,
    position: Position,
    scale: f64,
    work: RECT,
    screen: RECT,
    light: bool,
    auto_hide_offset: f64,
    auto_hide_revealed: bool,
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
    tile_motion: Option<TileMotion>,
    preview_slot: Option<usize>,
    preview_leave: Option<Instant>,
    wave: [f32; BANDS],
    wave_smoothed: [f32; BANDS],
    wave_peaks: [f32; BANDS],
    wave_phase: f32,
    has_music: bool,
    media_controller: Option<media_control::Controller>,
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
    running_order: HashMap<String, usize>,
    menu: Option<Menu>,
    submenu: Option<Menu>,
    quick: Option<Panel>,
    quick_snapshot: QuickSnapshot,
    quick_prefetch: Option<Receiver<QuickSnapshot>>,
    status_popup: Option<status_panels::Panel>,
    closing_overlays: Vec<ClosingOverlay>,
    notice_snapshot: status_panels::NoticeStatus,
    notice_prefetch: Option<Receiver<status_panels::NoticeStatus>>,
    next_notice_prefetch: Instant,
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
    pending_controls: Option<(Controls, Instant)>,
    settings_startup: bool,
    appbar: Option<app_runtime::AppBar>,
    reservation_controls: Option<Controls>,
    entrance: Option<Instant>,
    entrance_offset: i32,
}

impl Drop for Dock {
    fn drop(&mut self) {
        self.appbar = None;
        self.taskbar_guard = None;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Pinned,
    Running,
    Background,
}

struct WindowScan {
    pins: Vec<App>,
    wallpaper: bool,
    tiles: Vec<Tile>,
    status: Status,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Music(MusicCommand),
    Tray,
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

struct TileMotion {
    index: usize,
    started: Instant,
    height: f64,
}

impl TileMotion {
    const DURATION: Duration = Duration::from_millis(560);

    fn offset(&self, now: Instant) -> f64 {
        let ms = now.saturating_duration_since(self.started).as_secs_f64() * 1000.;
        if ms < 320. {
            let t = (ms / 320.).clamp(0., 1.);
            -self.height * (std::f64::consts::PI * t).sin().powf(0.85)
        } else if ms < 560. {
            let t = ((ms - 320.) / 240.).clamp(0., 1.);
            -(self.height * 0.36) * (std::f64::consts::PI * t).sin().powf(0.9)
        } else {
            0.
        }
    }
}

struct Drag {
    id: String,
    origin: POINT,
    section: Section,
    active: bool,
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
        let settings = Settings::new(local, style);
        let (work, screen, scale) = display_info();
        let light = light_theme(settings.preferences.theme);
        let enabled = !options.native_app || settings.preferences.dock_enabled;
        let tiles = shell::tiles(&settings.pins, settings.preferences.show_wallpaper_engine);
        let has_music = media.window.is_some();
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
            settings.appearance.tint(light),
        )
        .ok();
        if glass.is_some() {
            desktop::set_u32(backdrop.0, DWMWA_WINDOW_CORNER_PREFERENCE, 1);
            desktop::set_u32(backdrop.0, DWMWA_BORDER_COLOR, 0xffff_fffe);
        }
        let count = tiles.len() + 1;
        let prefetch_notices = enabled && settings.preferences.show_notification_bell;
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
            tiles,
            window_scan: None,
            pin_prune,
            start_mouse_down: false,
            suppress_left_click: false,
            menu_slot: None,
            launches: shell::Launches::default(),
            icons: HashMap::new(),
            layout,
            position,
            scale,
            work,
            screen,
            light,
            auto_hide_offset: 0.,
            auto_hide_revealed: true,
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
            tile_motion: None,
            preview_slot: None,
            preview_leave: None,
            wave: [0.; BANDS],
            wave_smoothed: [0.; BANDS],
            wave_peaks: [0.; BANDS],
            wave_phase: 0.,
            has_music,
            media_controller: has_music.then(media_control::Controller::start),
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
            running_order: HashMap::new(),
            menu: None,
            submenu: None,
            quick: None,
            quick_snapshot: QuickSnapshot::default(),
            quick_prefetch: (options.native_app && enabled).then(QuickSnapshot::read),
            status_popup: None,
            closing_overlays: Vec::new(),
            notice_snapshot: status_panels::NoticeStatus::default(),
            notice_prefetch: prefetch_notices.then(status_panels::prefetch_notices),
            next_notice_prefetch: Instant::now() + Duration::from_secs(12),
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
            pending_controls: None,
            settings_startup: app_runtime::startup_enabled(),
            appbar: None,
            reservation_controls: None,
            entrance: None,
            entrance_offset: 0,
        };
        if dock.editable {
            unsafe { DragAcceptFiles(dock.surface.0, true) };
        }
        if dock.native && dock.enabled {
            dock.appbar = Some(app_runtime::AppBar::new(dock.surface.0));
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
        dock.place()?;
        Ok(dock)
    }

    fn place(&self) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        let origin = self.animated_origin();
        if let Some(glass) = &self.glass {
            let width = (self.layout.width * self.scale).round() as i32;
            let height = (self.layout.height * self.scale).round() as i32;
            glass.update(
                width,
                height,
                (self.settings.appearance.corner_radius * self.scale) as f32,
                self.settings.appearance.tint(self.light),
            )?;
            let where_at = POINT {
                x: origin.x + (self.position.left * self.scale).round() as i32,
                y: origin.y + (self.position.top * self.scale).round() as i32,
            };
            self.backdrop.place(where_at, width, height, HWND_TOPMOST)?;
        }
        self.surface.place(
            origin,
            self.position.size.0,
            self.position.size.1,
            HWND_TOPMOST,
        )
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
        if self.settings.preferences.auto_hide_dock
            || self.settings.preferences.follow_cursor_monitor
        {
            self.appbar = None;
            if self.taskbar_guard.is_some() {
                work.bottom = screen.bottom;
            }
            self.work = work;
        } else {
            if self.native && self.enabled && self.appbar.is_none() {
                self.appbar = Some(app_runtime::AppBar::new(self.surface.0));
            }
            if let Some(appbar) = &mut self.appbar {
                let mut appearance = self.settings.appearance.clone();
                if let Some(controls) = self.reservation_controls {
                    appearance.controls = controls;
                }
                let reserved = (appearance.controls.bottom_gap * self.scale).round() as i32
                    + (appearance.height() * self.scale).ceil() as i32;
                if let Some(bounds) = appbar.reserve(screen, reserved) {
                    // The AppBar rectangle is the bottom reservation, not the popup viewport.
                    work.left = bounds.left;
                    work.right = bounds.right;
                    work.bottom = bounds.bottom;
                }
                if self.taskbar_guard.is_some() {
                    work.bottom = screen.bottom;
                }
                self.work = work;
            } else {
                if self.taskbar_guard.is_some() {
                    work.bottom = screen.bottom;
                }
                self.work = work;
            }
        }
        self.layout = Layout::new(
            &self.settings.appearance,
            self.tiles.len() + 1,
            f64::from(self.work.right - self.work.left) / self.scale,
            strip_width(
                self.settings.preferences.show_notification_bell,
                self.has_music,
            ),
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
                entry.bitmap = self.visuals.drawing.bitmap_from_icon(entry.icon.0).ok();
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
        self.place()
    }

    fn animated_origin(&self) -> POINT {
        POINT {
            x: self.position.origin.x,
            y: self.position.origin.y + self.entrance_offset + self.auto_hide_offset.round() as i32,
        }
    }

    fn update_auto_hide(&mut self, elapsed: f64) -> Result<bool> {
        let hide_distance =
            (self.layout.height + self.settings.appearance.controls.bottom_gap + 6.) * self.scale;
        let target = if !self.settings.preferences.auto_hide_dock {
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
                || self.tile_motion.is_some();
            self.auto_hide_revealed = keep_open;
            if keep_open { 0. } else { hide_distance }
        };
        if (self.auto_hide_offset - target).abs() < 0.5 {
            if self.auto_hide_offset != target {
                self.auto_hide_offset = target;
                self.place()?;
                return Ok(true);
            }
            return Ok(false);
        }
        let rate = if target < self.auto_hide_offset { 18. } else { 12. };
        let alpha = 1. - (-rate * elapsed).exp();
        self.auto_hide_offset += (target - self.auto_hide_offset) * alpha;
        self.place()?;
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
        }
        let offset = ((self.layout.height + 2.) * self.scale * remaining.powi(3)).round() as i32;
        if offset == self.entrance_offset {
            return Ok(false);
        }
        self.entrance_offset = offset;
        self.place()?;
        Ok(true)
    }

    fn refresh_icons(&mut self) {
        let ids: std::collections::HashSet<_> =
            self.tiles.iter().map(|tile| tile.app.id.as_str()).collect();
        self.icons.retain(|id, _| ids.contains(id.as_str()));
        for tile in &self.tiles {
            if tile.app.id == shell::SETTINGS_ID {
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
                let bitmap = self.visuals.drawing.bitmap_from_icon(icon.0).ok();
                self.icons.insert(
                    tile.app.id.clone(),
                    TileIcon {
                        source,
                        icon,
                        bitmap,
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
                let tiles = shell::tiles(&pins, wallpaper);
                let status = Status::read(unsafe { GetLocalTime() });
                unsafe { RoUninitialize() };
                let _ = send.send(WindowScan {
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
        self.refresh(media, Some(scan))
    }

    fn refresh(&mut self, media: &Media, scan: Option<WindowScan>) -> Result<bool> {
        let mut settings_changed = self.settings.refresh();
        if let Some((pending, _)) = self.pending_controls {
            settings_changed |= self.settings.appearance.controls != pending;
            self.settings.appearance.controls = pending;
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
            .map(|tile| &tile.app.id)
            .eq(self.tiles.iter().map(|tile| &tile.app.id));
        let tiles_changed = tiles != self.tiles;
        if structure_changed {
            self.preview.hide();
            self.hovered = None;
            self.preview_slot = None;
        }
        self.tiles = tiles;
        self.refresh_icons();
        let has_music = media.window.is_some();
        let music_changed = self.has_music != has_music;
        self.has_music = has_music;
        let light = light_theme(self.settings.preferences.theme);
        let theme_changed = self.light != light;
        self.light = light;
        let status_changed = self.status != status;
        self.status = status;
        if structure_changed || settings_changed || music_changed || theme_changed {
            self.reflow()?;
        }
        Ok(structure_changed
            || settings_changed
            || tiles_changed
            || music_changed
            || theme_changed
            || status_changed)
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

    fn hover(&mut self, now: Instant, elapsed: f64) -> bool {
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            return false;
        }
        let (slot, pointer) = self.pointer(cursor);
        let mut changed = slot != self.hovered.map(|(i, _)| i);
        if changed {
            self.hovered = slot.map(|index| (index, now));
        }
        let control = self.control_at(cursor);
        changed |= self.control_hover != control;
        self.control_hover = control;
        if self.preview.is_open() {
            let _ = self.preview.feedback(cursor, false);
        }
        let multi = self
            .hovered
            .filter(|(index, _)| *index > 0 && self.tiles[*index - 1].windows.len() > 1);
        if let Some((index, since)) = multi {
            self.preview_leave = None;
            let delay = if self.preview.is_open() { 170 } else { 320 };
            if self.preview_slot != Some(index)
                && now.duration_since(since) >= Duration::from_millis(delay)
            {
                self.open_preview(index);
                changed = true;
            }
        } else if self.preview.contains(cursor)
            || (self.preview.is_open() && slot.is_some() && self.preview_slot == slot)
        {
            self.preview_leave = None;
        } else if self.preview.is_open()
            && now.duration_since(*self.preview_leave.get_or_insert(now))
                >= Duration::from_millis(300)
        {
            self.preview.begin_hide();
            self.preview_slot = None;
            changed = true;
        }
        if !self.preview.is_open()
            || multi.is_some_and(|(index, _)| self.preview_slot != Some(index))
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

    fn open_preview(&mut self, index: usize) {
        self.hide_caption();
        self.close_preview = None;
        let position = self.slots[index];
        let windows: Vec<_> = self.tiles[index - 1]
            .windows
            .iter()
            .filter(|window| window.valid())
            .map(|window| window.handle)
            .collect();
        self.preview.set_light(self.light);
        let mut anchor = self.tile_anchor(index);
        anchor.x += (position.size * self.scale / 2.).round() as i32;
        self.preview_slot = (self
            .preview
            .show_in(&windows, anchor, self.work, self.scale)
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
                self.preview.begin_hide();
                self.preview_slot = None;
                self.hovered = None;
            }
        } else if hwnd == self.surface.0 {
            let slot = self.pointer(screen_point).0;
            if let Some(index) = slot
                && index > 0
                && Self::animations_enabled()
            {
                let tile = &self.tiles[index - 1];
                let launching = tile.windows.is_empty()
                    && tile.indicator == Indicator::Closed
                    && tile.app.id != shell::SETTINGS_ID;
                if launching {
                    self.tile_motion = Some(TileMotion {
                        index,
                        started: Instant::now(),
                        height: 11.,
                    });
                }
            }
            match slot {
                Some(0) => self.toggle_start(),
                Some(index)
                    if self.tiles[index - 1].windows.len() > 1
                        && self.tiles[index - 1].indicator != Indicator::Active =>
                {
                    self.open_preview(index)
                }
                Some(index) if self.tiles[index - 1].app.id == shell::SETTINGS_ID => {
                    let _ = self.open_main(Feature::Dock);
                }
                Some(index) => {
                    let tile = &self.tiles[index - 1];
                    if !shell::activate_running(tile)
                        && !self
                            .launch_app(tile.app.clone(), tile.indicator == Indicator::Background)
                    {
                        self.tip("无法打开应用");
                    }
                }
                None => self.click_music(screen_point, media),
            }
        }
        Ok(())
    }

    fn launch_app(&mut self, app: App, reopen_background: bool) -> bool {
        self.launches.submit(format!("app:{}", app.id), move || {
            shell::open_app(&app, reopen_background).is_ok()
        })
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
        self.preview_slot = None;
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
        crate::start_placement::open_with_visible_taskbar(self.backdrop.0);
    }

    fn open_main(&mut self, feature: Feature) -> Result<()> {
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
                self.reflow()?;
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
                self.pending_controls =
                    Some((controls, Instant::now() + Duration::from_millis(350)));
                self.settings.appearance.controls = controls;
                self.settings_message = Some(("正在保存…", false));
                self.reflow()?;
                if commit {
                    self.save_appearance()?;
                }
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

    fn save_appearance(&mut self) -> Result<()> {
        if let Some((controls, _)) = self.pending_controls.take() {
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
        if !enabled {
            self.appbar = None;
            self.entrance = None;
            self.entrance_offset = 0;
            if self.taskbar_guard.take().is_some() {
                self.work = display().0;
            }
            self.menu = None;
            self.submenu = None;
            self.quick = None;
            self.status_popup = None;
            self.closing_overlays.clear();
            self.preview.hide();
            self.preview_slot = None;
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
            self.appbar = Some(app_runtime::AppBar::new(self.surface.0));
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

    fn dismiss_menu(&mut self) {
        self.menu_slot = None;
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
        self.dismiss_quick();
        self.dismiss_status();
        self.dismiss_menu();
        self.preview.begin_hide();
        self.preview_slot = None;
    }

    fn open_quick(&mut self, page: QuickPage) -> Result<()> {
        self.hide_caption();
        if let Some(snapshot) = quick_controls::poll_job(&mut self.quick_prefetch) {
            self.quick_snapshot = snapshot;
        }
        self.dismiss_status();
        self.dismiss_menu();
        self.preview.begin_hide();
        self.preview_slot = None;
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

    fn open_context(&mut self, slot: Option<usize>, point: POINT) -> Result<()> {
        self.hide_caption();
        self.dismiss_status();
        self.dismiss_quick();
        self.dismiss_menu();
        self.preview.begin_hide();
        self.preview_slot = None;
        self.hovered = slot.map(|index| (index, Instant::now()));
        self.menu_slot = slot;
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
                        self.settings.preferences.follow_cursor_monitor,
                    )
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
                self.settings.preferences.follow_cursor_monitor,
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
            None,
        )?;
        let icon = |id: &str| self.icons.get(id).map(|entry| entry.icon.0);
        menu.paint(icon)?;
        self.menu = Some(menu);
        Ok(())
    }

    fn choose_menu(&mut self, choice: Option<Selection>) -> Result<()> {
        match choice {
            Some(Selection::Submenu(rows, point, parent_left)) => {
                let mut menu = Menu::open(
                    self.instance,
                    rows,
                    self.scale as f32,
                    self.light,
                    self.work,
                    point,
                    true,
                    Some(parent_left),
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
                let saved = if self.editable {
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
                if let Some(tile) = self.tiles.iter().find(|tile| tile.app.id == id) {
                    if let Some(window) = tile.windows.iter().find(|window| window.valid()) {
                        desktop::activate(window.handle);
                        true
                    } else {
                        self.launch_app(tile.app.clone(), tile.indicator == Indicator::Background)
                    }
                } else {
                    false
                }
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
                if let Some(tile) = self.tiles.iter().find(|tile| tile.app.id == id) {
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
            MenuAction::TrayIcon(name) => {
                self.launches
                    .submit(format!("tray:{name}"), move || {
                        crate::tray_overflow::invoke_icon(&name)
                    })
            }
            MenuAction::OpenSystemTray => {
                self.launches
                    .submit("tray:native".into(), crate::tray_overflow::open_native_overflow)
            }
            MenuAction::WindowsShortcut(key) => shell_actions::windows_shortcut(key.into()),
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
                let id = app.id.clone();
                if !self.set_pin(Some(app), &id, pin) {
                    self.tip("无法保存常驻应用设置");
                }
            }
            QuickChange::Appearance(controls) => {
                if commit && self.editable {
                    let _ = self.settings.set_controls(controls);
                }
                self.settings.appearance.controls = controls;
                self.reflow()?;
            }
        }
        Ok(())
    }

    fn poll_popups(&mut self, now: Instant, automatic: bool) -> Result<bool> {
        let mut dirty = false;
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
        self.exiting
            .retain(|_, receiver| match receiver.try_recv() {
                Ok(success) => {
                    failed |= !success;
                    dirty = true;
                    false
                }
                Err(TryRecvError::Disconnected) => {
                    failed = true;
                    false
                }
                Err(TryRecvError::Empty) => true,
            });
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
            panel.poll(now)?;
            self.quick_snapshot = panel.snapshot();
        }
        if let Some(panel) = &mut self.status_popup {
            panel.poll(now)?;
            if let Some(snapshot) = panel.notice_snapshot() {
                self.notice_snapshot = snapshot;
                self.next_notice_prefetch = now + Duration::from_secs(12);
            }
        } else {
            if let Some(snapshot) = quick_controls::poll_job(&mut self.notice_prefetch) {
                self.notice_snapshot = snapshot;
            }
            if self.notice_prefetch.is_none()
                && now >= self.next_notice_prefetch
                && self.settings.preferences.show_notification_bell
            {
                self.notice_prefetch = Some(status_panels::prefetch_notices());
                self.next_notice_prefetch = now + Duration::from_secs(12);
            }
        }
        if automatic || (self.menu.is_none() && self.quick.is_none() && self.status_popup.is_none())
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
        let in_popup = self.menu.as_ref().is_some_and(|menu| menu.contains(cursor))
            || self
                .submenu
                .as_ref()
                .is_some_and(|menu| menu.contains(cursor))
            || self
                .quick
                .as_ref()
                .is_some_and(|panel| panel.contains(cursor));
        let in_popup = in_popup
            || self
                .status_popup
                .as_ref()
                .is_some_and(|panel| panel.contains(cursor) || panel.dragging());
        let (x, y) = self.position.point(cursor, self.scale);
        let in_dock = ((0. ..self.layout.width).contains(&x)
            && (0. ..self.layout.height).contains(&y))
            || self.pointer(cursor).0.is_some();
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
            (left..right).contains(&x) && (y - self.layout.height / 2.).abs() <= half_height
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
        if hit(offset + 5., offset + 29., 15.) {
            return Some(Control::Tray);
        }
        let status = offset + TRAY_WIDTH;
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
        hit(clock + 78., clock + 92., 16.).then_some(Control::ShowDesktop)
    }

    fn status_click(&mut self, point: POINT) -> Result<bool> {
        match self.control_at(point) {
            Some(Control::Tray) => self.open_tray_overflow()?,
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

    fn open_tray_overflow(&mut self) -> Result<()> {
        self.hide_caption();
        self.dismiss_quick();
        self.dismiss_status();
        self.preview.begin_hide();
        self.preview_slot = None;
        if self.menu.is_some() {
            self.dismiss_menu();
            return Ok(());
        }
        let icons = crate::tray_overflow::list_icons();
        let rows = menus::tray_overflow(&icons);
        let offset = if self.has_music { MUSIC_WIDTH } else { 0. };
        let left_x = self.position.origin.x
            + ((self.strip_left() + offset + 5.) * self.scale).round() as i32;
        let anchor = POINT {
            x: left_x,
            y: self.dock_anchor().y,
        };
        let mut menu = Menu::open(
            self.instance,
            rows,
            self.scale as f32,
            self.light,
            self.work,
            anchor,
            false,
            None,
        )?;
        menu.paint(|_| None)?;
        self.menu = Some(menu);
        Ok(())
    }

    fn open_status(&mut self, kind: StatusKind) -> Result<()> {
        self.hide_caption();
        if let Some(snapshot) = quick_controls::poll_job(&mut self.notice_prefetch) {
            self.notice_snapshot = snapshot;
        }
        self.dismiss_quick();
        self.dismiss_menu();
        self.preview.begin_hide();
        self.preview_slot = None;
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
        let Some(window) = media.window else {
            return;
        };
        let Some(Control::Music(command)) = self.control_at(point) else {
            return;
        };
        let playing = self.music_playing();
        if let Some(worker) = &mut self.media_controller
            && worker.dispatch(media.pid, window, command, playing)
        {
            let now = Instant::now();
            if command == MusicCommand::Toggle {
                self.music_intent = Some((!playing, now + Duration::from_millis(2500)));
            }
            self.next_music_read = now;
        }
    }

    fn music_playing(&self) -> bool {
        self.music_intent
            .map(|(playing, _)| playing)
            .or_else(|| self.music_track.as_ref().and_then(|track| track.playing))
            .unwrap_or_else(|| self.wave.iter().any(|&value| value > 0.))
    }

    fn poll_music(&mut self, now: Instant, media: &Media, caption_changed: bool) -> bool {
        if media.pid == 0 {
            self.media_controller = None;
            self.music_cover = None;
            self.music_accent = None;
            self.music_intent = None;
            return self.music_track.take().is_some();
        }
        let mut changed = false;
        if caption_changed {
            self.next_music_read = now;
        }
        let worker = self
            .media_controller
            .get_or_insert_with(media_control::Controller::start);
        while let Some(reply) = worker.receive() {
            match reply {
                media_control::Reply::Track(pid, track) if pid == media.pid => {
                    let caption = String::from_utf16_lossy(&media.title);
                    let track = track.filter(|track| {
                        track.id != 0
                            || caption
                                .rsplit_once(" - ")
                                .is_none_or(|(title, _)| title.trim() == track.title.trim())
                    });
                    if self.music_track != track {
                        if let (Some(last), Some(current)) = (&self.music_track, &track) {
                            self.music_tracks_followed +=
                                u32::from(last.id != 0 && current.id != 0 && last.id != current.id);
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
                media_control::Reply::Completed(pid, sent) if pid == media.pid => {
                    self.music_commands += u32::from(sent);
                    self.music_failures += u32::from(!sent);
                    self.next_music_read = now;
                    changed = true;
                }
                _ => {}
            }
        }
        if self.music_intent.is_some_and(|(target, deadline)| {
            (!worker.pending()
                && self.music_track.as_ref().and_then(|track| track.playing) == Some(target))
                || now >= deadline
        }) {
            self.music_intent = None;
            changed = true;
        }
        if now >= self.next_music_read {
            worker.read(media.pid);
            self.next_music_read = now
                + Duration::from_millis(if worker.pending() || self.music_intent.is_some() {
                    125
                } else {
                    750
                });
        }
        changed
    }

    fn drag_begin(&mut self, point: POINT) {
        if !self.editable {
            return;
        }
        let Some(index) = self.pointer(point).0.filter(|index| *index > 1) else {
            return;
        };
        let app = &self.tiles[index - 1].app;
        if app.id == shell::RECYCLE_ID {
            return;
        }
        let pinned = self
            .settings
            .pins
            .iter()
            .any(|pin| pin.id.eq_ignore_ascii_case(&app.id));
        let section = match (pinned, app.background) {
            (true, true) => Section::Background,
            (true, false) => Section::Pinned,
            (false, false) => Section::Running,
            (false, true) => return,
        };
        self.drag = Some(Drag {
            id: app.id.clone(),
            origin: point,
            section,
            active: false,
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
        let pinned_end = 1 + self
            .settings
            .pins
            .iter()
            .filter(|pin| !pin.background)
            .count();
        let running_end = self.tiles[pinned_end..]
            .iter()
            .position(|tile| tile.app.background || tile.app.id == shell::RECYCLE_ID)
            .map_or(self.tiles.len(), |offset| pinned_end + offset);
        let (first, end) = match section {
            Section::Pinned => (1, pinned_end),
            Section::Running => (pinned_end, running_end),
            Section::Background => (
                running_end,
                running_end
                    + self
                        .settings
                        .pins
                        .iter()
                        .filter(|pin| pin.background)
                        .count(),
            ),
        };
        let count = self.slots[first + 1..end + 1]
            .iter()
            .take_while(|slot| x >= slot.left + slot.size / 2.)
            .count();
        let previous = self.slots[first + count];
        let right = previous.left + previous.size;
        let next = self
            .slots
            .get(first + count + 1)
            .map_or(right + 7., |slot| slot.left);
        Some((count, (right + next) / 2.))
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
            self.preview.hide();
            self.preview_slot = None;
            self.hovered = None;
            self.hover.fill(Hover::default());
            self.layout.arrange(&self.hover, &mut self.slots);
        }
        let target = self.drop_slot(point, section);
        let drag = self.drag.as_mut().unwrap();
        let changed = just_started || drag.target != target;
        drag.active = true;
        drag.target = target;
        changed
    }

    fn drag_end(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        let _ = unsafe { ReleaseCapture() };
        if let Some((index, _)) = drag.target {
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

    fn paint(&mut self, media: &Media) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        let origin = self.animated_origin();
        let p = |number| (number * self.scale) as f32;
        let left = self.position.left;
        let top = self.position.top;
        let bottom = BACKDROP_BOTTOM;
        let right = left + self.layout.width;
        let radius = self.settings.appearance.corner_radius;
        let (wave_x, wave_w) = self.wave_span();
        let canvas = &mut self.visuals.drawing;
        canvas.begin(None, color(0, 0, 0, 0))?;
        let brush = if self.glass.is_some() {
            [26, 28, 32, 1]
        } else {
            self.settings.appearance.fallback(self.light)
        };
        canvas.tile(
            [p(left), p(top), p(right), p(bottom)],
            p(radius),
            rgba_color(brush),
        );
        // Subtle vertical glass sheen: gentle overhead skylight at top + grounded depth at bottom.
        let sheen_stops = if self.light {
            [
                (0., [255, 255, 255, 76]),
                (0.42, [255, 255, 255, 22]),
                (1., [140, 152, 172, 26]),
            ]
        } else {
            [
                (0., [255, 255, 255, 28]),
                (0.38, [255, 255, 255, 10]),
                (1., [0, 0, 0, 26]),
            ]
        };
        let sheen = canvas.gradient(p(top), p(bottom), &sheen_stops)?;
        canvas.fill_gradient(
            [p(left), p(top), p(right), p(bottom)],
            p(radius),
            &sheen,
        );
        // macOS-style soft glass edge: a whisper-thin 1px outer depth hairline +
        // a subtle 1px inner specular highlight instead of a harsh white top bar.
        let outer_alpha = if self.light { 30 } else { 58 };
        canvas.stroke(
            [p(left) + 0.5, p(top) + 0.5, p(right) - 0.5, p(bottom) - 0.5],
            (p(radius) - 0.5).max(0.),
            1.,
            rgba_color([0, 0, 0, outer_alpha]),
        );
        let inner = if self.light {
            [
                (0., [255, 255, 255, 118]),
                (0.38, [255, 255, 255, 48]),
                (1., [255, 255, 255, 22]),
            ]
        } else {
            [
                (0., [255, 255, 255, 42]),
                (0.38, [255, 255, 255, 18]),
                (1., [255, 255, 255, 10]),
            ]
        };
        let inner = canvas.gradient(p(top), p(bottom), &inner)?;
        canvas.outline(
            [p(left) + 1.5, p(top) + 1.5, p(right) - 1.5, p(bottom) - 1.5],
            (p(radius) - 1.5).max(0.),
            1.,
            &inner,
        );
        if self.has_music {
            let accent = self
                .settings
                .preferences
                .wave_color_from_cover
                .then_some(self.music_accent)
                .flatten();
            draw_wave(
                canvas,
                p(wave_x),
                p(top - 24.),
                p(wave_w),
                p(24.),
                self.wave,
                self.wave_peaks,
                self.wave_phase,
                self.settings.preferences.wave_style,
                self.light,
                accent,
            )?;
        }
        let now = Instant::now();
        let offset = |index| {
            self.tile_motion
                .as_ref()
                .filter(|motion| motion.index == index)
                .map_or(0., |motion| motion.offset(now))
        };
        let face = |index, slot: &IconPlacement| {
            (
                left + slot.left,
                top + slot.top + offset(index),
                slot.size,
            )
        };
        for (index, slot) in self.slots.iter().enumerate() {
            let (x, y, size) = face(index, slot);
            if index == 0 {
                draw_start(canvas, p(x), p(y), p(size))?;
            } else {
                let tile = &self.tiles[index - 1];
                if tile.app.id == shell::SETTINGS_ID {
                    canvas.bitmap(
                        &self.visuals.pudding,
                        [p(x), p(y), p(x + size), p(y + size)],
                    );
                } else if let Some(bitmap) = self
                    .icons
                    .get(&tile.app.id)
                    .and_then(|entry| entry.bitmap.as_ref())
                {
                    let x = p(x).round();
                    let y = p(y).round();
                    let size = p(size).round();
                    canvas.bitmap(bitmap, [x, y, x + size, y + size]);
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
                draw_indicator(
                    canvas,
                    self.light,
                    tile.indicator,
                    p(x + size / 2.),
                    p(bottom - 8.),
                    p(1.),
                );
            }
        }
        self.paint_status(media)?;
        if !self.popup_open()
            && let Some((text, _)) = &self.active_tip
        {
            let center = left + self.layout.width / 2.;
            self.visuals.drawing.tile(
                [p(center - 84.), p(top - 30.), p(center + 84.), p(top - 7.)],
                p(7.),
                color(27, 29, 33, 235),
            );
            self.visuals.drawing.text(
                &utf16(text),
                [p(center - 73.), p(top - 27.), p(center + 77.), p(top - 7.)],
                color(244, 245, 247, 255),
                true,
            );
        }
        if let Some((_, marker)) = self.drag.as_ref().and_then(|drag| drag.target) {
            let x = left + marker;
            let ink = if self.light {
                [16, 185, 129, 255]
            } else {
                [52, 211, 153, 255]
            };
            self.visuals.drawing.tile(
                [p(x - 1.5), p(top + 8.), p(x + 1.5), p(bottom - 8.)],
                p(1.5),
                rgba_color(ink),
            );
        }
        let canvas = &self.visuals.drawing;
        canvas.finish()?;
        for (index, (tile, slot)) in self.tiles.iter().zip(self.slots.iter().skip(1)).enumerate() {
            if let Some(entry) = self.icons.get(&tile.app.id)
                && entry.bitmap.is_none()
            {
                let (x, y, size) = face(index + 1, slot);
                canvas.icon(
                    entry.icon.0,
                    p(x).round() as i32,
                    p(y).round() as i32,
                    p(size).round() as i32,
                );
            }
        }
        canvas.show(self.surface.0, origin, None)?;
        self.paint_caption(origin)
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
            || self.menu.is_some()
            || self.submenu.is_some()
            || self.quick.is_some()
            || self.status_popup.is_some()
            || self.preview.is_open()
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
            unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }
                .ok()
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

    fn paint_caption(&mut self, origin: POINT) -> Result<()> {
        let popup_open = self.popup_open();
        let slot = self.hovered.filter(|_| {
            self.context_press.is_none()
                && self.entrance.is_none()
                && self.caption_resume.is_none()
                && !popup_open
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
        let shade = if self.light { 0 } else { 255 };
        let alpha = match (self.light, pressed, hovered) {
            (true, true, _) => 30,
            (false, true, _) => 38,
            (true, false, true) => 18,
            (false, false, true) => 26,
            (true, false, false) => 22,
            (false, false, false) => 32,
        };
        color(shade, shade, shade, alpha)
    }

    fn paint_status(&self, media: &Media) -> Result<()> {
        let p = |number| (number * self.scale) as f32;
        let visuals = &self.visuals;
        let canvas = &visuals.drawing;
        let center_y = self.position.top + self.layout.height / 2.;
        let mut x = self.strip_left();
        let selected = if self.quick.is_some() {
            Some(Control::Quick)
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
                Control::Tray => (offset + 5., offset + 29., 15.),
                Control::Quick => (status + 38., status + 93., 15.),
                Control::Notices => (status + 97., status + 127., 15.),
                Control::Calendar => {
                    let start = status + if bell { 134. } else { 100. };
                    (start, start + 76., 18.)
                }
                Control::ShowDesktop => {
                    let start = status + if bell { 134. } else { 100. } + 78.;
                    (start, start + 14., 16.)
                }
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
        let ink = rgba_color(if self.light {
            [35, 39, 48, 255]
        } else {
            [230, 231, 235, 255]
        });
        let divider = if self.light {
            color(0, 0, 0, 28)
        } else {
            color(255, 255, 255, 24)
        };
        let divide = |x| {
            canvas.tile(
                [p(x), p(center_y - 6.), p(x + 1.), p(center_y + 6.)],
                0.,
                divider,
            )
        };
        let glyph = |shape: &Glyph, x, size, stroke| {
            shape.draw(canvas, [p(x), p(center_y)], p(size), ink, p(stroke))
        };
        if self.has_music {
            divide(x);
            let art_x = x + 10.;
            canvas.tile(
                [
                    p(art_x),
                    p(center_y - 12.5),
                    p(art_x + 25.),
                    p(center_y + 12.5),
                ],
                p(5.),
                color(255, 255, 255, 35),
            );
            if let Some(cover) = &self.music_cover {
                canvas.bitmap(
                    cover,
                    [
                        p(art_x),
                        p(center_y - 12.5),
                        p(art_x + 25.),
                        p(center_y + 12.5),
                    ],
                );
            } else {
                glyph(&visuals.music, art_x + 12.5, 12., 1.25);
            }
            let title = String::from_utf16_lossy(&media.title);
            let (title, artist) = self
                .music_track
                .as_ref()
                .filter(|track| {
                    title
                        .rsplit_once(" - ")
                        .is_none_or(|(caption, _)| caption.trim() == track.title.trim())
                })
                .map_or_else(
                    || title.rsplit_once(" - ").unwrap_or((&title, "")),
                    |track| (track.title.as_str(), track.artist.as_str()),
                );
            let labels = art_x + 32.;
            canvas.formatted_text(
                &utf16(title),
                [
                    p(labels),
                    p(center_y - 13.),
                    p(labels + 96.),
                    p(center_y + 2.),
                ],
                color(238, 234, 240, 255),
                &visuals.title_font,
            );
            canvas.formatted_text(
                &utf16(artist),
                [
                    p(labels),
                    p(center_y + 2.),
                    p(labels + 96.),
                    p(center_y + 14.),
                ],
                color(189, 184, 196, 255),
                &visuals.artist_font,
            );
            glyph(&visuals.previous, labels + 112., 12., 0.);
            glyph(
                if self.music_playing() {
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
        divide(x);
        let cx = p(x + 17.);
        let cy = p(center_y);
        canvas.line([cx - p(4.), cy + p(2.)], [cx, cy - p(2.)], p(1.4), ink);
        canvas.line([cx, cy - p(2.)], [cx + p(4.), cy + p(2.)], p(1.4), ink);
        x += TRAY_WIDTH + 8.;
        if self.status.input.is_empty() {
            glyph(&visuals.input, x + 15., 14.75, 0.);
        } else {
            canvas.formatted_text(
                &utf16(self.status.input),
                [p(x + 8.3), p(center_y - 9.), p(x + 26.), p(center_y + 10.)],
                ink,
                &visuals.input_font,
            );
        }
        x += 30.;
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
        let time_ink = if self.light {
            [30, 34, 43, 255]
        } else {
            [230, 227, 233, 255]
        };
        let date_ink = if self.light {
            [91, 98, 114, 255]
        } else {
            [189, 184, 196, 255]
        };
        canvas.formatted_text(
            &utf16(&self.status.time),
            [p(x), p(center_y - 14.), p(x + 76.), p(center_y + 2.)],
            rgba_color(time_ink),
            &visuals.clock_font,
        );
        canvas.formatted_text(
            &utf16(&self.status.date),
            [p(x), p(center_y + 1.), p(x + 76.), p(center_y + 15.)],
            rgba_color(date_ink),
            &visuals.date_font,
        );
        // Far-right "Show Desktop" sliver bar (Win+D), matching the native Windows taskbar edge button.
        let desktop_cx = x + 85.;
        let sliver_hovered = self.control_hover == Some(Control::ShowDesktop);
        let sliver_ink = if self.light {
            [35, 39, 48, if sliver_hovered { 165 } else { 68 }]
        } else {
            [255, 255, 255, if sliver_hovered { 185 } else { 72 }]
        };
        canvas.tile(
            [
                p(desktop_cx - 1.25),
                p(center_y - 10.),
                p(desktop_cx + 1.25),
                p(center_y + 10.),
            ],
            p(1.25),
            rgba_color(sliver_ink),
        );
        Ok(())
    }

    fn paint_wave(&mut self) -> Result<()> {
        let origin = self.animated_origin();
        let (wave_x, wave_w) = self.wave_span();
        let x = (wave_x * self.scale).round() as i32;
        let edge = (self.position.top * self.scale).round() as i32;
        let height = (24. * self.scale).round() as i32;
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

fn draw_start(canvas: &Drawing, left: f32, top: f32, size: f32) -> Result<()> {
    let gradient = canvas.gradient(
        top,
        top + size,
        &[(0., [111, 225, 247, 255]), (1., [29, 150, 241, 255])],
    )?;
    let path = canvas.geometry()?;
    unsafe {
        let sink = path.Open()?;
        for (x, y) in [(0f32, 0f32), (13., 0.), (0., 13.), (13., 13.)] {
            let point = |dx: f32, dy: f32| Vector2 {
                X: left + (x + dx) * size / 24.,
                Y: top + (y + dy) * size / 24.,
            };
            sink.BeginFigure(point(0., 0.), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(point(11., 0.));
            sink.AddLine(point(11., 11.));
            sink.AddLine(point(0., 11.));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        }
        sink.Close()?;
    }
    canvas.fill_geometry(&path, &gradient);
    Ok(())
}

fn draw_indicator(canvas: &Drawing, light: bool, indicator: Indicator, x: f32, y: f32, scale: f32) {
    let (width, height, color) = match (indicator, light) {
        (Indicator::Closed, _) => return,
        (Indicator::Background, false) => (4., 4., [155, 166, 184, 140]),
        (Indicator::Background, true) => (4., 4., [90, 98, 115, 140]),
        (Indicator::Minimized, false) => (7., 2., [208, 214, 224, 124]),
        (Indicator::Minimized, true) => (7., 2., [59, 66, 82, 122]),
        (Indicator::Open, false) => (10., 3., [236, 239, 244, 220]),
        (Indicator::Open, true) => (10., 3., [43, 49, 64, 204]),
        (Indicator::Active, false) => (16., 3., [52, 211, 153, 255]),
        (Indicator::Active, true) => (16., 3., [16, 185, 129, 255]),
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
    let scale = (height / 24.).max(0.5);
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
                let bob = ((phase * (1.2 + (i % 3) as f32 * 0.35) + seed * 1.7).sin() * 0.5 + 0.5)
                    * 0.35;
                let lift = (0.18 + energy * 0.68 + bob * energy).min(0.92);
                let cx = x + u * width;
                let cy = bottom - lift * (height - 3. * scale) - 1.5 * scale;
                let halo_r = (4.5 + 6.5 * energy) * scale;
                let core_r = (1.1 + 1.1 * energy) * scale;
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
                    height * (0.45 + 0.55 * total),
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
                let ry = height * (0.28 + 0.78 * progress) * (0.55 + 0.55 * energy);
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
    let mut media = Media::new();
    media.refresh();
    let mut dock = Dock::new(options, &media)?;
    let mut tray = if options.native_app {
        Some(app_runtime::Tray::new(dock.instance)?)
    } else {
        None
    };
    let activate = app_runtime::activate_message();
    if options.initial_feature.is_some() || (options.native_app && !options.background) {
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
            "dock" => dock.open_context(None, point)?,
            "start" => dock.open_context(Some(0), point)?,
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
                    dock.open_context(Some(i + 1), point)?;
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
    let mut next_model = start + Duration::from_secs(1);
    let mut next_media = start + Duration::from_millis(250);
    let mut last_wave = start;
    let mut message = MSG::default();
    let mut paints = 1u64;
    let mut wave_paints = 0u64;
    let mut next_main = start;
    loop {
        let status = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
        if status < 0 {
            return Err(Error::from_thread());
        }
        if status == 0 || (message.hwnd == dock.surface.0 && message.message == WM_CLOSE) {
            break;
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
                if appearance_open && dock.reservation_controls.is_none() {
                    dock.reservation_controls = Some(dock.settings.appearance.controls);
                } else if !appearance_open && dock.reservation_controls.take().is_some() {
                    dock.reflow()?;
                }
                if dock.pending_controls.is_some_and(|(_, until)| now >= until) {
                    dock.save_appearance()?;
                }
            }
            if !dock.enabled {
                continue;
            }
            if dock.context_press.is_some()
                && unsafe { GetAsyncKeyState(i32::from(VK_RBUTTON.0)) } >= 0
            {
                dock.context_press = None;
            }
            let dragging = dock.drag.as_ref().is_some_and(|drag| drag.active);
            let mut dirty = dock.animate_entrance(now)?;
            dirty |= dock.update_auto_hide(elapsed)?;
            if dock.enabled && now.duration_since(start).as_millis() % 500 < 20 {
                dirty |= dock.sync_display()?;
            }
            if dock.launches.take_failure() {
                dock.tip("无法打开应用");
                dirty = true;
            }
            if let Some(motion) = &dock.tile_motion {
                if now.saturating_duration_since(motion.started) >= TileMotion::DURATION {
                    dock.tile_motion = None;
                }
                dirty = true;
            }
            if dock.pressed.is_some() && unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } >= 0 {
                dock.pressed = None;
                dirty = true;
            }
            if options.duration.is_none() && dock.entrance.is_none() && !dragging {
                if dock.context_press.is_none()
                    && dock.menu.is_none()
                    && dock.quick.is_none()
                    && dock.status_popup.is_none()
                    && dock.native_popup_pending.is_none()
                    && !dock.native_popup_visible
                {
                    dirty |= dock.hover(now, elapsed);
                } else if dock.menu.is_some()
                    || dock.quick.is_some()
                    || dock.status_popup.is_some()
                    || dock.native_popup_visible
                {
                    dirty |= dock.settle_popup_hover(elapsed);
                }
            }
            dirty |= dock.poll_popups(now, options.duration.is_some())?;
            if dock.popup_open() {
                dock.hide_caption();
            } else if dock.caption_resume.is_some_and(|until| now >= until) {
                dock.caption_resume = None;
                dirty = true;
            }
            let caption_changed = if now >= next_media {
                let changed = media.refresh();
                next_media = now + Duration::from_millis(250);
                changed
            } else {
                false
            };
            dirty |= caption_changed;
            dirty |= dock.poll_music(now, &media, caption_changed);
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
            if dock.drag.is_none() && dock.menu.is_none() {
                let changed = dock.poll_window_scan(&media)?;
                if changed {
                    dock.sync_main();
                }
                dirty |= changed;
                if now >= next_model {
                    dock.queue_window_scan();
                    next_model = now + Duration::from_secs(1);
                }
            }
            let wave_changed = if now.duration_since(last_wave) >= Duration::from_millis(16) {
                last_wave = now;
                dock.update_wave(&media)
            } else {
                false
            };
            if dirty {
                dock.paint(&media)?;
                paints += 1;
            } else if wave_changed && dock.has_music {
                dock.paint_wave()?;
                wave_paints += 1;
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
            let slot = dock
                .context_press
                .take()
                .unwrap_or_else(|| dock.pointer(point).0);
            dock.open_context(slot, point)?;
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
                        if menu.hover(mouse_point(&message)) {
                            let selection = menu
                                .selected()
                                .filter(|selection| matches!(selection, Selection::Submenu(..)));
                            menu.paint(icon)?;
                            if !is_submenu {
                                dock.submenu = None;
                                dock.choose_menu(selection)?;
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
                    panel.scroll(((message.wParam.0 >> 16) as i16 / 120) as i32)?;
                    None
                }
                WM_CHAR => panel.input_char(message.wParam.0 as u16)?,
                _ => None,
            };
            if change.is_some() {
                dock.apply_quick(change, message.message == WM_LBUTTONUP)?;
                dock.paint(&media)?;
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
        } else if message.hwnd == dock.preview.window.0 && message.message == WM_PAINT {
            dock.preview.redraw();
            continue;
        } else if message.hwnd == dock.preview.window.0 && message.message == WM_LBUTTONDOWN {
            dock.preview.feedback(mouse_point(&message), true)?;
        } else if dock.preview.contains(message.pt) && message.message == WM_MOUSEWHEEL {
            let delta = (message.wParam.0 >> 16) as u16 as i16;
            dock.preview.turn_page(-i32::from(delta.signum()))?;
            continue;
        } else if message.hwnd == dock.surface.0 && message.message == WM_LBUTTONDOWN {
            let point = mouse_point(&message);
            if dock.menu.is_some() || dock.submenu.is_some() {
                dock.dismiss_menu();
                dock.suppress_left_click = true;
                dock.paint(&media)?;
            } else if (dock.quick.is_some() || dock.status_popup.is_some())
                && dock.control_at(point).is_none()
            {
                dock.dismiss_quick();
                dock.dismiss_status();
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
            } else if dock.drag_end() {
                dock.refresh(&media, None)?;
                dock.paint(&media)?;
            } else {
                let point = mouse_point(&message);
                let handled = message.hwnd == dock.surface.0 && dock.status_click(point)?;
                if !handled {
                    dock.dismiss_menu();
                    dock.dismiss_quick();
                    dock.dismiss_status();
                    dock.click(message.hwnd, point, &media)?;
                }
                dock.paint(&media)?;
            }
        } else if message.message == WM_KEYDOWN && message.wParam.0 as u32 == 0x1b {
            if dock.drag.take().is_some() {
                let _ = unsafe { ReleaseCapture() };
                dock.paint(&media)?;
            }
            dock.preview.begin_hide();
            dock.dismiss_menu();
            dock.dismiss_quick();
            dock.dismiss_status();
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
