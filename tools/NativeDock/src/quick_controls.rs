mod lamp_cards;
mod lighting_page;

use crate::{
    appearance::{App, Controls, Settings},
    glyphs::Glyph,
    graphics::rgba_color,
    popup::{self, Popup},
    quick_devices::{
        self as devices, AudioOutput, Bluetooth, LowEnergySession, Radios, Volume, Wifi,
    },
};
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Devices::Radios::{Radio, RadioAccessStatus, RadioKind},
    Win32::{
        Foundation::{HINSTANCE, HWND, POINT, RECT},
        Graphics::DirectWrite::{
            DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_TRAILING, IDWriteTextFormat,
        },
        Media::Audio::Endpoints::IAudioEndpointVolume,
        System::{
            DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
            Memory::{GlobalLock, GlobalUnlock},
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetCapture, GetKeyState, ReleaseCapture, SetCapture, VK_LBUTTON,
            },
            WindowsAndMessaging::GetCursorPos,
        },
    },
    core::{Result, w},
};
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Overview,
    Editor,
    Wifi,
    Bluetooth,
    Audio,
    Background,
    Lighting,
    Dock,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Overview => "快速设置",
            Self::Editor => "显示模块",
            Self::Wifi => "Wi-Fi 网络",
            Self::Bluetooth => "蓝牙设备",
            Self::Audio => "声音输出",
            Self::Background => "常驻应用",
            Self::Lighting => "灯光",
            Self::Dock => "Dock 设置",
        }
    }
}

#[derive(Clone, Copy)]
struct Module {
    flag: u32,
    name: &'static str,
    glyph: &'static str,
    page: Option<Page>,
}

const LIGHTING_MODULE: u32 = 128;
const MODULES: [Module; 5] = [
    Module {
        flag: 1,
        name: "Wi-Fi",
        glyph: "Wifi",
        page: Some(Page::Wifi),
    },
    Module {
        flag: 2,
        name: "蓝牙",
        glyph: "Bluetooth",
        page: Some(Page::Bluetooth),
    },
    Module {
        flag: LIGHTING_MODULE,
        name: "灯光",
        glyph: "Lighting",
        page: Some(Page::Lighting),
    },
    Module {
        flag: 8,
        name: "夜间模式",
        glyph: "Moon",
        page: None,
    },
    Module {
        flag: 64,
        name: "音量",
        glyph: "Volume",
        page: Some(Page::Audio),
    },
];
const WIDTH: f32 = 336.;
const LEFT: f32 = 12.;
const RIGHT: f32 = WIDTH - LEFT;
const OVERVIEW_PAD: f32 = 12.;
const OVERVIEW_GAP: f32 = 10.;
const VOLUME_LEFT: f32 = LEFT + 34.;
const VOLUME_RIGHT: f32 = RIGHT - 14.;
const VOLUME_THUMB_RADIUS: f32 = 12.;
const DOCK_SLIDER_LEFT: f32 = 24.;
const DOCK_SLIDER_RIGHT: f32 = WIDTH - 24.;

struct VolumeDrag {
    endpoint: IAudioEndpointVolume,
    grab_offset: f32,
}

#[derive(Clone)]
enum Device {
    Wifi(Wifi),
    Bluetooth(Bluetooth),
    Audio(AudioOutput),
    App(App),
}

impl Device {
    fn can_apply(&self) -> bool {
        match self {
            Self::Wifi(row) => row.can_connect() && !row.connected,
            Self::Bluetooth(row) => !row.connected,
            Self::Audio(row) => !row.selected,
            Self::App(_) => true,
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Wifi(row) => &row.name,
            Self::Bluetooth(row) => &row.name,
            Self::Audio(row) => &row.name,
            Self::App(row) => &row.name,
        }
    }

    fn summary(&self) -> String {
        match self {
            Self::Wifi(row) if row.connected => "已连接".into(),
            Self::Wifi(row) if !row.profile.is_empty() => format!("已保存 · 信号 {}%", row.quality),
            Self::Wifi(row) if !row.can_connect() => "需要已有 Windows 网络配置".into(),
            Self::Wifi(row) if row.encrypted => format!("需要密码 · 信号 {}%", row.quality),
            Self::Wifi(row) => format!("开放网络 · 信号 {}%", row.quality),
            Self::Bluetooth(row) => if row.connected {
                "已连接"
            } else if row.paired {
                "已配对"
            } else {
                "可配对"
            }
            .into(),
            Self::Audio(row) => if row.selected {
                "当前输出"
            } else {
                "可用"
            }
            .into(),
            Self::App(row) => row.image_path.as_deref().unwrap_or_default().to_string(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Page(Page),
    OpenLamp(usize),
    Edit(u32),
    Radio(u32),
    Night,
    DarkMode,
    Volume,
    Mute,
    Refresh,
    Detail(usize),
    Apply,
    Remove,
    Input,
    TogglePassword,
    Light(lighting_page::Hit),
    Appearance(usize),
    Defaults,
}

struct ClickArea {
    bounds: [f32; 4],
    action: Hit,
}

fn start_job<T: Send + 'static>(operation: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::spawn(move || {
        if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
            let _ = sender.send(operation());
            unsafe { RoUninitialize() };
        }
    });
    receiver
}

