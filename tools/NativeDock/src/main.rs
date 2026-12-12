#![windows_subsystem = "windows"]

mod app_runtime;
mod app_window;
mod appearance;
mod appearance_preview;
mod audio;
mod desktop;
mod desktop_clock;
mod glyphs;
mod graphics;
mod input_method;
mod jump_list;
mod layout;
mod lighting;
mod media_control;
mod media_preview;
mod menus;
mod notice_preview;
mod pins;
mod popup;
mod quick_controls;
mod quick_devices;
mod quick_link;
mod seasonal;
mod shell;
mod shell_actions;
mod spectrum;
mod start_panel;
mod start_placement;
mod status_panels;
mod taskbar;
mod tray_overflow;
mod tray_notifications;
mod unread_badge;
mod updates;
mod workspace;

use audio::Audio;
use desktop::{AppTile, Preview, Window};
use graphics::{Drawing, Glass, color};
use std::{
    io,
    mem::size_of,
    path::PathBuf,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{FILETIME, HWND, POINT, RECT},
        Graphics::Direct2D::Common::D2D1_COLOR_F,
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
            Threading::{GetCurrentProcess, GetProcessTimes},
            WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, Result, w},
};

const HEIGHT: i32 = 72;
const TILE_WIDTH: i32 = 60;
const CLOSE: &[u16] = &[0x00d7];

#[derive(Default)]
struct Options {
    report: Option<PathBuf>,
    capture: Option<PathBuf>,
    duration: Option<Duration>,
    preview: Option<isize>,
    appearance_preview: bool,
    data_dir: Option<PathBuf>,
    style_file: Option<PathBuf>,
    popup: Option<String>,
    guard_pid: Option<u32>,
    guard_ready: Option<String>,
    restore_taskbar: bool,
    lighting_check: Option<bool>,
    lighting_login_check: bool,
    native_app: bool,
    mirror:Option<appearance_preview::Mirror>,
    background: bool,
    quit: bool,
    initial_feature: Option<app_runtime::Feature>,
    initial_section: Option<app_window::Section>,
    verify_wifi: bool,
}

impl Options {
    fn read() -> io::Result<Self> {
        let mut options = Self::default();
        let mut args = std::env::args_os().skip(1).peekable();
        options.native_app = args.peek().is_none();
        while let Some(arg) = args.next() {
            if arg == "--appearance-preview" {
                options.appearance_preview = true;
                continue;
            }
            match arg.to_str() {
                Some("--native-app") => {
                    options.native_app = true;
                    continue;
                }
                Some("--verify-saved-wifi") => {
                    options.verify_wifi = true;
                    continue;
                }
                Some("--background") => {
                    options.native_app = true;
                    options.background = true;
                    continue;
                }
                Some("--quit") => {
                    options.native_app = true;
                    options.quit = true;
                    continue;
                }
                Some("--lighting") => {
                    options.native_app = true;
                    options.initial_feature = Some(app_runtime::Feature::Lighting);
                    continue;
                }
                _ => (),
            }
            if arg == "--restore-taskbar" {
                options.restore_taskbar = true;
                continue;
            }
            if arg == "--lighting-check" || arg == "--lighting-verify" {
                options.lighting_check = Some(arg == "--lighting-verify");
                continue;
            }
            if arg == "--lighting-login-check" {
                options.lighting_login_check = true;
                continue;
            }
            let value = args.next().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "Missing option value")
            })?;
            match arg.to_str() {
                Some("--report") => options.report = Some(value.into()),
                Some("--capture")=>options.capture=Some(value.into()),
                Some("--data-dir") => options.data_dir = Some(value.into()),
                Some("--style-file") => options.style_file = Some(value.into()),
                Some("--popup") => options.popup = value.into_string().ok(),
                Some("--window") => {
                    options.initial_feature = Some(match value.to_str() {
                        Some("home") => app_runtime::Feature::Home,
                        Some("dock") => app_runtime::Feature::Dock,
                        Some("modules") | Some("tools") => {
                            options.initial_section=Some(if value=="modules" {app_window::Section::Modules}else{app_window::Section::Tools});
                            app_runtime::Feature::Dock
                        }
                        Some("widgets") => app_runtime::Feature::Widgets,
                        Some("updates") => app_runtime::Feature::Updates,
                        Some("lighting") => app_runtime::Feature::Lighting,
                        _ => {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidInput,
                                "Unknown settings page",
                            ));
                        }
                    });
                }
                Some("--taskbar-guard") => {
                    options.guard_pid = value.to_str().and_then(|value| value.parse().ok());
                    options.guard_ready = args.next().and_then(|name| name.into_string().ok());
                }
                Some("--seconds") => {
                    options.duration = value
                        .to_str()
                        .and_then(|n| n.parse().ok())
                        .map(Duration::from_secs)
                }
                Some("--preview-window") => {
                    options.preview = value.to_str().and_then(|n| n.parse().ok())
                }
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Unknown option",
                    ));
                }
            }
        }
        Ok(options)
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