pub(crate) fn poll_job<T>(pending: &mut Option<Receiver<T>>) -> Option<T> {
    match pending.as_ref()?.try_recv() {
        Err(TryRecvError::Empty) => None,
        result => {
            *pending = None;
            result.ok()
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Snapshot {
    radios: Radios,
    wifi_name: Option<String>,
    volume: Option<Volume>,
    night: Option<bool>,
    dark_mode: Option<bool>,
    loaded: bool,
}

impl Snapshot {
    pub(crate) fn read() -> Receiver<Self> {
        start_job(|| {
            let radios = devices::radios().unwrap_or_default();
            Self {
                volume: devices::read_volume().ok(),
                night: devices::night_light(),
                dark_mode: devices::system_dark_mode(),
                wifi_name: if radios.wifi == Some(true) {
                    devices::connected_wifi()
                } else {
                    None
                },
                radios,
                loaded: true,
            }
        })
    }

    fn wifi_status(&self) -> String {
        self.wifi_name
            .as_ref()
            .filter(|_| self.radios.wifi == Some(true))
            .cloned()
            .unwrap_or_else(|| radio_summary(self.radios.wifi))
    }
}

enum Reply {
    Night(Option<bool>, bool),
    DarkMode(Option<bool>, bool),
    Volume(Option<Volume>),
    Details(Page, Vec<Device>, Option<Radios>),
    Outcome(Page, bool, &'static str),
    Bluetooth(String, &'static str, Option<LowEnergySession>),
    Light(crate::lighting::Result<crate::lighting::Snapshot>),
    Power(bool, crate::lighting::Result<crate::lighting::Snapshot>),
    LightList(crate::lighting::Result<crate::lighting::Saved>),
    Recipe(crate::lighting::Result<Option<crate::lighting::Snapshot>>),
}

pub enum Change {
    Modules(u32),
    Background(App, bool),
    Appearance(Controls),
}

pub struct Panel {
    window: Popup,
    host: Option<(HWND, [f32; 4], f32)>,
    instance: HINSTANCE,
    anchor: POINT,
    work: RECT,
    page: Page,
    fonts: [IDWriteTextFormat; 3],
    compact_primary_font: IDWriteTextFormat,
    header_font: IDWriteTextFormat,
    center_font: IDWriteTextFormat,
    right_font: IDWriteTextFormat,
    device_font: IDWriteTextFormat,
    icons: HashMap<&'static str, Glyph>,
    state: Snapshot,
    modules: u32,
    available_modules: u32,
    controls: Controls,
    default_controls: Controls,
    choices: Vec<Device>,
    selected: Option<usize>,
    areas: Vec<ClickArea>,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    requested_power: Option<bool>,
    verify_power_at: Option<Instant>,
    offset: usize,
    user_drag: Option<Hit>,
    user_drag_offset: f32,
    volume_drag: Option<VolumeDrag>,
    volume_changed_since_scan: bool,
    task: Option<Receiver<Reply>>,
    sensors: Option<Receiver<Snapshot>>,
    overview_light: Option<Receiver<crate::lighting::Result<crate::lighting::Snapshot>>>,
    next_poll: Instant,
    access: Option<RadioAccessStatus>,
    message: Option<&'static str>,
    light: lighting_page::State,
    low_energy: HashMap<String, LowEnergySession>,
    input: Zeroizing<Vec<u8>>,
    input_focus: Option<HWND>,
    show_password: bool,
    switch_anim: HashMap<u32, f32>,
    slider_anim: [f32; 4],
    last_anim: Instant,
    caret_epoch: Instant,
    caret_visible: bool,
    last_detail_click: Option<(usize, Instant)>,
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.clear_input();
    }
}

impl Panel {
    pub fn open(
        instance: HINSTANCE,
        page: Page,
        scale: f32,
        work: RECT,
        anchor: POINT,
        settings: &Settings,
        snapshot: Snapshot,
    ) -> Result<Self> {
        let available = available_modules(settings.preferences.lighting_enabled);
        let modules = settings.preferences.quick_controls;
        let mut window = Popup::new(
            instance,
            w!("Pudding Rust Quick Controls"),
            WIDTH,
            panel_height(page, modules, available, 0),
            scale,
            Some(settings.appearance.status_tint()),
        )?;
        window.set_radius(16.);
        window.place_above(anchor, work, true);
        Self::mount(
            window, instance, page, work, anchor, settings, None, snapshot,
        )
    }

    pub fn open_embedded(
        instance: HINSTANCE,
        parent: HWND,
        bounds: [f32; 4],
        dpi: f32,
        light: bool,
        settings: &Settings,
    ) -> Result<Self> {
        let window = Popup::embedded(instance, parent, bounds, [WIDTH, 83.], dpi, 1., light)?;
        Self::mount(
            window,
            instance,
            Page::Lighting,
            RECT::default(),
            POINT::default(),
            settings,
            Some((parent, bounds, dpi)),
            Snapshot::default(),
        )
    }

    fn mount(
        window: Popup,
        instance: HINSTANCE,
        page: Page,
        work: RECT,
        anchor: POINT,
        settings: &Settings,
        host: Option<(HWND, [f32; 4], f32)>,
        snapshot: Snapshot,
    ) -> Result<Self> {
        let modules = settings.preferences.quick_controls & 203;
        let scale = window.scale;
        let header_font = popup::ui_font(13.5, scale, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let (fonts, center_font, right_font) = panel_text_formats(scale)?;
        let now = Instant::now();
        let mut panel = Self {
            fonts,
            compact_primary_font: popup::ui_font(12.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?,
            header_font,
            center_font,
            right_font,
            device_font: popup::font(13., scale, DWRITE_FONT_WEIGHT_MEDIUM)?,
            icons: HashMap::new(),
            window,
            host,
            instance,
            anchor,
            work,
            page,
            modules,
            available_modules: available_modules(settings.preferences.lighting_enabled),
            state: snapshot,
            controls: settings.appearance.controls,
            default_controls: settings.default_controls(),
            choices: Vec::new(),
            selected: None,
            areas: Vec::new(),
            hover: None,
            pressed: None,
            requested_power: None,
            verify_power_at: None,
            offset: 0,
            user_drag: None,
            user_drag_offset: 0.,
            volume_drag: None,
            volume_changed_since_scan: false,
            task: None,
            sensors: None,
            overview_light: None,
            next_poll: now + Duration::from_millis(1500),
            access: None,
            message: None,
            light: lighting_page::State::new(settings.preferences.lighting_enabled),
            low_energy: HashMap::new(),
            input: Zeroizing::new(Vec::new()),
            input_focus: None,
            show_password: false,
            switch_anim: HashMap::new(),
            slider_anim: [0.; 4],
            last_anim: now,
            caret_epoch: now,
            caret_visible: true,
            last_detail_click: None,
        };
        panel.refresh_icons();
        panel.resize()?;
        panel.paint()?;
        panel.scan();
        Ok(panel)
    }

    fn refresh_icons(&mut self) {
        self.icons.clear();
        let canvas = &self.window.canvas;
        for name in ["Wifi", "Bluetooth"] {
            if let Ok(glyph) = Glyph::from_dock_resource(canvas, name) {
                self.icons.insert(name, glyph);
            }
        }
        for (name, path) in [
            (
                "Lighting",
                "M9 18 H15 M9 21 H15 M9 15 C9 13 6 12 6 8 A6 6 0 1 1 18 8 C18 12 15 13 15 15 Z",
            ),
            (
                "Moon",
                "M 19.5,15.5 A 8.5,8.5 0 0 1 8.5,4.5 A 8.5,8.5 0 1 0 19.5,15.5 Z M 17,3 V 9 M 14,6 H 20 M 21,10 V 14 M 19,12 H 23",
            ),
            (
                "Sun",
                "M 12,7.5 A 4.5,4.5 0 1 0 12,16.5 A 4.5,4.5 0 1 0 12,7.5 Z M 12,2.5 V 4.8 M 12,19.2 V 21.5 M 5.3,5.3 L 6.9,6.9 M 17.1,17.1 L 18.7,18.7 M 2.5,12 H 4.8 M 19.2,12 H 21.5 M 5.3,18.7 L 6.9,17.1 M 17.1,6.9 L 18.7,5.3",
            ),
            (
                "Dark",
                "M 19.5,14.5 A 7.8,7.8 0 1 1 9.5,4.5 A 6.2,6.2 0 0 0 19.5,14.5 Z",
            ),
            (
                "Dock",
                "M 3,5 H 21 V 19 H 3 Z M 6.5,15.5 H 17.5",
            ),
            ("Forward", "M 9,5 L 16,12 L 9,19"),
            ("Back", "M 15,5 L 8,12 L 15,19"),
            ("Refresh", "M 20,4 V 9 H 15 M 20,9 A 8,8 0 1 0 20,15"),
            ("Check", "M 5,12.5 L 10,17.5 L 19,7.5"),
            ("Eye", "M 2,12 C 5,6.5 9,5 12,5 C 15,5 19,6.5 22,12 C 19,17.5 15,19 12,19 C 9,19 5,17.5 2,12 Z M 12,9 A 3,3 0 1 0 12,15 A 3,3 0 1 0 12,9 Z"),
            ("EyeOff", "M 3,3 L 21,21 M 10.6,10.6 A 3,3 0 0 0 13.4,13.4 M 6.5,6.7 C 4.5,8.1 3,10 2,12 C 5,17.5 9,19 12,19 C 14,19 15.8,18.4 17.5,17.3 M 9.9,5.3 C 10.6,5.1 11.3,5 12,5 C 15,5 19,6.5 22,12 C 21.3,13.3 20.4,14.5 19.3,15.5"),
        ] {
            if let Ok(glyph) = Glyph::new(canvas, path) {
                self.icons.insert(name, glyph);
            }
        }
        for (name, muted) in [("Volume", false), ("Muted", true)] {
            if let Ok(glyph) = Glyph::volume(canvas, muted) {
                self.icons.insert(name, glyph);
            }
        }
    }

    fn resize(&mut self) -> Result<()> {
        let grouped = self.page == Page::Lighting && self.light.grouped();
        let (width, zoom) = self.host.filter(|_| grouped).map_or((WIDTH, 1.), |(_, b, _)| {
            self.light.cards.desktop_size([b[2] - b[0], b[3] - b[1]])
        });
        let height = if self.page == Page::Lighting {
            self.light.height(width)
        } else {
            let lamp_pair = self.page == Page::Overview
                && self.light.devices.len() == 2
                && self.modules & self.available_modules & LIGHTING_MODULE != 0;
            if self.page == Page::Overview {
                overview_height(self.modules, self.available_modules, lamp_pair)
            } else {
                panel_height(
                    self.page,
                    self.modules,
                    self.available_modules,
                    self.choices.len(),
                )
            }
        };
        if (self.window.height - height).abs() <= 0.01 && (self.window.width - width).abs() <= 0.01
        {
            return Ok(());
        }
        if let Some((parent, mut bounds, dpi)) = self.host {
            if !grouped {
                bounds[0] += 12.;
                bounds[1] += 24.;
                bounds[2] = (bounds[2] - 326.).max(bounds[0] + 1.);
            }
            let old_scale = self.window.scale;
            self.window = Popup::embedded(
                self.instance,
                parent,
                bounds,
                [width, height],
                dpi,
                zoom,
                self.window.light,
            )?;
            if (old_scale - self.window.scale).abs() > 0.001 {
                (self.fonts, self.center_font, self.right_font) = panel_text_formats(self.window.scale)?;
            }
        } else {
            self.window.resize(height)?;
            self.window.place_above(self.anchor, self.work, true);
        }
        self.light.reset_bitmap(&self.window);
        if self.input_focus.is_some() {
            self.window.focus_text();
        }
        self.refresh_icons();
        Ok(())
    }

    pub fn hwnd(&self) -> HWND {
        self.window.hwnd()
    }

    pub(crate) fn capture(&self, path: &std::path::Path) -> std::io::Result<()> {
        self.window.canvas.preview_bmp(path)
    }

    pub(crate) fn snapshot(&self) -> Snapshot {
        self.state.clone()
    }
    pub fn repaint(&mut self) -> Result<()> {
        self.paint()
    }
    pub fn light_snapshot(&self) -> Option<&crate::lighting::Snapshot> {
        self.light
            .snapshot
            .as_ref()
            .filter(|_| !self.light.grouped())
    }
    pub fn light_preview(&self) -> Option<crate::lighting::Snapshot> {
        if self.light.grouped() {
            None
        } else {
            self.light.preview_snapshot()
        }
    }
    pub fn light_height(&self) -> f32 {
        (self.window.height - self.window.top()) * self.window.scale
            / self.host.map_or(self.window.scale, |(_, _, dpi)| dpi)
    }
    pub fn light_adjusting(&self) -> bool {
        self.user_drag.is_some()
    }
    pub fn refresh_lights(&mut self) {
        self.discover_lights();
    }
    pub fn contains(&self, point: POINT) -> bool {
        self.window.local(point).is_some()
    }
    pub fn tick(&mut self, now: Instant) -> Result<bool> {
        self.window.tick(now)
    }
    pub fn begin_close(&mut self) {
        self.end_volume_drag();
        self.clear_input();
        self.window.begin_close();
    }
    pub fn is_closed(&self) -> bool {
        self.window.is_closed()
    }
    pub fn page(&self) -> Page {
        self.page
    }

    pub fn typing(&self) -> bool {
        self.input_focus.is_some()
    }

    fn wifi_password(&self) -> bool {
        matches!(self.selected.and_then(|index| self.choices.get(index)), Some(Device::Wifi(row)) if row.can_connect() && row.needs_password())
    }

    fn focus_input(&mut self) {
        self.caret_epoch = Instant::now();
        self.caret_visible = true;
        if self.input_focus.is_none() {
            self.input_focus = Some(self.window.focus_text());
        }
    }

    fn clear_input(&mut self) {
        self.input.zeroize();
        self.show_password = false;
        if let Some(editor) = &mut self.light.editor {
            editor.field = None;
        }
        if let Some(previous) = self.input_focus.take() {
            self.window.end_text_focus(previous);
        }
    }

    pub fn input_char(&mut self, code: u16) -> Result<Option<Change>> {
        if !self.typing() {
            return Ok(None);
        }
        self.caret_epoch = Instant::now();
        self.caret_visible = true;
        if self.page == Page::Lighting {
            if let Some(editor) = self
                .light
                .editor
                .as_mut()
                .filter(|editor| editor.field.is_some())
            {
                if matches!(code, 13 | 27) {
                    self.clear_input();
                } else if code == 22 {
                    if let Some(text) = read_clipboard_text() {
                        for unit in text.encode_utf16() {
                            if unit >= 32 {
                                editor.enter(unit);
                            }
                        }
                    }
                } else {
                    editor.enter(code);
                }
                self.paint()?;
                return Ok(None);
            }
        }
        match code {
            8 => {
                if let Some(byte) = self.input.last_mut() {
                    byte.zeroize();
                }
                self.input.pop();
            }
            21 | 127 => {
                self.input.zeroize();
            }
            22 => {
                if let Some(text) = read_clipboard_text() {
                    for ch in text.chars() {
                        let c = ch as u32;
                        if (32..=126).contains(&c) {
                            if self.page == Page::Wifi && self.input.len() < 64 {
                                self.input.push(c as u8);
                            } else if self.page == Page::Lighting
                                && self.input.len() < 7
                                && ((c as u8).is_ascii_hexdigit()
                                    || c == 35 && self.input.is_empty())
                            {
                                self.input.push(c as u8);
                            }
                        }
                    }
                }
            }
            13 if self.page == Page::Lighting => {
                let value = std::str::from_utf8(&self.input)
                    .ok()
                    .map(|text| text.trim_start_matches('#'))
                    .filter(|text| text.len() == 6)
                    .and_then(|text| u32::from_str_radix(text, 16).ok());
                if let Some(value) = value {
                    self.clear_input();
                    self.write_light("color", serde_json::json!(value));
                } else {
                    self.message = Some("请输入六位 HEX 颜色。");
                }
            }
            13 => self.connect_selected(),
            27 => self.clear_input(),
            32..=126 if self.page == Page::Wifi && self.input.len() < 64 => {
                self.input.push(code as u8)
            }
            32..=126
                if self.page == Page::Lighting
                    && self.input.len() < 7
                    && ((code as u8).is_ascii_hexdigit()
                        || code == 35 && self.input.is_empty()) =>
            {
                self.input.push(code as u8)
            }
            _ => {}
        }
        self.paint()?;
        Ok(None)
    }
    pub fn status(&self) -> (bool, bool, bool) {
        (
            self.state.volume.is_some(),
            self.state.radios.wifi.is_some(),
            self.state.radios.bluetooth.is_some(),
        )
    }

    pub fn verification(&self) -> serde_json::Value {
        serde_json::json!({
            "devices": self.choices.len(),
            "connected": self.choices.iter().filter(|row| match row {
                Device::Wifi(row) => row.connected,
                Device::Bluetooth(row) => row.connected,
                Device::Audio(row) => row.selected,
                Device::App(_) => false,
            }).count(),
            "pending": self.task.is_some(),
            "password_field_visible": self.wifi_password(),
            "password_filled": self.page == Page::Wifi && !self.input.is_empty(),
            "light": self.light.snapshot.as_ref().map(|item| &item.values),
            "light_online": self.light.can_toggle(),
            "message": self.message,
            "audio_default": self.choices.iter().position(|row| matches!(row, Device::Audio(row) if row.selected)),
            "wifi_password_rows": self.choices.iter().enumerate().filter_map(|(i, row)| matches!(row, Device::Wifi(row) if row.can_connect() && row.needs_password()).then_some(i)).collect::<Vec<_>>(),
            "bluetooth_rows": self.choices.iter().filter_map(|row| match row {
                Device::Bluetooth(row) => Some((row.paired, row.connected)),
                _ => None,
            }).collect::<Vec<_>>(),
        })
    }

    pub fn hover(&mut self, point: POINT) -> Result<()> {
        if self.volume_drag.is_some() || self.user_drag.is_some() {
            return Ok(());
        }
        let target = self.hit(point);
        if target != self.hover {
            self.hover = target;
            self.paint()?;
        }
        Ok(())
    }

    pub fn scroll(&mut self, clicks: i32) -> Result<()> {
        if self.page == Page::Lighting && self.light.scroll(clicks, self.window.width) {
            self.paint()?;
            return Ok(());
        }
        let next = (self.offset as i32 - clicks)
            .clamp(0, self.choices.len().saturating_sub(5) as i32) as usize;
        if next != self.offset {
            self.offset = next;
            self.paint()?;
        }
        Ok(())
    }

    pub fn wheel(&mut self, point: POINT, delta: i16) -> Result<Option<Change>> {
        let hit = self.hit(point);
        let steps = f32::from(delta) / 120.;
        if self.volume_drag.is_none()
            && matches!(hit, Some(Hit::Volume | Hit::Mute))
        {
            if let Some(volume) = self.state.volume {
                self.set_slider_volume(volume.level + steps * 0.02)?;
            }
            return Ok(None);
        }
        if self.user_drag.is_none()
            && let Some(Hit::Appearance(index)) = hit
        {
            let step = f64::from(steps);
            match index {
                0 => self.controls.set_size_percent(self.controls.dock_scale * 100. + step * 5.),
                1 => self.controls.hover_scale = ((self.controls.hover_scale + step * 0.05) * 100.).round().clamp(100., 175.) / 100.,
                _ => self.controls.bottom_gap = (self.controls.bottom_gap + step * 2.).round().clamp(0., 48.),
            }
            self.paint()?;
            return Ok(Some(Change::Appearance(self.controls)));
        }
        self.scroll(i32::from(delta) / 120)?;
        Ok(None)
    }

    fn set_slider_volume(&mut self, level: f32) -> Result<()> {
        let level = level.clamp(0., 1.);
        let Some(volume) = self.state.volume.as_mut() else { return Ok(()) };
        if (volume.level - level).abs() < f32::EPSILON { return Ok(()); }
        let result = match &self.volume_drag {
            Some(drag) => devices::set_endpoint_volume(&drag.endpoint, level),
            None => devices::set_volume(level),
        };
        if result.is_ok() {
            volume.level = level;
            self.volume_changed_since_scan = true;
            self.paint()?;
        }
        Ok(())
    }

    pub fn dragging_volume(&self) -> bool {
        self.volume_drag.is_some() || self.user_drag.is_some()
    }

    pub fn adjusting_appearance(&self) -> bool {
        matches!(self.user_drag, Some(Hit::Appearance(_)))
    }

    fn end_volume_drag(&mut self) {
        if self.volume_drag.take().is_some() {
            self.pressed = None;
            if unsafe { GetCapture() } == self.hwnd() {
                let _ = unsafe { ReleaseCapture() };
            }
        }
    }

    pub fn down(&mut self, point: POINT) -> Result<Option<Change>> {
        let hit = self.hit(point);
        self.pressed = hit;
        self.hover = hit;
        if hit == Some(Hit::Volume) {
            if self.state.volume.is_some()
                && let Ok(endpoint) = devices::volume_endpoint()
            {
                self.volume_drag = Some(VolumeDrag {
                    endpoint,
                    grab_offset: 0.,
                });
                unsafe { SetCapture(self.hwnd()) };
                return self.drag(point);
            }
            return Ok(None);
        }
        if let Some(Hit::Appearance(index)) = hit {
            self.clear_input();
            let progress = match index {
                0 => self.controls.dock_scale - 0.5,
                1 => (self.controls.hover_scale - 1.) / 0.75,
                _ => self.controls.bottom_gap / 48.,
            } as f32;
            let thumb = DOCK_SLIDER_LEFT + progress * (DOCK_SLIDER_RIGHT - DOCK_SLIDER_LEFT);
            let offset = self.window.client(point).0 - thumb;
            self.user_drag_offset = if offset.abs() <= VOLUME_THUMB_RADIUS + 3. { offset } else { 0. };
            self.user_drag = hit;
            unsafe { SetCapture(self.hwnd()) };
            if self.user_drag_offset == 0. {
                return self.drag(point);
            }
            self.paint()?;
            return Ok(None);
        }
        if matches!(
            hit,
            Some(Hit::Light(
                lighting_page::Hit::Adjust(_)
                    | lighting_page::Hit::Card(
                        _,
                        lamp_cards::Action::Brightness | lamp_cards::Action::Temperature
                    )
            ))
        ) {
            self.clear_input();
            self.user_drag_offset = 0.;
            self.user_drag = hit;
            unsafe { SetCapture(self.hwnd()) };
            return self.drag(point);
        }
        if self.pressed.is_some() {
            self.paint()?;
        }
        Ok(None)
    }

    pub fn drag(&mut self, point: POINT) -> Result<Option<Change>> {
        let (x, y) = self.window.client(point);
        if let Some(drag) = &self.volume_drag {
            let level = (x - drag.grab_offset - VOLUME_LEFT) / (VOLUME_RIGHT - VOLUME_LEFT);
            self.set_slider_volume((level * 100.).round() / 100.)?;
            return Ok(None);
        }
        match self.user_drag {
            Some(Hit::Appearance(index)) => {
                let previous = self.controls;
                let position = f64::from(
                    ((x - self.user_drag_offset - DOCK_SLIDER_LEFT)
                        / (DOCK_SLIDER_RIGHT - DOCK_SLIDER_LEFT))
                        .clamp(0., 1.),
                );
                match index {
                    0 => self.controls.set_size_percent(50. + position * 100.),
                    1 => self.controls.hover_scale = (100. + position * 75.).round() / 100.,
                    _ => self.controls.bottom_gap = (position * 48.).round(),
                }
                if previous == self.controls {
                    return Ok(None);
                }
                self.paint()?;
                return Ok(Some(Change::Appearance(self.controls)));
            }
            Some(Hit::Light(lighting_page::Hit::Card(key, action))) => {
                self.light.cards.adjust(key, action, x, &self.window);
                self.paint()?;
            }
            Some(Hit::Light(lighting_page::Hit::Adjust(control))) => {
                self.light.preview(control, x, y);
                if let Some(value) = self.light.commit(control)
                    && self.detail_lamp().is_some()
                {
                    self.send_detail_value(control.property(), value);
                }
                self.paint()?;
            }
            _ => {}
        }
        Ok(None)
    }

    pub fn up(&mut self, point: POINT) -> Result<Option<Change>> {
        if self.volume_drag.is_some() {
            let change = self.drag(point);
            self.end_volume_drag();
            let _ = self.paint();
            return change;
        }
        let pressed = self.pressed.take();
        if self.user_drag.is_some() {
            let mut result = self.drag(point)?;
            if self.adjusting_appearance() {
                result = Some(Change::Appearance(self.controls));
            }
            if let Some(Hit::Light(lighting_page::Hit::Adjust(control))) = self.user_drag {
                if let Some(value) = self.light.commit(control) {
                    self.write_light(control.property(), serde_json::json!(value));
                }
            }
            self.user_drag = None;
            self.user_drag_offset = 0.;
            if unsafe { GetCapture() } == self.hwnd() {
                let _ = unsafe { ReleaseCapture() };
            }
            let _ = self.paint();
            return Ok(result);
        }
        let Some(hit) = self.hit(point).filter(|hit| Some(*hit) == pressed) else {
            self.paint()?;
            return Ok(None);
        };
        let mut change = None;
        match hit {
            Hit::Page(page) => self.open_page(page, None)?,
            Hit::OpenLamp(key) => self.open_page(Page::Lighting, Some(key))?,
            Hit::Edit(flag) => {
                self.modules ^= flag;
                change = Some(Change::Modules(self.modules));
            }
            Hit::Radio(flag) => self.toggle_radio(flag),
            Hit::Night if self.task.is_none() => {
                if let Some(enabled) = self.state.night {
                    self.state.night = Some(!enabled);
                    self.submit(move || {
                        let changed = devices::set_night_light(!enabled);
                        Reply::Night(devices::night_light(), changed)
                    });
                }
            }
            Hit::DarkMode if self.task.is_none() => {
                if let Some(dark) = self.state.dark_mode {
                    let next = !dark;
                    self.state.dark_mode = Some(next);
                    self.submit(move || {
                        let changed = devices::set_system_dark_mode(next);
                        Reply::DarkMode(devices::system_dark_mode(), changed)
                    });
                }
            }
            Hit::Mute if self.task.is_none() => {
                if let Some(volume) = &mut self.state.volume {
                    volume.muted = !volume.muted;
                }
                self.submit(|| {
                    let _ = devices::toggle_mute();
                    Reply::Volume(devices::read_volume().ok())
                });
            }
            Hit::Refresh => {
                self.scan();
            }
            Hit::Detail(index) if self.task.is_none() => {
                let now = Instant::now();
                let is_double = self
                    .last_detail_click
                    .is_some_and(|(prev, at)| prev == index && now.saturating_duration_since(at) <= Duration::from_millis(420));
                self.last_detail_click = Some((index, now));
                if self.selected != Some(index) {
                    self.clear_input();
                }
                self.selected = Some(index);
                self.resize()?;
                if self.page == Page::Audio {
                    if self.choices.get(index).is_some_and(Device::can_apply) {
                        self.connect_selected();
                    }
                } else if is_double && !self.wifi_password() {
                    self.connect_selected();
                } else if self.wifi_password() {
                    self.focus_input();
                }
            }
            Hit::Input => self.focus_input(),
            Hit::TogglePassword => {
                self.show_password = !self.show_password;
                self.caret_epoch = Instant::now();
                self.caret_visible = true;
            }
            Hit::Light(action) => self.light_action(action)?,
            Hit::Apply | Hit::Remove => {
                if let Some(Device::App(app)) = self
                    .selected
                    .and_then(|index| self.choices.get(index))
                    .cloned()
                {
                    change = Some(Change::Background(app, hit == Hit::Apply));
                } else if hit == Hit::Apply {
                    self.connect_selected();
                }
            }
            Hit::Defaults => {
                self.controls = self.default_controls;
                change = Some(Change::Appearance(self.controls));
            }
            Hit::Volume | Hit::Appearance(_) | Hit::Detail(_) | Hit::Night | Hit::DarkMode | Hit::Mute => {}
        }
        self.paint()?;
        Ok(change)
    }

    fn open_page(&mut self, page: Page, lamp: Option<usize>) -> Result<()> {
        self.clear_input();
        self.light.clear_login();
        self.light.cards.focus(lamp);
        self.light.details = false;
        self.light.editor = None;
        self.page = page;
        self.hover = None;
        self.message = None;
        self.selected = None;
        self.last_detail_click = None;
        self.offset = 0;
        self.choices.clear();
        if lamp.is_some() {
            self.overview_light = None;
            self.light.cards.poll(false);
        } else {
            self.scan();
        }
        self.resize()
    }

    fn connect_selected(&mut self) {
        if self.task.is_some() {
            return;
        }
        let Some(device) = self
            .selected
            .and_then(|index| self.choices.get(index))
            .cloned()
        else {
            return;
        };
        if !device.can_apply() {
            return;
        }
        let password = std::mem::take(&mut self.input);
        self.clear_input();
        self.message = Some("正在处理…");
        let page = self.page;
        self.submit(move || match device {
            Device::Wifi(network) => {
                let success = devices::toggle_wifi(&network, &password);
                Reply::Outcome(
                    page,
                    success,
                    if success {
                        "已连接。"
                    } else {
                        "连接未完成，请检查密码和网络信号后重试。"
                    },
                )
            }
            Device::Bluetooth(row) => {
                let (message, session) = devices::connect_bluetooth(&row)
                    .unwrap_or(("操作未完成，请检查设备后重试。", None));
                Reply::Bluetooth(row.id.to_string_lossy(), message, session)
            }
            Device::Audio(row) => Reply::Outcome(
                page,
                devices::select_audio(&row.id).unwrap_or(false),
                "已切换声音输出。",
            ),
            Device::App(_) => unreachable!(),
        });
    }

    fn light_action(&mut self, action: lighting_page::Hit) -> Result<()> {
        use crate::lighting::recipes;
        use lighting_page::Hit as Light;
        if action == Light::Hex {
            self.focus_input();
            return Ok(());
        }
        self.clear_input();
        if let Some(lamp) = self.detail_lamp() {
            use crate::lighting::controls::Change;
            let change = match action {
                Light::Power => lamp
                    .view()
                    .snapshot
                    .and_then(|s| s.power())
                    .map(|p| Change::Power(!p)),
                Light::SeatSensing(enabled) => Some(Change::Seat(enabled)),
                _ => None,
            };
            if let Some(change) = change {
                lamp.change(change);
                self.sync_detail(&lamp);
                return Ok(());
            }
        }
        match action {
            Light::Power => {
                if let Some(power) = self
                    .requested_power
                    .or_else(|| self.light.snapshot.as_ref().and_then(|item| item.power()))
                {
                    self.requested_power = Some(!power);
                    self.verify_power_at = None;
                    self.overview_light = None;
                    if let Some(lamp) = &self.light.snapshot {
                        recipes::stop(&lamp.device.id);
                    }
                    self.submit_power();
                }
            }
            Light::SeatSensing(enabled) => {
                if self.task.is_none()
                    && let Some((client, lamp)) = self.light.operation()
                {
                    self.message = Some("正在更新入座感应…");
                    self.submit(move || {
                        Reply::Light(
                            client
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .set_seat_sensing(lamp, enabled),
                        )
                    });
                }
            }
            Light::Tab(tab) => {
                self.light.tab = tab;
                self.light.offset = 0;
                self.light.editor = None;
                if tab == lighting_page::Tab::Recipes {
                    self.light.recipes.get_or_insert_with(recipes::Store::load);
                }
                self.resize()?;
            }
            Light::Temperature(value) => {
                self.write_light("color-temperature", serde_json::json!(value))
            }
            Light::Brightness(value) => self.write_light("brightness", serde_json::json!(value)),
            Light::Preset(value) => {
                self.light.preview_preset(value);
                self.write_light("color", serde_json::json!(value));
            }
            Light::Scene(value) => self.write_light("mode", serde_json::json!(value)),
            Light::Refresh => self.discover_lights(),
            Light::AllLights => {
                self.light.details = false;
                self.light.editor = None;
                self.light.cards.poll(true);
                self.hover = None;
                self.message = None;
                self.resize()?;
            }
            Light::Card(key, lamp_cards::Action::Details) => {
                if self.task.is_none()
                    && let Some(lamp) = self.light.cards.lamp(key)
                    && let Some(snapshot) = lamp.view().snapshot
                {
                    self.light.details = true;
                    self.overview_light = None;
                    self.verify_power_at = None;
                    self.requested_power = None;
                    self.message = self.light.complete(Ok(snapshot));
                    self.resize()?;
                }
            }
            Light::Card(key, action) => self.light.cards.toggle(key, action),
            Light::Login => {
                if let Some(directory) = crate::lighting::directory() {
                    self.light.login = Some(crate::lighting::auth::Session::start(directory));
                    self.message = None;
                    self.resize()?;
                }
            }
            Light::CancelLogin => {
                self.light.clear_login();
                self.resize()?;
            }
            Light::NewRecipe | Light::EditRecipe(_) => {
                if let (Some(store), Some(lamp)) = (&self.light.recipes, &self.light.snapshot) {
                    let row = if let Light::EditRecipe(index) = action {
                        Some(index)
                    } else {
                        None
                    };
                    self.light.editor = Some(lighting_page::Editor::new(store, row, lamp));
                    self.resize()?;
                }
            }
            Light::Field(index) => {
                if let Some(editor) = &mut self.light.editor {
                    editor.field = Some(index);
                    self.focus_input();
                }
            }
            Light::Effect(effect) => {
                if let Some(editor) = &mut self.light.editor {
                    editor.effect(effect);
                }
            }
            Light::White(white) => {
                if let Some(editor) = &mut self.light.editor {
                    editor.white(white);
                }
            }
            Light::PickEditorColor(color) => {
                if let Some(editor) = &mut self.light.editor {
                    editor.pick_color(color);
                }
            }
            Light::PickEditorTemp(temp) => {
                if let Some(editor) = &mut self.light.editor {
                    editor.pick_temp(temp);
                }
            }
            Light::CaptureCurrent => {
                if let (Some(editor), Some(snapshot)) =
                    (&mut self.light.editor, &self.light.snapshot)
                {
                    editor.capture_from(snapshot);
                }
            }
            Light::CloseEditor => {
                self.light.editor = None;
                self.resize()?;
            }
            Light::SaveRecipe => {
                if let (Some(editor), Some(store)) = (&self.light.editor, &mut self.light.recipes) {
                    match editor
                        .value()
                        .and_then(|recipe| store.save(recipe, editor.row()))
                    {
                        Ok(()) => {
                            self.light.editor = None;
                            self.message = None;
                            self.resize()?;
                        }
                        Err(error) => self.message = Some(error),
                    }
                }
            }
            Light::RunRecipe(index) => {
                if let Some(recipe) = self
                    .light
                    .recipes
                    .as_ref()
                    .and_then(|store| store.entries().get(index))
                    .cloned()
                {
                    self.run_recipe(recipe);
                }
            }
            Light::TryRecipe => {
                if let Some(editor) = &self.light.editor {
                    match editor.value() {
                        Ok(recipe) => self.run_recipe(recipe),
                        Err(error) => self.message = Some(error),
                    }
                }
            }
            Light::RemoveRecipe(index) => {
                if let Some(store) = &mut self.light.recipes {
                    self.message = store.remove(index).err();
                    self.light.offset = self
                        .light
                        .offset
                        .min(store.entries().len().saturating_sub(8));
                }
            }
            Light::UndoRecipe => {
                if let Some(store) = &mut self.light.recipes {
                    self.message = store.undo().err();
                }
            }
            Light::StopRecipe => {
                if let Some(lamp) = &self.light.snapshot {
                    recipes::stop(&lamp.device.id);
                }
                self.scan_light();
            }
            _ => {}
        }
        Ok(())
    }

    fn detail_lamp(&self) -> Option<std::sync::Arc<crate::lighting::controls::Lamp>> {
        if self.page != Page::Lighting || !self.light.details {
            return None;
        }
        self.light
            .cards
            .by_device(&self.light.snapshot.as_ref()?.device.id)
    }

    fn sync_detail(&mut self, lamp: &crate::lighting::controls::Lamp) {
        let view = lamp.view();
        if let Some(snapshot) = view.snapshot {
            self.light.complete(Ok(snapshot));
        }
        self.message = view.error.or(view.pending.then_some("正在同步…"));
        if !view.online {
            self.light
                .complete(Err(view.error.unwrap_or("灯具暂时离线")));
        }
    }

    fn send_detail_value(&self, name: &str, value: u32) -> bool {
        use crate::lighting::controls::Change;
        let Some(lamp) = self.detail_lamp() else {
            return false;
        };
        let change = match name {
            "brightness" => Change::Brightness(value),
            "color-temperature" => Change::Temperature(value),
            "color" => Change::Color(value),
            "mode" => Change::Mode(value),
            _ => return false,
        };
        lamp.change(change);
        true
    }

    fn write_light(&mut self, name: &'static str, value: serde_json::Value) {
        if let Some(n) = value.as_u64().and_then(|v| u32::try_from(v).ok())
            && self.send_detail_value(name, n)
        {
            if let Some(lamp) = self.detail_lamp() {
                self.sync_detail(&lamp);
            }
            return;
        }
        if self.task.is_some() {
            return;
        }
        if let Some((client, snapshot)) = self.light.operation() {
            if snapshot.writable(name).is_none() {
                return;
            }
            crate::lighting::recipes::stop(&snapshot.device.id);
            self.message = Some("正在调节…");
            self.submit(move || {
                Reply::Light(
                    client
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .apply(snapshot, name, value),
                )
            });
        }
    }

    fn submit_power(&mut self) {
        if self.task.is_some() {
            return;
        }
        let Some(power) = self.requested_power else {
            return;
        };
        let Some((client, snapshot)) = self.light.operation() else {
            return;
        };
        let needs_read = !self.light.power_is_current();
        self.submit(move || {
            let update = |client: &mut crate::lighting::Client| {
                let (snapshot, target) = if needs_read {
                    let fresh = client.read(snapshot.clone())?;
                    let current = fresh.power().ok_or("灯具没有返回当前开关状态。")?;
                    (fresh, !current)
                } else {
                    (snapshot.clone(), power)
                };
                client.set_power(snapshot, target)
            };
            let result = match client.try_lock() {
                Ok(mut client) => update(&mut client),
                Err(std::sync::TryLockError::Poisoned(error)) => update(&mut error.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => crate::lighting::directory()
                    .ok_or("无法读取灯具配置。")
                    .and_then(|directory| update(&mut crate::lighting::Client::new(directory))),
            };
            Reply::Power(power, result)
        });
    }

    fn run_recipe(&mut self, recipe: crate::lighting::recipes::Recipe) {
        if self.task.is_some() {
            return;
        }
        if let Some((client, snapshot)) = self.light.operation() {
            self.message = Some("正在应用灯效…");
            self.submit(move || {
                Reply::Recipe(crate::lighting::recipes::start(recipe, snapshot, client))
            });
        }
    }

    fn hit(&self, point: POINT) -> Option<Hit> {
        let (x, y) = self.window.local(point)?;
        self.areas
            .iter()
            .rev()
            .find(|area| {
                let [l, t, r, b] = area.bounds;
                x >= l && x < r && y >= t && y < b
            })
            .map(|area| area.action)
    }

    pub fn poll(&mut self, now: Instant) -> Result<Option<(Controls, bool)>> {
        self.window.tick(now)?;
        let mut appearance = None;
        if self.volume_drag.is_some() {
            let mut cursor = POINT::default();
            if unsafe { GetCapture() } != self.hwnd() {
                self.end_volume_drag();
            } else if unsafe { GetCursorPos(&mut cursor) }.is_ok() {
                // An inactive popup can stop receiving pointer messages outside its window.
                if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } >= 0 {
                    self.up(cursor)?;
                } else if !self.contains(cursor) {
                    self.drag(cursor)?;
                }
            }
        }
        if self.user_drag.is_some() {
            let mut cursor = POINT::default();
            if unsafe { GetCapture() } != self.hwnd() {
                if self.adjusting_appearance() {
                    appearance = Some((self.controls, true));
                }
                self.user_drag = None;
                self.user_drag_offset = 0.;
                self.pressed = None;
            } else if unsafe { GetCursorPos(&mut cursor) }.is_ok() && !self.contains(cursor) {
                // Inside the popup, use its mouse messages. An inactive popup can read
                // zero from GetAsyncKeyState even while the button is held.
                let key = i32::from(VK_LBUTTON.0);
                let released = unsafe { GetKeyState(key) >= 0 && GetAsyncKeyState(key) >= 0 };
                let change = if released { self.up(cursor)? } else { self.drag(cursor)? };
                if let Some(Change::Appearance(controls)) = change {
                    appearance = Some((controls, released));
                }
            }
        }
        let cards_visible = self.page == Page::Lighting && self.light.has_cards()
            || self.page == Page::Overview
                && self.light.devices.len() == 2
                && self.modules & self.available_modules & LIGHTING_MODULE != 0;
        let mut changed = cards_visible && self.light.cards.poll(false);
        if changed
            && self.user_drag.is_none()
            && self.task.is_none()
            && let Some(lamp) = self.detail_lamp()
        {
            self.sync_detail(&lamp);
        }
        if self.hover.is_some() && self.user_drag.is_none() && self.volume_drag.is_none() {
            let mut cursor = POINT::default();
            if unsafe { GetCursorPos(&mut cursor) }.is_ok() && self.window.local(cursor).is_none() {
                self.hover = None;
                changed = true;
            }
        }
        if self.pressed.is_some()
            && self.user_drag.is_none()
            && self.volume_drag.is_none()
            && unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } >= 0
            && self.hover.is_none()
        {
            self.pressed = None;
            changed = true;
        }
        let dt = now
            .saturating_duration_since(self.last_anim)
            .as_secs_f32()
            .clamp(0.001, 0.05);
        self.last_anim = now;
        let factor = 1. - (-dt * 20.).exp();
        let switch_targets = [
            (1u32, self.state.radios.wifi == Some(true)),
            (2, self.state.radios.bluetooth == Some(true)),
            (8, self.state.night == Some(true)),
            (
                LIGHTING_MODULE,
                self.requested_power
                    .or_else(|| self.light.summary().1)
                    .unwrap_or(false),
            ),
            (1001, self.modules & 1 != 0),
            (1002, self.modules & 2 != 0),
            (1008, self.modules & 8 != 0),
            (1064, self.modules & 64 != 0),
            (1128, self.modules & LIGHTING_MODULE != 0),
        ];
        for (key, on) in switch_targets {
            let target = if on { 1. } else { 0. };
            if let Some(val) = self.switch_anim.get_mut(&key) {
                let delta = target - *val;
                if delta.abs() > 0.004 {
                    *val += delta * factor;
                    changed = true;
                } else if (*val - target).abs() > 0. {
                    *val = target;
                    changed = true;
                }
            }
        }
        let slider_targets = [
            self.volume_drag.is_some() || self.hover == Some(Hit::Volume),
            self.user_drag == Some(Hit::Appearance(0)) || self.hover == Some(Hit::Appearance(0)),
            self.user_drag == Some(Hit::Appearance(1)) || self.hover == Some(Hit::Appearance(1)),
            self.user_drag == Some(Hit::Appearance(2)) || self.hover == Some(Hit::Appearance(2)),
        ];
        for (anim, active) in self.slider_anim.iter_mut().zip(slider_targets) {
            let target = if active { 1. } else { 0. };
            let delta = target - *anim;
            if delta.abs() > 0.004 {
                *anim += delta * factor;
                changed = true;
            } else if (*anim - target).abs() > 0. {
                *anim = target;
                changed = true;
            }
        }
        if self.typing() {
            let visible = ((now.saturating_duration_since(self.caret_epoch).as_millis() / 520) % 2) == 0;
            if visible != self.caret_visible {
                self.caret_visible = visible;
                changed = true;
            }
        }
        if let Some(snapshot) = poll_job(&mut self.sensors)
            && self.task.is_none()
        {
            self.state = Snapshot {
                volume: if self.volume_drag.is_some() || self.volume_changed_since_scan {
                    self.state.volume
                } else {
                    snapshot.volume
                },
                ..snapshot
            };
            changed = true;
        }
        if let Some(result) = poll_job(&mut self.overview_light)
            && self.task.is_none()
        {
            self.light.complete(result);
            self.resize()?;
            changed = true;
        }
        if let Some(update) = self
            .light
            .login
            .as_ref()
            .and_then(|session| session.replies.try_recv().ok())
        {
            use crate::lighting::auth::Update;
            changed = true;
            match update {
                Update::Code(bytes) => {
                    if self.light.set_qr(&self.window, bytes).is_err() {
                        self.light.clear_login();
                        self.message = Some("无法显示二维码，请重新获取。");
                        self.resize()?;
                    }
                }
                Update::Finished(result) => {
                    self.light.clear_login();
                    self.resize()?;
                    if let Err(error) = result {
                        self.message = Some(error);
                    } else {
                        self.discover_lights();
                    }
                }
            }
        }
        if let Some(task) = &self.task {
            match task.try_recv() {
                Ok(reply) => {
                    self.task = None;
                    changed = true;
                    match reply {
                        Reply::Night(value, changed) => {
                            self.state.night = value;
                            self.message = (!changed).then_some("无法切换夜间模式。");
                        }
                        Reply::DarkMode(value, changed) => {
                            self.state.dark_mode = value;
                            self.message = (!changed).then_some("无法切换深色/浅色模式。");
                        }
                        Reply::Volume(value) => {
                            if let (Some(current), Some(actual)) = (&mut self.state.volume, value) {
                                current.muted = actual.muted;
                            } else {
                                self.state.volume = value;
                            }
                            self.volume_changed_since_scan = true;
                        }
                        Reply::Power(power, result) => {
                            let success = result.is_ok();
                            let actual = result.as_ref().ok().and_then(|snapshot| snapshot.power());
                            self.message = self.light.complete(result);
                            if self.requested_power == Some(power) || !success {
                                self.requested_power = None;
                                self.verify_power_at =
                                    success.then(|| now + Duration::from_millis(600));
                            } else if actual.is_some_and(|actual| actual != power) {
                                self.requested_power = self.requested_power.map(|target| !target);
                            }
                        }
                        Reply::Details(page, rows, radios) if page == self.page => {
                            if let Some(radios) = radios {
                                self.state.radios = radios;
                            }
                            if page == Page::Wifi {
                                self.state.wifi_name = rows.iter().find_map(|row| match row {
                                    Device::Wifi(network) if network.connected => {
                                        Some(network.name.clone())
                                    }
                                    _ => None,
                                });
                            }
                            self.clear_input();
                            self.choices = rows;
                            self.selected = None;
                            self.offset = 0;
                            self.resize()?;
                        }
                        Reply::Outcome(page, success, message) if page == self.page => {
                            self.message = Some(if success || page == Page::Wifi {
                                message
                            } else {
                                "操作未完成，请检查设备状态。"
                            });
                            if success || page != Page::Wifi {
                                self.scan();
                            }
                        }
                        Reply::Bluetooth(id, message, session) => {
                            if let Some(session) = session {
                                self.low_energy.insert(id, session);
                            }
                            if self.page == Page::Bluetooth {
                                self.message = Some(message);
                            }
                            self.scan();
                        }
                        Reply::Light(result) => {
                            self.message = self.light.complete(result);
                            self.resize()?;
                            if !matches!(self.page, Page::Lighting | Page::Overview) {
                                self.scan();
                            }
                        }
                        Reply::LightList(result) => {
                            if let Ok(saved) = &result {
                                if self
                                    .light
                                    .snapshot
                                    .as_ref()
                                    .is_none_or(|lamp| lamp.device.id != saved.snapshot.device.id)
                                {
                                    self.requested_power = None;
                                    self.verify_power_at = None;
                                    self.clear_input();
                                }
                            }
                            let focused = self.light.cards.focused();
                            self.message = self.light.complete_discovery(result);
                            if focused.is_some() && self.light.cards.focused().is_none() {
                                self.light.details = false;
                                self.light.editor = None;
                                self.page = Page::Overview;
                            }
                            self.resize()?;
                            if !matches!(self.page, Page::Lighting | Page::Overview) {
                                self.scan();
                            }
                        }
                        Reply::Recipe(result) => {
                            self.message = match result {
                                Ok(Some(snapshot)) => self.light.complete(Ok(snapshot)),
                                Ok(None) => None,
                                Err(error) => Some(error),
                            };
                            if !matches!(self.page, Page::Lighting | Page::Overview) {
                                self.scan();
                            }
                        }
                        _ => self.scan(),
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.task = None;
                    changed = true;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        self.submit_power();
        if self.verify_power_at.is_some_and(|due| now >= due) && self.task.is_none() {
            self.verify_power_at = None;
            self.read_light_in_background();
        }
        if now >= self.next_poll {
            self.next_poll = now + Duration::from_millis(1500);
            if self.host.is_none() && self.task.is_none() {
                self.read_sensors();
            }
            if self.page == Page::Overview && self.task.is_none() {
                self.scan();
            } else if self.page == Page::Lighting
                && self.light.devices.len() <= 1
                && self.light.cards.focused().is_none()
                && self.task.is_none()
                && self
                    .light
                    .needs_refresh_after(if self.host.is_some() { 4 } else { 6 })
                && !self.typing()
                && self.user_drag.is_none()
            {
                self.scan_light();
            }
        }
        if changed {
            self.paint()?;
        }
        Ok(appearance)
    }

    fn scan(&mut self) {
        if self.task.is_some() {
            return;
        }
        let page = self.page;
        match page {
            Page::Overview => {
                self.read_sensors();
                if self.modules & self.available_modules & LIGHTING_MODULE != 0
                    && self.light.devices.len() <= 1
                    && self.light.needs_refresh()
                {
                    self.read_light_in_background();
                }
            }
            Page::Lighting
                if crate::lighting::directory()
                    .is_some_and(|path| path.join("account.dat").is_file()) =>
            {
                self.discover_lights()
            }
            Page::Lighting => self.scan_light(),
            Page::Wifi => self.submit(move || {
                let radios = devices::radios().unwrap_or_default();
                Reply::Details(
                    page,
                    if radios.wifi == Some(false) {
                        Vec::new()
                    } else {
                        devices::wifi().into_iter().map(Device::Wifi).collect()
                    },
                    Some(radios),
                )
            }),
            Page::Bluetooth => self.submit(move || {
                let radios = devices::radios().unwrap_or_default();
                Reply::Details(
                    page,
                    if radios.bluetooth == Some(false) {
                        Vec::new()
                    } else {
                        devices::bluetooth()
                            .into_iter()
                            .map(Device::Bluetooth)
                            .collect()
                    },
                    Some(radios),
                )
            }),
            Page::Audio => self.submit(move || {
                let mut outputs = devices::audio_outputs().unwrap_or_default();
                outputs.sort_by_key(|output| !output.selected);
                Reply::Details(page, outputs.into_iter().map(Device::Audio).collect(), None)
            }),
            Page::Background => self.submit(move || {
                Reply::Details(
                    page,
                    crate::shell::pin_catalog::background_choices()
                        .into_iter()
                        .map(Device::App)
                        .collect(),
                    None,
                )
            }),
            _ => {}
        }
    }

    fn scan_light(&mut self) {
        if let Some((client, snapshot)) = self.light.operation() {
            self.submit(move || {
                Reply::Light(
                    client
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .read(snapshot),
                )
            });
        }
    }

    fn read_light_in_background(&mut self) {
        if self.overview_light.is_none()
            && let Some((client, snapshot)) = self.light.operation()
        {
            self.overview_light = Some(start_job(move || {
                client
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .read(snapshot)
            }));
        }
    }

    fn discover_lights(&mut self) {
        if self.light.cards.focused().is_some() {
            self.light.cards.poll(true);
            return;
        }
        if self.task.is_some() {
            return;
        }
        if let Some(client) = self.light.client.clone() {
            if self.light.grouped() {
                self.light.cards.poll(true);
            }
            self.overview_light = None;
            let previous = self.light.snapshot.clone();
            self.submit(move || {
                Reply::LightList(
                    client
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .discover(previous),
                )
            });
        }
    }

    fn submit(&mut self, operation: impl FnOnce() -> Reply + Send + 'static) {
        self.task = Some(start_job(operation));
    }

    fn read_sensors(&mut self) {
        if self.sensors.is_none() {
            self.volume_changed_since_scan = false;
            self.sensors = Some(Snapshot::read());
        }
    }

    fn toggle_radio(&mut self, flag: u32) {
        let (kind, current) = match flag {
            1 => (RadioKind::WiFi, self.state.radios.wifi),
            2 => (RadioKind::Bluetooth, self.state.radios.bluetooth),
            _ => return,
        };
        let Some(current) = current else {
            return;
        };
        if self.task.is_some() {
            return;
        }
        let access = self.access;
        let request = if access.is_none() {
            Radio::RequestAccessAsync().ok()
        } else {
            None
        };
        let page = self.page;
        self.submit(move || {
            let access = access
                .or_else(|| request.and_then(|request| request.join().ok()))
                .unwrap_or(RadioAccessStatus::Unspecified);
            let success = devices::set_radio(kind, !current, access).unwrap_or(false);
            Reply::Outcome(page, success, "已更新开关。")
        });
    }

    fn switch_progress(&mut self, key: u32, enabled: Option<bool>) -> f32 {
        let target = if enabled == Some(true) { 1. } else { 0. };
        *self.switch_anim.entry(key).or_insert(target)
    }

    fn paint(&mut self) -> Result<()> {
        self.areas.clear();
        if self.window.is_embedded() {
            let (page, card) = crate::app_window::lighting_surfaces(self.window.light);
            let backdrop = if self.light_snapshot().is_some() { card } else { page };
            self.window.canvas.begin(None, crate::graphics::rgba_color(backdrop))?;
            let p = &self.window;
            let input = self.input_focus.is_some().then_some(self.input.as_slice());
            self.light.paint(
                p,
                &self.fonts,
                &self.center_font,
                &self.right_font,
                &mut self.areas,
                self.hover,
                self.task.is_some(),
                self.requested_power,
                input,
                self.message,
            )?;
            p.canvas.finish()?;
            return self.window.show();
        }
        self.window.surface()?;
        // Pre-seed switch animations before borrowing self.window / self.fonts.
        let mut anim_values = HashMap::new();
        for (key, enabled) in [
            (1u32, self.state.radios.wifi),
            (2, self.state.radios.bluetooth),
            (8, self.state.night),
            (
                LIGHTING_MODULE,
                self.requested_power.or_else(|| self.light.summary().1),
            ),
            (1001, Some(self.modules & 1 != 0)),
            (1002, Some(self.modules & 2 != 0)),
            (1008, Some(self.modules & 8 != 0)),
            (1064, Some(self.modules & 64 != 0)),
            (1128, Some(self.modules & LIGHTING_MODULE != 0)),
        ] {
            anim_values.insert(key, self.switch_progress(key, enabled));
        }

        let [primary, secondary, body] = &self.fonts;
        let p = &self.window;
        let normal = p.ink();
        let muted = p.muted();
        let shade = if p.light { 0 } else { 255 };
        let title_left = if matches!(self.page, Page::Overview | Page::Editor) {
            18.
        } else {
            46.
        };
        let detail_radio = match self.page {
            Page::Wifi => Some((1, self.state.radios.wifi)),
            Page::Bluetooth => Some((2, self.state.radios.bluetooth)),
            _ => None,
        };
        let title_top = if detail_radio.is_some() { 9. } else { 11. };
        let lamp_list_back = self.page == Page::Lighting && self.light.can_return_to_list();
        if self.page != Page::Overview && !lamp_list_back {
            p.text(
                self.page.title(),
                [title_left, title_top, RIGHT - 75., title_top + 24.],
                normal,
                &self.header_font,
            );
        }
        if self.page == Page::Editor {
            let edit_hit = Hit::Page(Page::Overview);
            let edit_rect = [RIGHT - 48., 11., RIGHT, 34.];
            let is_hover = self.hover == Some(edit_hit);
            let is_press = self.pressed == Some(edit_hit);
            let fill_alpha = if is_press {
                if p.light { 26 } else { 34 }
            } else if is_hover {
                if p.light { 18 } else { 24 }
            } else if p.light {
                20
            } else {
                26
            };
            p.tile(edit_rect, 11.5, [shade, shade, shade, fill_alpha]);
            p.stroke(
                edit_rect,
                11.5,
                [shade, shade, shade, if is_hover { 34 } else { 18 }],
            );
            p.text("完成", edit_rect, normal, &self.center_font);
            area(&mut self.areas, edit_rect, edit_hit);
        } else if self.page != Page::Overview {
            let header_y = if detail_radio.is_some() { 27. } else { 23. };
            if !lamp_list_back {
                let back_rect = [12., header_y - 14., 40., header_y + 14.];
                icon_button(
                    p,
                    back_rect,
                    self.hover == Some(Hit::Page(Page::Overview)),
                    self.pressed == Some(Hit::Page(Page::Overview)),
                );
                glyph(&self.icons, "Back", p, [26., header_y], 9.5, normal);
                area(&mut self.areas, back_rect, Hit::Page(Page::Overview));
            }
            if self.page != Page::Dock {
                let action = if self.page == Page::Lighting {
                    Hit::Light(lighting_page::Hit::Refresh)
                } else {
                    Hit::Refresh
                };
                let refresh_rect = [RIGHT - 28., header_y - 14., RIGHT, header_y + 14.];
                icon_button(
                    p,
                    refresh_rect,
                    self.hover == Some(action),
                    self.pressed == Some(action),
                );
                glyph(
                    &self.icons,
                    "Refresh",
                    p,
                    [RIGHT - 14., header_y],
                    11.,
                    normal,
                );
                area(&mut self.areas, refresh_rect, action);
            }
            if let Some((flag, on)) = detail_radio {
                p.text(
                    &if flag == 1 {
                        self.state.wifi_status()
                    } else {
                        radio_summary(on)
                    },
                    [title_left, 31., RIGHT - 88., 47.],
                    muted,
                    secondary,
                );
                let hit = Hit::Radio(flag);
                let anim = anim_values.get(&flag).copied().unwrap_or(0.);
                switch_animated(
                    p,
                    RIGHT - 56.,
                    header_y,
                    on,
                    anim,
                    self.hover == Some(hit),
                    self.pressed == Some(hit),
                );
                if on.is_some() && self.task.is_none() {
                    area(&mut self.areas, switch_target(RIGHT - 56., header_y), hit);
                }
            }
        }
        match self.page {
            Page::Overview => {
                let mask = self.modules & self.available_modules;
                let has_wifi = mask & 1 != 0;
                let has_bt = mask & 2 != 0;
                let has_night = mask & 8 != 0;
                let has_light = mask & LIGHTING_MODULE != 0;
                let has_volume = mask & 64 != 0;
                let lamp_pair = has_light && self.light.devices.len() == 2;
                let has_summary_light = has_light && !lamp_pair;
                let left_count = usize::from(has_wifi) + usize::from(has_bt);
                let right_count = if lamp_pair {
                    2
                } else {
                    usize::from(has_night) + usize::from(has_summary_light)
                };
                let night_full_row = lamp_pair && has_night;
                let has_bento = left_count > 0 || right_count > 0;
                let gap = OVERVIEW_GAP;
                let col_w = (RIGHT - LEFT - gap) / 2.;
                let x_left0 = LEFT;
                let x_left1 = LEFT + col_w;
                let x_right0 = x_left1 + gap;
                let x_right1 = RIGHT;
                let top_y = OVERVIEW_PAD;
                let mut y = top_y;
                let compact_primary = &self.compact_primary_font;

                if has_bento {
                    let tall = left_count == 2 || right_count == 2;
                    let bento_h = if tall { 114. } else { 54. };

                    // Left connectivity group card (Wi-Fi + Bluetooth)
                    if left_count > 0 {
                        let card_rect = if right_count == 0 {
                            [x_left0, y, x_right1, y + bento_h]
                        } else {
                            [x_left0, y, x_left1, y + bento_h]
                        };
                        let name_font = if right_count == 0 { primary } else { compact_primary };
                        macos_card(p, card_rect, 14., false, false, None);
                        let items: Vec<u32> = [has_wifi.then_some(1), has_bt.then_some(2)]
                            .into_iter()
                            .flatten()
                            .collect();
                        let slot_h = bento_h / items.len() as f32;
                        for (idx, flag) in items.into_iter().enumerate() {
                            let sy = y + idx as f32 * slot_h;
                            let slot_rect = [card_rect[0], sy, card_rect[2], sy + slot_h];
                            let (name, glyph_name, subtitle, on, detail_page) = if flag == 1 {
                                (
                                    "Wi-Fi",
                                    "Wifi",
                                    if !self.state.loaded {
                                        "读取中…".into()
                                    } else {
                                        self.state.wifi_status()
                                    },
                                    self.state.radios.wifi,
                                    Page::Wifi,
                                )
                            } else {
                                (
                                    "蓝牙",
                                    "Bluetooth",
                                    if !self.state.loaded {
                                        "读取中…".into()
                                    } else {
                                        radio_summary(self.state.radios.bluetooth)
                                    },
                                    self.state.radios.bluetooth,
                                    Page::Bluetooth,
                                )
                            };
                            let page_hit = Hit::Page(detail_page);
                            let toggle_hit = Hit::Radio(flag);
                            let tone = if on == Some(true) {
                                OrbTone::SystemBlue
                            } else {
                                OrbTone::Neutral
                            };
                            paint_macos_expand_row(
                                p,
                                &self.icons,
                                &mut self.areas,
                                slot_rect,
                                glyph_name,
                                tone,
                                name,
                                &subtitle,
                                name_font,
                                secondary,
                                page_hit,
                                toggle_hit,
                                on.is_some() && self.task.is_none(),
                                self.hover,
                                self.pressed,
                            );
                            if idx == 0 && left_count == 2 {
                                p.tile(
                                    [card_rect[0] + 14., y + slot_h - 0.5, card_rect[2] - 14., y + slot_h + 0.25],
                                    0.,
                                    [shade, shade, shade, if p.light { 10 } else { 14 }],
                                );
                            }
                        }
                    }

                    // Right column: either 2 paired lamps, or Night Light / Summary Light
                    if lamp_pair {
                        let rx0 = if left_count == 0 { x_left0 } else { x_right0 };
                        let name_font = if left_count == 0 { primary } else { compact_primary };
                        let tile_h = (bento_h - gap) / 2.;
                        for i in 0..2 {
                            let Some(lamp) = self.light.cards.by_device(&self.light.devices[i].id) else {
                                continue;
                            };
                            let ty = y + i as f32 * (tile_h + gap);
                            let rect = [rx0, ty, x_right1, ty + tile_h];
                            let view = lamp.view();
                            let power = view.snapshot.as_ref().and_then(|s| s.power());
                            let brightness = view
                                .snapshot
                                .as_ref()
                                .and_then(|s| s.number("brightness"));
                            let subtitle = if let Some(error) = view.error {
                                error.to_string()
                            } else if view.pending {
                                "正在同步…".into()
                            } else if !view.online {
                                "正在读取…".into()
                            } else if power == Some(true) {
                                brightness
                                    .map_or_else(|| "已开启".into(), |n| format!("亮度 {n}%"))
                            } else {
                                "已关闭".into()
                            };
                            let page_hit = Hit::OpenLamp(lamp.key);
                            let toggle_hit = Hit::Light(lighting_page::Hit::Card(
                                lamp.key,
                                lamp_cards::Action::Power,
                            ));
                            let is_on = power == Some(true);
                            let tone = if is_on {
                                OrbTone::WarmGold
                            } else {
                                OrbTone::Neutral
                            };
                            let ambient = is_on.then(|| {
                                (brightness.unwrap_or(60) as f32 / 100.).clamp(0.18, 1.)
                            });
                            macos_card(
                                p,
                                rect,
                                14.,
                                self.hover == Some(page_hit),
                                self.pressed == Some(page_hit),
                                ambient,
                            );
                            paint_macos_expand_row(
                                p,
                                &self.icons,
                                &mut self.areas,
                                rect,
                                "Lighting",
                                tone,
                                lamp.device.display_name(),
                                &subtitle,
                                name_font,
                                secondary,
                                page_hit,
                                toggle_hit,
                                power.is_some() && view.online,
                                self.hover,
                                self.pressed,
                            );
                        }
                    } else if right_count > 0 {
                        let mut right_tiles: Vec<u8> = Vec::new();
                        if has_night {
                            right_tiles.push(1);
                        }
                        if has_summary_light {
                            right_tiles.push(2);
                        }
                        let rx0 = if left_count == 0 { x_left0 } else { x_right0 };
                        let name_font = if left_count == 0 { primary } else { compact_primary };
                        let tile_h = if right_tiles.len() == 2 {
                            (bento_h - gap) / 2.
                        } else {
                            bento_h
                        };
                        for (idx, kind) in right_tiles.into_iter().enumerate() {
                            let ty = y + idx as f32 * (tile_h + gap);
                            let rect = [rx0, ty, x_right1, ty + tile_h];
                            if kind == 1 {
                                let on = self.state.night;
                                let subtitle = if !self.state.loaded {
                                    "读取中…".into()
                                } else {
                                    radio_summary(on)
                                };
                                let hit = Hit::Night;
                                let hover = self.hover == Some(hit);
                                let press = self.pressed == Some(hit);
                                let is_on = on == Some(true);
                                let tone = if is_on {
                                    OrbTone::SunsetAmber
                                } else {
                                    OrbTone::Neutral
                                };
                                paint_macos_toggle_card(
                                    p,
                                    &self.icons,
                                    rect,
                                    14.,
                                    "Moon",
                                    tone,
                                    "夜间模式",
                                    &subtitle,
                                    name_font,
                                    secondary,
                                    hover,
                                    press,
                                );
                                if on.is_some() {
                                    area(&mut self.areas, rect, hit);
                                }
                            } else {
                                let (subtitle, on) = self.requested_power.map_or_else(
                                    || self.light.summary(),
                                    |power| ("正在切换…".into(), Some(power)),
                                );
                                let page_hit = Hit::Page(Page::Lighting);
                                let toggle_hit = Hit::Light(lighting_page::Hit::Power);
                                let is_on = on == Some(true);
                                let tone = if is_on {
                                    OrbTone::WarmGold
                                } else {
                                    OrbTone::Neutral
                                };
                                macos_card(
                                    p,
                                    rect,
                                    14.,
                                    self.hover == Some(page_hit),
                                    self.pressed == Some(page_hit),
                                    is_on.then_some(0.65),
                                );
                                paint_macos_expand_row(
                                    p,
                                    &self.icons,
                                    &mut self.areas,
                                    rect,
                                    "Lighting",
                                    tone,
                                    "灯光",
                                    &subtitle,
                                    name_font,
                                    secondary,
                                    page_hit,
                                    toggle_hit,
                                    self.light.devices.len() <= 1
                                        && on.is_some()
                                        && self.light.can_toggle(),
                                    self.hover,
                                    self.pressed,
                                );
                            }
                        }
                    }
                    y += bento_h;
                }

                // Middle row: System Light/Dark Mode (+ Night Light when 2 lamps are paired)
                if y > top_y {
                    y += gap;
                }
                let row_h = 50.;
                let dark = self.state.dark_mode;
                let dark_is_on = dark == Some(true);
                let dark_rect = if night_full_row {
                    [x_left0, y, x_left1, y + row_h]
                } else {
                    [LEFT, y, RIGHT, y + row_h]
                };
                let dark_sub = if !self.state.loaded {
                    "读取中…"
                } else if night_full_row {
                    if dark_is_on { "深色模式" } else { "浅色模式" }
                } else if dark_is_on {
                    "深色模式 · 点击切换浅色"
                } else {
                    "浅色模式 · 点击切换深色"
                };
                let dark_tone = if dark_is_on {
                    OrbTone::SoftIndigo
                } else {
                    OrbTone::SoftDaylight
                };
                let dark_hit = Hit::DarkMode;
                paint_macos_toggle_card(
                    p,
                    &self.icons,
                    dark_rect,
                    14.,
                    if dark_is_on { "Dark" } else { "Sun" },
                    dark_tone,
                    "外观模式",
                    dark_sub,
                    if night_full_row { compact_primary } else { primary },
                    secondary,
                    self.hover == Some(dark_hit),
                    self.pressed == Some(dark_hit),
                );
                if dark.is_some() {
                    area(&mut self.areas, dark_rect, dark_hit);
                }
                if night_full_row {
                    let rect = [x_right0, y, x_right1, y + row_h];
                    let on = self.state.night;
                    let is_on = on == Some(true);
                    let subtitle = if !self.state.loaded {
                        "读取中…"
                    } else if is_on {
                        "已开启"
                    } else {
                        "已关闭"
                    };
                    let hit = Hit::Night;
                    let tone = if is_on {
                        OrbTone::SunsetAmber
                    } else {
                        OrbTone::Neutral
                    };
                    paint_macos_toggle_card(
                        p,
                        &self.icons,
                        rect,
                        14.,
                        "Moon",
                        tone,
                        "夜间模式",
                        subtitle,
                        compact_primary,
                        secondary,
                        self.hover == Some(hit),
                        self.pressed == Some(hit),
                    );
                    if on.is_some() {
                        area(&mut self.areas, rect, hit);
                    }
                }
                y += row_h;

                // Bottom full-width macOS sculpted Sound card
                if has_volume {
                    if y > top_y {
                        y += gap;
                    }
                    let vol_card = [LEFT, y, RIGHT, y + 68.];
                    macos_card(p, vol_card, 14., false, false, None);
                    paint_audio(
                        &self.icons,
                        p,
                        primary,
                        &self.right_font,
                        &mut self.areas,
                        y,
                        self.state.volume,
                        self.slider_anim[0],
                        self.volume_drag.is_some(),
                        self.hover,
                        self.pressed,
                    )?;
                    y += 68.;
                }
                if mask == 0 {
                    if y > top_y {
                        y += gap;
                    }
                    let empty_card = [LEFT, y, RIGHT, y + 50.];
                    macos_card(
                        p,
                        empty_card,
                        14.,
                        self.hover == Some(Hit::Page(Page::Editor)),
                        self.pressed == Some(Hit::Page(Page::Editor)),
                        None,
                    );
                    p.text(
                        "点击此处选择要显示的模块",
                        [LEFT + 14., y + 13., RIGHT - 14., y + 37.],
                        muted,
                        secondary,
                    );
                    area(&mut self.areas, empty_card, Hit::Page(Page::Editor));
                }
            }
            Page::Editor => {
                let toggle_modules: Vec<_> = MODULES
                    .into_iter()
                    .filter(|module| self.available_modules & module.flag != 0)
                    .collect();
                let y = 44.;
                if !toggle_modules.is_empty() {
                    let row_h = 42.;
                    let card_h = toggle_modules.len() as f32 * row_h + 8.;
                    card(p, [LEFT, y, RIGHT, y + card_h]);
                    let mut row_y = y + 4.;
                    let count = toggle_modules.len();
                    for (idx, module) in toggle_modules.into_iter().enumerate() {
                        let row = [LEFT + 4., row_y + 2., RIGHT - 4., row_y + row_h - 2.];
                        let action = Hit::Edit(module.flag);
                        if self.hover == Some(action) || self.pressed == Some(action) {
                            row_highlight(p, row, self.pressed == Some(action));
                        }
                        let center = row_y + row_h / 2.;
                        let on = Some(self.modules & module.flag != 0);
                        badge(p, &self.icons, module.glyph, center, on == Some(true));
                        p.text(module.name, [64., center - 11., RIGHT - 80., center + 11.], normal, primary);
                        let anim = anim_values.get(&(1000 + module.flag)).copied().unwrap_or(0.);
                        switch_animated(
                            p,
                            RIGHT - 28.,
                            center,
                            on,
                            anim,
                            self.hover == Some(action),
                            self.pressed == Some(action),
                        );
                        area(&mut self.areas, row, action);
                        if idx + 1 < count {
                            p.tile(
                                [64., row_y + row_h - 0.5, RIGHT - 12., row_y + row_h + 0.25],
                                0.,
                                [shade, shade, shade, if p.light { 10 } else { 11 }],
                            );
                        }
                        row_y += row_h;
                    }
                }
            }
            Page::Dock => {
                card(p, [LEFT, 44., RIGHT, 208.]);
                for (index, (label, value, progress)) in [
                    (
                        "Dock 大小",
                        format!("{:.0}%", self.controls.dock_scale * 100.),
                        self.controls.dock_scale - 0.5,
                    ),
                    (
                        "悬停放大",
                        format!("{:.2}×", self.controls.hover_scale),
                        (self.controls.hover_scale - 1.) / 0.75,
                    ),
                    (
                        "底部留白",
                        format!("{:.0} px", self.controls.bottom_gap),
                        self.controls.bottom_gap / 48.,
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let y = 52. + index as f32 * 50.;
                    let active = self.user_drag == Some(Hit::Appearance(index))
                        || self.hover == Some(Hit::Appearance(index));
                    p.text(label, [24., y, 210., y + 20.], normal, body);
                    p.text(
                        &value,
                        [215., y, DOCK_SLIDER_RIGHT, y + 20.],
                        if active { normal } else { muted },
                        &self.right_font,
                    );
                    tactile_slider(
                        p,
                        DOCK_SLIDER_LEFT,
                        DOCK_SLIDER_RIGHT,
                        y + 31.,
                        progress as f32,
                        self.slider_anim[index + 1],
                        self.user_drag == Some(Hit::Appearance(index)),
                        false,
                    )?;
                    area(
                        &mut self.areas,
                        [DOCK_SLIDER_LEFT - 8., y + 16., DOCK_SLIDER_RIGHT + 8., y + 45.],
                        Hit::Appearance(index),
                    );
                }
                let reset_rect = [RIGHT - 86., 218., RIGHT, 248.];
                let reset_hover = self.hover == Some(Hit::Defaults);
                let reset_press = self.pressed == Some(Hit::Defaults);
                p.tile(
                    reset_rect,
                    9.,
                    [
                        shade,
                        shade,
                        shade,
                        if reset_press {
                            if p.light { 28 } else { 36 }
                        } else if reset_hover {
                            if p.light { 18 } else { 24 }
                        } else if p.light {
                            9
                        } else {
                            13
                        },
                    ],
                );
                p.stroke(
                    reset_rect,
                    9.,
                    [shade, shade, shade, if reset_hover { 32 } else { 16 }],
                );
                p.text("恢复默认", reset_rect, normal, &self.center_font);
                area(&mut self.areas, reset_rect, Hit::Defaults);
            }
            Page::Lighting => {
                let input = self.input_focus.is_some().then_some(self.input.as_slice());
                self.light.paint(
                    p,
                    &self.fonts,
                    &self.center_font,
                    &self.right_font,
                    &mut self.areas,
                    self.hover,
                    self.task.is_some(),
                    self.requested_power,
                    input,
                    self.message,
                )?;
            }
            _ => {
                let list_top = if detail_radio.is_some() { 54. } else { 44. };
                let visible_count = self.choices.len().min(5);
                let card_h = if visible_count == 0 {
                    54.
                } else {
                    visible_count as f32 * 48. + 8.
                };
                card(p, [LEFT, list_top, RIGHT, list_top + card_h]);
                let mut y = list_top + 4.;
                let has_scroll = self.choices.len() > 5;
                let row_right = if has_scroll { RIGHT - 10. } else { RIGHT - 4. };
                for (idx, (i, row)) in self
                    .choices
                    .iter()
                    .enumerate()
                    .skip(self.offset)
                    .take(5)
                    .enumerate()
                {
                    let action = Hit::Detail(i);
                    let bounds = [LEFT + 4., y + 2., row_right, y + 46.];
                    let is_selected = self.selected == Some(i);
                    let is_hover = self.hover == Some(action);
                    let is_press = self.pressed == Some(action);
                    let is_active = match row {
                        Device::Wifi(r) => r.connected,
                        Device::Bluetooth(r) => r.connected,
                        Device::Audio(r) => r.selected,
                        Device::App(_) => false,
                    };
                    if is_selected {
                        let [ar, ag, ab, _] = accent(p.light);
                        p.tile(bounds, 9., [ar, ag, ab, if p.light { 28 } else { 42 }]);
                        p.stroke(bounds, 9., [ar, ag, ab, if p.light { 120 } else { 140 }]);
                    } else if is_hover || is_press {
                        row_highlight(p, bounds, is_press);
                    }
                    let text_right = if is_active { row_right - 30. } else { row_right - 10. };
                    p.text(
                        row.name(),
                        [LEFT + 14., y + 6., text_right, y + 26.],
                        normal,
                        &self.device_font,
                    );
                    p.text(
                        &row.summary(),
                        [LEFT + 14., y + 25., text_right, y + 41.],
                        if is_active { accent(p.light) } else { muted },
                        secondary,
                    );
                    if is_active {
                        glyph(
                            &self.icons,
                            "Check",
                            p,
                            [row_right - 16., y + 24.],
                            12.,
                            accent(p.light),
                        );
                    }
                    if idx + 1 < visible_count && !is_selected {
                        p.tile(
                            [LEFT + 14., y + 47.5, row_right - 8., y + 48.25],
                            0.,
                            [shade, shade, shade, if p.light { 8 } else { 10 }],
                        );
                    }
                    area(&mut self.areas, bounds, action);
                    y += 48.;
                }
                if has_scroll {
                    let track_top = list_top + 10.;
                    let track_h = card_h - 20.;
                    let thumb_h = (track_h * 5. / self.choices.len() as f32).max(24.);
                    let max_off = (self.choices.len() - 5).max(1) as f32;
                    let thumb_y =
                        track_top + (track_h - thumb_h) * (self.offset as f32 / max_off);
                    p.tile(
                        [RIGHT - 6., thumb_y, RIGHT - 3., thumb_y + thumb_h],
                        1.5,
                        [shade, shade, shade, if p.light { 42 } else { 54 }],
                    );
                }
                if self.choices.is_empty() {
                    p.text(
                        if self.task.is_some() {
                            "正在搜索…"
                        } else if self.page == Page::Wifi && self.state.radios.wifi == Some(false) {
                            "开启 Wi-Fi 后可选择网络。"
                        } else if self.page == Page::Bluetooth
                            && self.state.radios.bluetooth == Some(false)
                        {
                            "开启蓝牙后可选择设备。"
                        } else {
                            "未找到可用项目"
                        },
                        [LEFT + 12., list_top + 10., RIGHT - 12., list_top + 44.],
                        muted,
                        body,
                    );
                }
                if !self.choices.is_empty() {
                    let selected = self.selected.and_then(|index| self.choices.get(index));
                    let row = selected.unwrap_or(&self.choices[0]);
                    let (label, remove) = match row {
                        Device::Wifi(_) => ("连接", false),
                        Device::Bluetooth(device) => {
                            (if device.paired { "连接" } else { "配对" }, false)
                        }
                        Device::Audio(_) => ("切换输出", false),
                        Device::App(_) => ("固定", true),
                    };
                    let action_y = list_top + card_h + 10.;
                    let btn_w = if self.page == Page::Audio { 84. } else { 74. };
                    if self.wifi_password() {
                        let bounds = [LEFT, action_y, RIGHT - btn_w - 8., action_y + 34.];
                        let focused = self.typing();
                        let input_hover = self.hover == Some(Hit::Input);
                        let [ar, ag, ab, _] = accent(p.light);
                        p.tile(
                            bounds,
                            9.,
                            if focused {
                                [ar, ag, ab, if p.light { 16 } else { 24 }]
                            } else {
                                [
                                    shade,
                                    shade,
                                    shade,
                                    if input_hover {
                                        if p.light { 14 } else { 20 }
                                    } else if p.light {
                                        8
                                    } else {
                                        12
                                    },
                                ]
                            },
                        );
                        p.stroke(
                            bounds,
                            9.,
                            if focused {
                                [ar, ag, ab, 210]
                            } else {
                                [shade, shade, shade, if input_hover { 34 } else { 20 }]
                            },
                        );
                        let eye_rect = [bounds[2] - 30., bounds[1] + 3., bounds[2] - 4., bounds[3] - 3.];
                        let displayed = if self.input.is_empty() {
                            if focused && self.caret_visible {
                                "|".into()
                            } else {
                                "输入 Wi-Fi 密码".into()
                            }
                        } else {
                            let mut text = if self.show_password {
                                String::from_utf8_lossy(&self.input).into_owned()
                            } else {
                                "●".repeat(self.input.len().min(22))
                            };
                            if focused && self.caret_visible {
                                text.push('|');
                            }
                            text
                        };
                        let text_color = if self.input.is_empty() && !focused {
                            muted
                        } else {
                            normal
                        };
                        p.text(
                            &displayed,
                            [bounds[0] + 10., bounds[1], eye_rect[0] - 2., bounds[3]],
                            text_color,
                            body,
                        );
                        if self.task.is_none() {
                            area(&mut self.areas, bounds, Hit::Input);
                            icon_button(
                                p,
                                eye_rect,
                                self.hover == Some(Hit::TogglePassword),
                                self.pressed == Some(Hit::TogglePassword),
                            );
                            glyph(
                                &self.icons,
                                if self.show_password { "EyeOff" } else { "Eye" },
                                p,
                                [
                                    (eye_rect[0] + eye_rect[2]) / 2.,
                                    (eye_rect[1] + eye_rect[3]) / 2.,
                                ],
                                13.,
                                if self.hover == Some(Hit::TogglePassword) {
                                    normal
                                } else {
                                    muted
                                },
                            );
                            area(&mut self.areas, eye_rect, Hit::TogglePassword);
                        }
                    }
                    let bounds = [RIGHT - btn_w, action_y, RIGHT, action_y + 34.];
                    let enabled = selected.is_some_and(Device::can_apply) && self.task.is_none();
                    let [ar, ag, ab, _] = accent(p.light);
                    let btn_hover = enabled && self.hover == Some(Hit::Apply);
                    let btn_press = enabled && self.pressed == Some(Hit::Apply);
                    p.tile(
                        bounds,
                        9.,
                        if !enabled {
                            [shade, shade, shade, if p.light { 12 } else { 16 }]
                        } else if btn_press {
                            [ar, ag, ab, 195]
                        } else if btn_hover {
                            [ar, ag, ab, 255]
                        } else {
                            [ar, ag, ab, 228]
                        },
                    );
                    if !enabled {
                        p.stroke(bounds, 9., [shade, shade, shade, 16]);
                    }
                    p.text(
                        label,
                        bounds,
                        if enabled { [255, 255, 255, 255] } else { muted },
                        &self.center_font,
                    );
                    if enabled {
                        area(&mut self.areas, bounds, Hit::Apply);
                    }
                    if remove && enabled {
                        let rem_bounds = [LEFT, action_y, LEFT + 80., action_y + 34.];
                        let rem_hover = self.hover == Some(Hit::Remove);
                        let rem_press = self.pressed == Some(Hit::Remove);
                        p.tile(
                            rem_bounds,
                            9.,
                            [
                                shade,
                                shade,
                                shade,
                                if rem_press {
                                    if p.light { 28 } else { 36 }
                                } else if rem_hover {
                                    if p.light { 18 } else { 24 }
                                } else if p.light {
                                    9
                                } else {
                                    13
                                },
                            ],
                        );
                        p.stroke(
                            rem_bounds,
                            9.,
                            [shade, shade, shade, if rem_hover { 30 } else { 16 }],
                        );
                        p.text("取消固定", rem_bounds, normal, &self.center_font);
                        area(&mut self.areas, rem_bounds, Hit::Remove);
                    }
                }
            }
        }
        if self.page != Page::Lighting
            && let Some(message) = self.message
        {
            p.text(
                message,
                [LEFT + 4., p.height - 22., RIGHT - 4., p.height - 4.],
                muted,
                secondary,
            );
        }
        p.canvas.finish()?;
        self.window.show()
    }
}

fn available_modules(lighting_enabled: bool) -> u32 {
    MODULES.iter()
        .filter(|module| lighting_enabled || module.flag != LIGHTING_MODULE)
        .fold(0, |mask, module| mask | module.flag)
}

fn overview_height(modules: u32, available: u32, lamp_pair: bool) -> f32 {
    let mask = modules & available;
    let has_wifi = mask & 1 != 0;
    let has_bt = mask & 2 != 0;
    let has_night = mask & 8 != 0;
    let has_light = mask & LIGHTING_MODULE != 0;
    let has_volume = mask & 64 != 0;
    let has_summary_light = has_light && !lamp_pair;
    let left_count = usize::from(has_wifi) + usize::from(has_bt);
    let right_count = if lamp_pair {
        2
    } else {
        usize::from(has_night) + usize::from(has_summary_light)
    };
    let has_bento = left_count > 0 || right_count > 0;
    let top_y = OVERVIEW_PAD;
    let gap = OVERVIEW_GAP;
    let mut y = top_y;
    if has_bento {
        y += if left_count == 2 || right_count == 2 {
            114.
        } else {
            54.
        };
    }
    if y > top_y {
        y += gap;
    }
    y += 50.;
    if has_volume {
        if y > top_y {
            y += gap;
        }
        y += 68.;
    }
    if mask == 0 {
        if y > top_y {
            y += gap;
        }
        y += 50.;
    }
    y + OVERVIEW_PAD
}

fn panel_height(page: Page, modules: u32, available: u32, choices: usize) -> f32 {
    match page {
        Page::Overview => overview_height(modules, available, false),
        Page::Editor => 44. + 42. * available.count_ones() as f32 + 20.,
        Page::Dock => 260.,
        Page::Lighting => 83.,
        Page::Wifi | Page::Bluetooth if choices == 0 => 120.,
        Page::Wifi | Page::Bluetooth => 54. + choices.min(5) as f32 * 48. + 8. + 58.,
        _ if choices == 0 => 110.,
        _ => 44. + choices.min(5) as f32 * 48. + 8. + 58.,
    }
}

fn accent(light: bool) -> [u8; 4] {
    if light {
        [217, 138, 43, 255]
    } else {
        [217, 138, 43, 255]
    }
}

fn accent_hi(light: bool) -> [u8; 4] {
    if light {
        [234, 178, 86, 255]
    } else {
        [244, 179, 80, 255]
    }
}

fn panel_text_formats(scale: f32) -> Result<([IDWriteTextFormat; 3], IDWriteTextFormat, IDWriteTextFormat)> {
    let fonts = [
        popup::ui_font(12.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?,
        popup::ui_font(11., scale, DWRITE_FONT_WEIGHT_NORMAL)?,
        popup::ui_font(12., scale, DWRITE_FONT_WEIGHT_NORMAL)?,
    ];
    let center = popup::ui_font(12., scale, DWRITE_FONT_WEIGHT_NORMAL)?;
    let right = popup::ui_font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?;
    unsafe {
        center.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        right.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
    }
    Ok((fonts, center, right))
}

fn card(p: &Popup, bounds: [f32; 4]) {
    let shade = if p.light { 0 } else { 255 };
    p.tile(
        bounds,
        13.,
        [shade, shade, shade, if p.light { 6 } else { 10 }],
    );
    p.stroke(
        bounds,
        13.,
        [shade, shade, shade, if p.light { 11 } else { 16 }],
    );
}

fn row_highlight(p: &Popup, bounds: [f32; 4], pressed: bool) {
    let shade = if p.light { 0 } else { 255 };
    let alpha = if pressed {
        if p.light { 24 } else { 32 }
    } else if p.light {
        13
    } else {
        18
    };
    p.tile(bounds, 9., [shade, shade, shade, alpha]);
}

fn icon_button(p: &Popup, bounds: [f32; 4], hover: bool, pressed: bool) {
    if !hover && !pressed {
        return;
    }
    let shade = if p.light { 0 } else { 255 };
    let radius = ((bounds[2] - bounds[0]).min(bounds[3] - bounds[1]) / 2.).max(6.);
    let alpha = if pressed {
        if p.light { 28 } else { 36 }
    } else if p.light {
        16
    } else {
        22
    };
    p.tile(bounds, radius, [shade, shade, shade, alpha]);
}

fn area(areas: &mut Vec<ClickArea>, bounds: [f32; 4], action: Hit) {
    areas.push(ClickArea { bounds, action });
}

fn switch_target(x: f32, y: f32) -> [f32; 4] {
    [x - 22., y - 14., x + 22., y + 14.]
}

fn button(p: &Popup, bounds: [f32; 4], hover: bool) {
    if hover {
        p.tile(bounds, 8., p.hover());
    }
}

fn glyph(
    icons: &HashMap<&str, Glyph>,
    name: &str,
    p: &Popup,
    center: [f32; 2],
    size: f32,
    color: [u8; 4],
) {
    if let Some(glyph) = icons.get(name) {
        glyph.draw(
            &p.canvas,
            center.map(|point| p.pixel(point)),
            p.pixel(size),
            rgba_color(color),
            p.pixel(1.3),
        );
    }
}

fn badge(p: &Popup, icons: &HashMap<&str, Glyph>, icon: &str, y: f32, enabled: bool) {
    let color = match (p.light, enabled) {
        (true, true) => [0, 0, 0, 18],
        (true, false) => [0, 0, 0, 10],
        (false, true) => [255, 255, 255, 26],
        (false, false) => [255, 255, 255, 14],
    };
    let bounds = [22., y - 15., 52., y + 15.];
    p.tile(bounds, 8., color);
    let shade = if p.light { 0 } else { 255 };
    p.stroke(
        bounds,
        8.,
        [shade, shade, shade, if enabled { 38 } else { 18 }],
    );
    glyph(icons, icon, p, [37., y], 14., p.ink());
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (f32::from(a) + (f32::from(b) - f32::from(a)) * t.clamp(0., 1.)).round() as u8
}

fn switch(p: &Popup, x: f32, y: f32, enabled: Option<bool>) {
    let t = if enabled == Some(true) { 1. } else { 0. };
    switch_animated(p, x, y, enabled, t, false, false);
}

fn switch_animated(
    p: &Popup,
    x: f32,
    y: f32,
    enabled: Option<bool>,
    t: f32,
    hover: bool,
    pressed: bool,
) {
    let t = t.clamp(0., 1.);
    let off_track = if p.light {
        [0, 0, 0, if hover { 38 } else { 28 }]
    } else {
        [255, 255, 255, if hover { 40 } else { 28 }]
    };
    let on_track = if hover { accent_hi(p.light) } else { accent(p.light) };
    let track = [
        lerp_u8(off_track[0], on_track[0], t),
        lerp_u8(off_track[1], on_track[1], t),
        lerp_u8(off_track[2], on_track[2], t),
        lerp_u8(off_track[3], on_track[3], t),
    ];
    let bounds = [x - 18., y - 10., x + 18., y + 10.];
    p.tile(bounds, 10., track);
    if t < 0.99 {
        let shade = if p.light { 0 } else { 255 };
        p.stroke(
            bounds,
            10.,
            [shade, shade, shade, ((1. - t) * 24.).round() as u8],
        );
    }
    let stretch = if pressed { 2.5 } else { 0. };
    let half_w = 7. + stretch / 2.;
    let half_h = 7.;
    let travel = 8. - stretch / 2.;
    let center = x + (-travel + 2. * travel * t);
    let thumb_alpha = if enabled.is_none() { 110 } else { 255 };
    // Soft subtle drop shadow under thumb
    p.tile(
        [
            center - half_w,
            y - half_h + 1.,
            center + half_w,
            y + half_h + 1.,
        ],
        half_h,
        [0, 0, 0, if enabled.is_none() { 16 } else { 42 }],
    );
    p.tile(
        [center - half_w, y - half_h, center + half_w, y + half_h],
        half_h,
        [255, 255, 255, thumb_alpha],
    );
}

#[allow(clippy::too_many_arguments)]
fn tactile_slider(
    p: &Popup,
    left: f32,
    right: f32,
    y: f32,
    progress: f32,
    hover_anim: f32,
    dragging: bool,
    muted: bool,
) -> Result<()> {
    let shade = if p.light { 0 } else { 255 };
    let progress = progress.clamp(0., 1.);
    let x = left + progress * (right - left);
    let track_h = 3. + 0.5 * hover_anim;
    p.tile(
        [left, y - track_h, right, y + track_h],
        track_h,
        [shade, shade, shade, if p.light { 24 } else { 30 }],
    );
    if x > left + 0.5 {
        let fill_rect = [left, y - track_h, x, y + track_h];
        if muted {
            p.tile(
                fill_rect,
                track_h,
                [shade, shade, shade, if p.light { 75 } else { 90 }],
            );
        } else {
            let start = p.point([left, y]);
            let end = p.point([right, y]);
            let stops = [(0., accent(p.light)), (1., accent_hi(p.light))];
            let brush = p.canvas.gradient_between(start, end, &stops)?;
            p.canvas
                .fill_gradient(p.rect(fill_rect), p.pixel(track_h), &brush);
        }
    }
    let radius = 6.2 + 1.4 * hover_anim + if dragging { 0.6 } else { 0. };
    if hover_anim > 0.02 || dragging {
        let halo_r = radius + 3.5 * hover_anim.max(if dragging { 1. } else { 0. });
        let [ar, ag, ab, _] = if muted {
            [shade, shade, shade, 255]
        } else {
            accent(p.light)
        };
        let halo_alpha = (46. * hover_anim.max(if dragging { 1. } else { 0. })).round() as u8;
        p.tile(
            [x - halo_r, y - halo_r, x + halo_r, y + halo_r],
            halo_r,
            [ar, ag, ab, halo_alpha],
        );
    }
    // Crisp shadow + white thumb
    p.tile(
        [x - radius, y - radius + 1., x + radius, y + radius + 1.],
        radius,
        [0, 0, 0, 48],
    );
    p.tile(
        [x - radius, y - radius, x + radius, y + radius],
        radius,
        [255, 255, 255, 255],
    );
    Ok(())
}

#[derive(Clone, Copy)]
enum OrbTone {
    Neutral,
    SystemBlue,
    WarmGold,
    SoftIndigo,
    SoftDaylight,
    SunsetAmber,
}

fn macos_card(
    p: &Popup,
    bounds: [f32; 4],
    radius: f32,
    hover: bool,
    pressed: bool,
    warm_progress: Option<f32>,
) {
    let px = p.rect(bounds);
    let r = p.pixel(radius);
    let (top_fill, bot_fill) = if p.light {
        if pressed {
            ([255, 255, 255, 198], [244, 247, 252, 186])
        } else if hover {
            ([255, 255, 255, 178], [246, 249, 254, 166])
        } else {
            ([255, 255, 255, 148], [244, 247, 252, 134])
        }
    } else if pressed {
        ([232, 246, 240, 30], [232, 246, 240, 18])
    } else if hover {
        ([232, 246, 240, 22], [232, 246, 240, 12])
    } else {
        ([232, 246, 240, 15], [232, 246, 240, 7])
    };
    if let Ok(brush) = p.canvas.gradient(px[1], px[3], &[(0., top_fill), (1., bot_fill)]) {
        p.canvas.fill_gradient(px, r, &brush);
    } else {
        p.tile(bounds, radius, top_fill);
    }
    if let Some(level) = warm_progress {
        let glow_w = ((bounds[2] - bounds[0]) * level.clamp(0.18, 1.)).max(28.);
        let glow_rect = p.rect([bounds[0], bounds[1], bounds[0] + glow_w, bounds[3]]);
        let glow_stops = if p.light {
            [(0., [255, 228, 158, 30]), (1., [255, 228, 158, 4])]
        } else {
            [(0., [255, 238, 192, 20]), (1., [255, 238, 192, 2])]
        };
        if let Ok(brush) = p.canvas.gradient_between(
            [glow_rect[0], glow_rect[1]],
            [glow_rect[2], glow_rect[1]],
            &glow_stops,
        ) {
            p.canvas.fill_gradient(glow_rect, r, &brush);
        }
    }
    let rim_stops = if p.light {
        [(0., [255, 255, 255, 155]), (1., [0, 0, 0, 12])]
    } else {
        [(0., [243, 255, 249, if hover { 36 } else { 26 }]), (1., [230, 250, 240, 6])]
    };
    if let Ok(rim) = p.canvas.gradient(px[1], px[3], &rim_stops) {
        p.canvas.outline(
            [px[0] + 0.5, px[1] + 0.5, px[2] - 0.5, px[3] - 0.5],
            (r - 0.5).max(0.),
            1.,
            &rim,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn macos_orb(
    p: &Popup,
    icons: &HashMap<&str, Glyph>,
    icon: &str,
    center: [f32; 2],
    diameter: f32,
    tone: OrbTone,
    hover: bool,
    pressed: bool,
) {
    let half = diameter * 0.5;
    let bounds = [
        center[0] - half,
        center[1] - half,
        center[0] + half,
        center[1] + half,
    ];
    let px = p.rect(bounds);
    let r = p.pixel(half);
    let (top, bot, icon_color) = match tone {
        OrbTone::Neutral => {
            if p.light {
                let a: u8 = if pressed { 30 } else if hover { 22 } else { 14 };
                ([0, 0, 0, a], [0, 0, 0, a.saturating_sub(4)], [56, 62, 74, 240])
            } else {
                let a: u8 = if pressed { 36 } else if hover { 28 } else { 18 };
                ([232, 246, 240, a], [232, 246, 240, a.saturating_sub(5)], [238, 244, 248, 205])
            }
        }
        OrbTone::SystemBlue => {
            let (t, b) = if pressed {
                ([232, 238, 242, 230], [210, 218, 226, 218])
            } else if hover {
                ([252, 254, 255, 246], [236, 242, 246, 236])
            } else {
                ([244, 248, 250, 238], [224, 232, 238, 224])
            };
            (t, b, [16, 20, 26, 245])
        }
        OrbTone::WarmGold => {
            let (t, b) = if pressed {
                ([246, 232, 198, 236], [232, 208, 158, 224])
            } else if hover {
                ([255, 250, 232, 248], [248, 230, 186, 238])
            } else {
                ([255, 246, 222, 242], [244, 224, 176, 232])
            };
            (t, b, [28, 24, 16, 245])
        }
        OrbTone::SoftIndigo => (
            [232, 246, 240, if pressed { 48 } else if hover { 42 } else { 34 }],
            [232, 246, 240, if pressed { 30 } else if hover { 26 } else { 20 }],
            if p.light { [28, 34, 42, 245] } else { [244, 248, 250, 245] },
        ),
        OrbTone::SoftDaylight => (
            [255, 242, 204, if pressed { 58 } else if hover { 50 } else { 42 }],
            [255, 242, 204, if pressed { 34 } else if hover { 30 } else { 24 }],
            if p.light { [164, 118, 32, 245] } else { [255, 238, 192, 245] },
        ),
        OrbTone::SunsetAmber => {
            let (t, b) = if pressed {
                ([244, 224, 180, 224], [228, 200, 144, 212])
            } else if hover {
                ([255, 244, 212, 240], [246, 222, 168, 230])
            } else {
                ([255, 238, 196, 232], [240, 214, 158, 220])
            };
            (t, b, [28, 24, 16, 245])
        }
    };
    if let Ok(brush) = p.canvas.gradient(px[1], px[3], &[(0., top), (1., bot)]) {
        p.canvas.fill_gradient(px, r, &brush);
    } else {
        p.tile(bounds, half, top);
    }
    glyph(
        icons,
        icon,
        p,
        center,
        if diameter >= 30. { 14. } else { 13. },
        icon_color,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_macos_expand_row(
    p: &Popup,
    icons: &HashMap<&str, Glyph>,
    areas: &mut Vec<ClickArea>,
    rect: [f32; 4],
    icon_name: &str,
    tone: OrbTone,
    title: &str,
    subtitle: &str,
    title_font: &IDWriteTextFormat,
    subtitle_font: &IDWriteTextFormat,
    page_hit: Hit,
    toggle_hit: Hit,
    can_toggle: bool,
    hover: Option<Hit>,
    pressed: Option<Hit>,
) {
    let shade = if p.light { 0 } else { 255 };
    let cy = (rect[1] + rect[3]) * 0.5;
    let cx = rect[0] + 24.;
    let toggle_hover = can_toggle && hover == Some(toggle_hit);
    let toggle_press = can_toggle && pressed == Some(toggle_hit);
    let page_hover = hover == Some(page_hit);
    let page_press = pressed == Some(page_hit);
    if page_hover || page_press {
        p.tile(
            [rect[0] + 3., rect[1] + 3., rect[2] - 3., rect[3] - 3.],
            11.,
            [
                shade,
                shade,
                shade,
                if page_press {
                    if p.light { 16 } else { 20 }
                } else if p.light {
                    9
                } else {
                    12
                },
            ],
        );
    }
    macos_orb(
        p,
        icons,
        icon_name,
        [cx, cy],
        30.,
        tone,
        toggle_hover,
        toggle_press,
    );
    let text_l = rect[0] + 46.;
    let text_r = rect[2] - 18.;
    p.text(title, [text_l, cy - 16., text_r, cy + 1.], p.ink(), title_font);
    p.text(
        subtitle,
        [text_l, cy + 1., text_r, cy + 15.],
        p.muted(),
        subtitle_font,
    );
    let chev_color = if page_hover {
        p.ink()
    } else if p.light {
        [60, 68, 82, 110]
    } else {
        [255, 255, 255, 86]
    };
    glyph(
        icons,
        "Forward",
        p,
        [rect[2] - 11. + if page_hover { 1.4 } else { 0. }, cy],
        7.5,
        chev_color,
    );
    area(areas, rect, page_hit);
    if can_toggle {
        area(
            areas,
            [rect[0] + 6., rect[1] + 5., rect[0] + 42., rect[3] - 5.],
            toggle_hit,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_macos_toggle_card(
    p: &Popup,
    icons: &HashMap<&str, Glyph>,
    rect: [f32; 4],
    radius: f32,
    icon_name: &str,
    tone: OrbTone,
    title: &str,
    subtitle: &str,
    title_font: &IDWriteTextFormat,
    subtitle_font: &IDWriteTextFormat,
    hover: bool,
    pressed: bool,
) {
    macos_card(p, rect, radius, hover, pressed, None);
    let cy = (rect[1] + rect[3]) * 0.5;
    let cx = rect[0] + 24.;
    macos_orb(p, icons, icon_name, [cx, cy], 28., tone, hover, pressed);
    p.text(
        title,
        [rect[0] + 45., cy - 16., rect[2] - 12., cy + 1.],
        p.ink(),
        title_font,
    );
    p.text(
        subtitle,
        [rect[0] + 45., cy + 1., rect[2] - 12., cy + 15.],
        p.muted(),
        subtitle_font,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_audio(
    icons: &HashMap<&str, Glyph>,
    p: &Popup,
    label_font: &IDWriteTextFormat,
    font: &IDWriteTextFormat,
    areas: &mut Vec<ClickArea>,
    y: f32,
    volume: Option<Volume>,
    hover_anim: f32,
    dragging: bool,
    hover: Option<Hit>,
    pressed: Option<Hit>,
) -> Result<()> {
    let shade = if p.light { 0 } else { 255 };
    let muted = volume.is_some_and(|volume| volume.muted);
    let level = volume.map_or(0., |volume| volume.level).clamp(0., 1.);
    let coral = [255, 96, 96, 245];

    // Header: clean "声音" label on left, borderless "38% ›" on right
    p.text(
        if muted { "声音 · 已静音" } else { "声音" },
        [LEFT + 14., y + 8., LEFT + 140., y + 27.],
        if muted { coral } else { p.ink() },
        label_font,
    );
    let audio_btn = [RIGHT - 58., y + 6., RIGHT - 8., y + 28.];
    let audio_hover = hover == Some(Hit::Page(Page::Audio));
    let audio_press = pressed == Some(Hit::Page(Page::Audio));
    if audio_hover || audio_press {
        p.tile(
            audio_btn,
            8.,
            [
                shade,
                shade,
                shade,
                if audio_press { 24 } else { 14 },
            ],
        );
    }
    let readout = volume.map_or_else(
        || "—".into(),
        |volume| format!("{:.0}%", volume.level * 100.),
    );
    p.text(
        &readout,
        [RIGHT - 56., y + 6., RIGHT - 21., y + 28.],
        if dragging || hover_anim > 0.1 || audio_hover {
            p.ink()
        } else {
            p.muted()
        },
        font,
    );
    glyph(
        icons,
        "Forward",
        p,
        [RIGHT - 14. + if audio_hover { 1.2 } else { 0. }, y + 17.],
        7.5,
        if audio_hover {
            p.ink()
        } else if p.light {
            [60, 68, 82, 110]
        } else {
            [255, 255, 255, 86]
        },
    );

    // Bottom row: dedicated mute speaker button on left + sculpted macOS slider
    let bar_top = y + 35.;
    let bar_bottom = y + 55.;
    let bar_h = bar_bottom - bar_top;
    let bar_mid = (bar_top + bar_bottom) * 0.5;
    let bar_radius = bar_h * 0.5;

    let mute_rect = [LEFT + 8., bar_mid - 13., LEFT + 34., bar_mid + 13.];
    let mute_hover = hover == Some(Hit::Mute);
    let mute_press = pressed == Some(Hit::Mute);
    if mute_hover || mute_press {
        p.tile(
            mute_rect,
            13.,
            [shade, shade, shade, if mute_press { 28 } else { 18 }],
        );
    }
    glyph(
        icons,
        if muted { "Muted" } else { "Volume" },
        p,
        [LEFT + 21., bar_mid],
        14.,
        if muted {
            coral
        } else if mute_hover {
            p.ink()
        } else {
            p.muted()
        },
    );

    let track_rect = [VOLUME_LEFT, bar_top, VOLUME_RIGHT, bar_bottom];
    p.tile(
        track_rect,
        bar_radius,
        if p.light { [0, 0, 0, 20] } else { [0, 0, 0, 58] },
    );
    let px_track = p.rect(track_rect);
    if let Ok(rim) = p.canvas.gradient(
        px_track[1],
        px_track[3],
        &[
            (0., [0, 0, 0, if p.light { 16 } else { 32 }]),
            (1., [255, 255, 255, if p.light { 120 } else { 20 }]),
        ],
    ) {
        p.canvas.outline(
            [
                px_track[0] + 0.5,
                px_track[1] + 0.5,
                px_track[2] - 0.5,
                px_track[3] - 0.5,
            ],
            (p.pixel(bar_radius) - 0.5).max(0.),
            1.,
            &rim,
        );
    }

    let fill_w = bar_h + level * (VOLUME_RIGHT - VOLUME_LEFT - bar_h);
    let fill_right = (VOLUME_LEFT + fill_w).min(VOLUME_RIGHT);
    let fill_rect = [VOLUME_LEFT, bar_top, fill_right, bar_bottom];
    let px_fill = p.rect(fill_rect);
    if muted {
        p.tile(fill_rect, bar_radius, [238, 92, 92, 232]);
    } else {
        let stops = if p.light {
            if dragging || hover_anim > 0.1 {
                [(0., [52, 60, 72, 245]), (1., [32, 38, 48, 238])]
            } else {
                [(0., [42, 48, 58, 236]), (1., [26, 30, 38, 228])]
            }
        } else if dragging || hover_anim > 0.1 {
            [(0., [252, 254, 255, 250]), (1., [234, 242, 246, 242])]
        } else {
            [(0., [244, 248, 250, 238]), (1., [224, 232, 238, 224])]
        };
        if let Ok(brush) = p.canvas.gradient(px_fill[1], px_fill[3], &stops) {
            p.canvas.fill_gradient(px_fill, p.pixel(bar_radius), &brush);
        } else {
            p.tile(fill_rect, bar_radius, stops[0].1);
        }
    }
    // Subtle sculpted circular endcap shadow on right end of fill
    let cap_x = fill_right - bar_radius;
    p.tile(
        [
            cap_x - bar_radius + 1.5,
            bar_top + 1.5,
            cap_x + bar_radius - 1.5,
            bar_bottom - 1.5,
        ],
        bar_radius - 1.5,
        if muted {
            [255, 136, 136, 70]
        } else {
            [255, 255, 255, if dragging || hover_anim > 0.1 { 255 } else { 220 }]
        },
    );

    if volume.is_some() {
        area(areas, mute_rect, Hit::Mute);
        area(
            areas,
            [VOLUME_LEFT - 4., bar_top - 6., VOLUME_RIGHT + 4., bar_bottom + 6.],
            Hit::Volume,
        );
    }
    area(areas, audio_btn, Hit::Page(Page::Audio));
    Ok(())
}

#[cfg(test)]
mod overview_tests {
    use super::*;

    #[test]
    fn overview_height_matches_compact_grouped_layout() {
        let available = available_modules(true);
        assert_eq!(
            overview_height(203, available, true),
            OVERVIEW_PAD + 114. + OVERVIEW_GAP + 50. + OVERVIEW_GAP + 68. + OVERVIEW_PAD
        );
        assert_eq!(
            overview_height(75, available, false),
            OVERVIEW_PAD + 114. + OVERVIEW_GAP + 50. + OVERVIEW_GAP + 68. + OVERVIEW_PAD
        );
        assert_eq!(
            overview_height(0, available, false),
            OVERVIEW_PAD + 50. + OVERVIEW_GAP + 50. + OVERVIEW_PAD
        );
    }
}

fn slider(p: &Popup, left: f32, right: f32, y: f32, progress: f32) {
    let _ = tactile_slider(p, left, right, y, progress, 0., false, false);
}

fn read_clipboard_text() -> Option<String> {
    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let mut result = None;
        if let Ok(handle) = GetClipboardData(13) {
            let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while len < 512 && *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                result = Some(String::from_utf16_lossy(slice));
                let _ = GlobalUnlock(hglobal);
            }
        }
        let _ = CloseClipboard();
        result
    }
}

fn radio_summary(value: Option<bool>) -> String {
    match value {
        Some(true) => "已开启",
        Some(false) => "已关闭",
        None => "不可用",
    }
    .into()
}