struct Media {
    player: Option<media_control::Player>,
    window: Option<HWND>,
    pid: u32,
    audio: Option<Audio>,
    title: Vec<u16>,
    changes: u64,
}

impl Media {
    fn new() -> Self {
        Self {
            player: None,
            window: None,
            pid: 0,
            audio: None,
            title: Vec::new(),
            changes: 0,
        }
    }

    fn refresh(&mut self) -> bool {
        if self
            .window
            .is_none_or(|window| !unsafe { IsWindow(Some(window)).as_bool() })
        {
            self.set_window(desktop::player());
        }
        self.refresh_title()
    }

    fn set_window(&mut self, source: Option<(HWND, u32)>) {
        self.window = source.map(|(window, _)| window);
        let pid = source.map_or(0, |(_, pid)| pid);
        if pid != self.pid {
            self.pid = pid;
            self.audio = (pid != 0).then(|| Audio::start(pid));
        }
    }

    fn refresh_title(&mut self) -> bool {
        let title = self.window.map(desktop::window_title).unwrap_or_default();
        if title == self.title {
            return false;
        }
        if !self.title.is_empty() && !title.is_empty() {
            self.changes += 1;
        }
        self.title = title;
        true
    }
}

struct Dock {
    preview: Preview,
    glass: Option<Glass>,
    _background: Window,
    foreground: Window,
    drawing: Drawing,
    player_name: Vec<u16>,
    tiles: Vec<AppTile>,
    width: i32,
    screen_width: i32,
    origin: POINT,
    hovered: Option<(usize, Instant)>,
    leave_preview: Option<Instant>,
    preview_slot: Option<usize>,
    benchmark_preview_until: Option<Instant>,
    previews: u64,
    frames: u64,
    spectrum_frames: u64,
    last_levels: [u8; 3],
    smoothed: [f32; 3],
    spectrum_updates: u64,
}

impl Dock {
    fn new(measuring: bool) -> Result<Self> {
        let instance = desktop::register_class()?;
        let screen_width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let screen_height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        let width = (screen_width - 40).clamp(640, 1740);
        let origin = POINT {
            x: (screen_width - width) / 2,
            y: (screen_height - HEIGHT - 135).max(0),
        };
        let background = Window::new(
            instance,
            w!("Pudding Rust glass"),
            WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP,
        )?;
        let extra = if measuring {
            WS_EX_TRANSPARENT
        } else {
            WINDOW_EX_STYLE(0)
        };
        let foreground = Window::new(instance, w!("Pudding Rust Dock"), WS_EX_LAYERED | extra)?;
        let preview = Preview::new(instance, extra)?;
        let drawing = Drawing::new(width, HEIGHT)?;
        let glass = Glass::new(background.0, width, HEIGHT).ok();
        if glass.is_some() {
            desktop::set_u32(
                background.0,
                windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE,
                1,
            );
            desktop::set_u32(
                background.0,
                windows::Win32::Graphics::Dwm::DWMWA_BORDER_COLOR,
                0xffff_fffe,
            );
            background.place(origin, width, HEIGHT, HWND_TOPMOST)?;
        }
        foreground.place(origin, width, HEIGHT, HWND_TOPMOST)?;
        let tiles = desktop::app_tiles(((width - 435) / TILE_WIDTH).clamp(1, 16) as usize);
        let timer_id = unsafe { SetTimer(Some(foreground.0), 1, 33, None) };
        if timer_id == 0 {
            return Err(Error::from_thread());
        }
        Ok(Self {
            preview,
            glass,
            _background: background,
            foreground,
            drawing,
            player_name: "网易云音乐".encode_utf16().collect(),
            tiles,
            width,
            screen_width,
            origin,
            hovered: None,
            leave_preview: None,
            preview_slot: None,
            benchmark_preview_until: None,
            previews: 0,
            frames: 0,
            spectrum_frames: 0,
            last_levels: [0; 3],
            smoothed: [0.; 3],
            spectrum_updates: 0,
        })
    }

    fn slot(&self, point: POINT) -> Option<usize> {
        let x = point.x - self.origin.x - 14;
        let y = point.y - self.origin.y;
        if x < 0 || !(0..HEIGHT).contains(&y) {
            return None;
        }
        let index = (x / TILE_WIDTH) as usize;
        (index < self.tiles.len()).then_some(index)
    }

    fn poll_hover(&mut self, now: Instant) -> bool {
        if self
            .benchmark_preview_until
            .is_some_and(|deadline| now < deadline)
        {
            return false;
        }
        self.benchmark_preview_until = None;
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            return false;
        }
        let slot = self.slot(cursor);
        let changed = slot != self.hovered.map(|(index, _)| index);
        if changed {
            self.hovered = slot.map(|index| (index, now));
        }
        if let Some((index, since)) = self.hovered {
            self.leave_preview = None;
            if now.duration_since(since) >= Duration::from_millis(330)
                && self.preview_slot != Some(index)
            {
                self.preview_slot = Some(index);
                let anchor = POINT {
                    x: self.origin.x + index as i32 * TILE_WIDTH + 44,
                    y: self.origin.y,
                };
                self.previews +=
                    self.preview
                        .show(&self.tiles[index].windows, anchor, self.screen_width)
                        as u64;
            }
        } else if self.preview.contains(cursor) {
            self.leave_preview = None;
        } else if self.preview.is_open()
            && now.duration_since(*self.leave_preview.get_or_insert(now))
                > Duration::from_millis(220)
        {
            self.preview_slot = None;
            self.preview.hide();
        }
        changed
    }

    fn update_spectrum(&mut self, media: &Media) -> bool {
        let target = media.audio.as_ref().map(Audio::bands).unwrap_or_default();
        for (current, target) in self.smoothed.iter_mut().zip(target) {
            let speed = if target > *current { 0.34 } else { 0.16 };
            *current += (target - *current) * speed;
        }
        let steps = self
            .smoothed
            .map(|value| (value.powf(1.42) * 48.).round() as u8);
        if self.last_levels == steps {
            return false;
        }
        self.last_levels = steps;
        self.spectrum_updates += 1;
        true
    }

    fn fill(&self) -> D2D1_COLOR_F {
        if self.glass.is_some() {
            color(255, 255, 255, 5)
        } else {
            color(30, 24, 32, 245)
        }
    }

    fn paint(&mut self, media: &Media) -> Result<()> {
        let fill = self.fill();
        let canvas = &mut self.drawing;
        canvas.begin(None, color(0, 0, 0, 0))?;
        canvas.tile([0., 0., self.width as f32, HEIGHT as f32], 20., fill);
        for (index, tile) in self.tiles.iter().enumerate() {
            let x = (14 + index as i32 * TILE_WIDTH) as f32;
            if self.hovered.is_some_and(|(slot, _)| slot == index) {
                canvas.tile([x + 3., 7., x + 57., 65.], 12., color(233, 212, 245, 34));
            }
            if tile.icon.is_invalid() {
                canvas.tile([x + 12., 13., x + 48., 49.], 8., color(178, 142, 213, 220));
            }
            canvas.tile([x + 27., 59., x + 33., 64.], 3., color(206, 194, 223, 145));
        }
        let x = (self.width - 404) as f32;
        canvas.tile([x - 10., 17., x - 9., 54.], 1., color(255, 255, 255, 38));
        let title = if media.title.is_empty() {
            &self.player_name
        } else {
            &media.title
        };
        canvas.text(
            title,
            [x + 4., 14., x + 272., 38.],
            color(246, 236, 251, 255),
            false,
        );
        canvas.text(
            &self.player_name,
            [x + 4., 40., x + 270., 61.],
            color(184, 170, 200, 255),
            true,
        );
        paint_bands(canvas, x + 280., 57., self.last_levels);
        canvas.text(
            CLOSE,
            [self.width as f32 - 34., 20., self.width as f32 - 8., 52.],
            color(219, 199, 226, 255),
            false,
        );
        canvas.finish()?;
        for (index, tile) in self.tiles.iter().enumerate() {
            canvas.icon(tile.icon, 26 + index as i32 * TILE_WIDTH, 13, 36);
        }
        canvas.show(self.foreground.0, self.origin, None)?;
        self.frames += 1;
        Ok(())
    }

    fn paint_spectrum(&mut self) -> Result<()> {
        let region = RECT {
            left: self.width - 124,
            top: 12,
            right: self.width - 77,
            bottom: 60,
        };
        let fill = self.fill();
        // The icons and labels remain in the existing surface between spectrum updates.
        self.drawing.begin(Some(region), fill)?;
        paint_bands(&self.drawing, 0., 45., self.last_levels);
        self.drawing.finish()?;
        self.drawing
            .show(self.foreground.0, self.origin, Some(&region))?;
        self.frames += 1;
        self.spectrum_frames += 1;
        Ok(())
    }

    fn click(&mut self, message: &MSG) -> bool {
        let relative_x = message.lParam.0 as u16 as i16 as i32;
        if message.hwnd == self.preview.window.0 {
            self.preview.choose(relative_x);
            self.preview.hide();
        } else if message.hwnd == self.foreground.0 {
            if relative_x >= self.width - 46 {
                return false;
            }
            if let Some(index) = self.slot(message.pt) {
                desktop::activate(self.tiles[index].windows[0]);
            }
        }
        true
    }
}

fn paint_bands(canvas: &Drawing, start: f32, bottom: f32, levels: [u8; 3]) {
    for (band, level) in levels.into_iter().enumerate() {
        let left = start + 18. * band as f32;
        let height = 2. + f32::from(level) * 0.85;
        canvas.tile(
            [left, bottom - height, left + 9., bottom],
            3.5,
            color(224, 176, 239, 232),
        );
    }
}

fn run(options: &Options) -> Result<String> {
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    let _apartment = Apartment;
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if options.appearance_preview || options.native_app {
        return appearance_preview::run(options);
    }
    let measuring = options.duration.is_some();
    let mut dock = Dock::new(measuring)?;
    let start = Instant::now();
    let mut media = Media::new();
    media.refresh();
    if let Some(source) = options.preview {
        let anchor = POINT {
            x: dock.origin.x + dock.width / 2,
            y: dock.origin.y,
        };
        dock.previews +=
            dock.preview
                .show(&[HWND(source as *mut _)], anchor, dock.screen_width) as u64;
        dock.benchmark_preview_until = Some(start + Duration::from_secs(3));
    }
    dock.paint(&media)?;
    let mut next_media = start;
    let mut message = MSG::default();
    let exit = loop {
        let status = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
        if status == -1 {
            return Err(Error::from_thread());
        }
        if status == 0 || (message.hwnd == dock.foreground.0 && message.message == WM_CLOSE) {
            break "closed";
        }
        if message.hwnd == dock.foreground.0 && message.message == WM_TIMER {
            let now = Instant::now();
            if options
                .duration
                .is_some_and(|duration| start.elapsed() >= duration)
            {
                break "timer";
            }
            let spectrum_changed = dock.update_spectrum(&media);
            let mut changed = false;
            if !measuring {
                changed |= dock.poll_hover(now);
            } else if dock
                .benchmark_preview_until
                .is_some_and(|until| now >= until)
            {
                dock.benchmark_preview_until = None;
                dock.preview.hide();
            }
            if now >= next_media {
                changed |= media.refresh();
                next_media = now + Duration::from_millis(250);
            }
            if changed {
                dock.paint(&media)?;
            } else if spectrum_changed {
                dock.paint_spectrum()?;
            }
        } else if message.message == WM_LBUTTONUP && !dock.click(&message) {
            break "close_button";
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    };
    let (packets, audio_frames, error) =
        media.audio.as_ref().map(Audio::status).unwrap_or_default();
    let (private_ws, private_commit, cpu_100ns) = counters();
    Ok(format!(
        concat!(
            "{{\n  \"duration_ms\": {},\n  \"glass\": {},\n  \"tiles\": {},\n",
            "  \"previews\": {},\n  \"frames\": {},\n  \"spectrum_updates\": {},\n  \"spectrum_frames\": {},\n",
            "  \"track_changes\": {},\n  \"audio_packets\": {},\n  \"voiced_frames\": {},\n  \"audio_error\": {},\n",
            "  \"exit\": \"{}\",\n  \"private_working_set\": {},\n  \"private_commit\": {},\n  \"cpu_100ns\": {}\n}}\n"
        ),
        start.elapsed().as_millis(),
        dock.glass.is_some(),
        dock.tiles.len(),
        dock.previews,
        dock.frames,
        dock.spectrum_updates,
        dock.spectrum_frames,
        media.changes,
        packets,
        audio_frames,
        error.map_or_else(|| "null".into(), |code| code.to_string()),
        exit,
        private_ws,
        private_commit,
        cpu_100ns
    ))
}

fn counters() -> (usize, usize, u64) {
    let process = unsafe { GetCurrentProcess() };
    let mut memory = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        let _ = K32GetProcessMemoryInfo(
            process,
            (&mut memory as *mut PROCESS_MEMORY_COUNTERS_EX2).cast(),
            memory.cb,
        );
        let _ = GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user);
    }
    let ticks =
        |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    (
        memory.PrivateWorkingSetSize,
        memory.PrivateUsage,
        ticks(kernel) + ticks(user),
    )
}

fn main() -> std::process::ExitCode {
    let options = match Options::read() {
        Ok(options) => options,
        Err(_) => return std::process::ExitCode::FAILURE,
    };
    if let Some(write) = options.lighting_check {
        let Some(path) = options.report else {
            return std::process::ExitCode::FAILURE;
        };
        let report = lighting::diagnostic(write);
        let success = std::fs::write(path, report.to_string()).is_ok() && report["passed"] == true;
        return std::process::ExitCode::from(u8::from(!success));
    }
    if options.lighting_login_check {
        let Some(path) = options.report else {
            return std::process::ExitCode::FAILURE;
        };
        let Some(parent) = path.parent() else {
            return std::process::ExitCode::FAILURE;
        };
        let report = lighting::login_diagnostic(parent.to_path_buf());
        let success = std::fs::write(path, report.to_string()).is_ok() && report["passed"] == true;
        return std::process::ExitCode::from(u8::from(!success));
    }
    if options.restore_taskbar {
        return std::process::ExitCode::from(u8::from(!taskbar::restore_any()));
    }
    if options.verify_wifi {
        let Some(path) = options.report else {
            return std::process::ExitCode::FAILURE;
        };
        let report = quick_devices::verify_saved_wifi();
        let success = std::fs::write(path, report.to_string()).is_ok() && report["passed"] == true;
        return std::process::ExitCode::from(u8::from(!success));
    }
    if let Some(pid) = options.guard_pid {
        return std::process::ExitCode::from(taskbar::guard(
            pid,
            options.guard_ready.as_deref().unwrap_or_default(),
        ));
    }
    match run(&options) {
        Ok(report) => {
            if let Some(path) = options.report {
                if std::fs::write(path, report).is_err() {
                    return std::process::ExitCode::FAILURE;
                }
            }
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            if let Some(path) = options.report {
                let _ = std::fs::write(path, error.to_string());
            } else if options.native_app && !options.background && !options.quit {
                let message: Vec<_> = error.message().encode_utf16().chain([0]).collect();
                unsafe {
                    MessageBoxW(
                        None,
                        windows::core::PCWSTR(message.as_ptr()),
                        w!("Pudding"),
                        MB_OK | MB_ICONERROR,
                    );
                }
            }
            std::process::ExitCode::FAILURE
        }
    }
}
