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
const WIDTH: f32 = 324.;
const LEFT: f32 = 16.;
const RIGHT: f32 = WIDTH - LEFT;
const OVERVIEW_PAD: f32 = 16.;
const OVERVIEW_GAP: f32 = 12.;
const FADER_LEFT: f32 = LEFT;
const FADER_RIGHT: f32 = RIGHT;
const VOLUME_LEFT: f32 = FADER_LEFT;
const VOLUME_RIGHT: f32 = FADER_RIGHT;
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
    LampFader(usize),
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
    title_bold_font: IDWriteTextFormat,
    micro_font: IDWriteTextFormat,
    readout_font: IDWriteTextFormat,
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
        window.set_radius(18.);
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
        let (title_bold_font, micro_font, readout_font) = console_text_formats(scale)?;
        let now = Instant::now();
        let mut panel = Self {
            fonts,
            title_bold_font,
            micro_font,
            readout_font,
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
            if self.page == Page::Overview {
                let lamp_count = if self.modules & self.available_modules & LIGHTING_MODULE != 0 {
                    self.light.devices.len()
                } else {
                    0
                };
                overview_height(self.modules, self.available_modules, lamp_count)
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
                (self.title_bold_font, self.micro_font, self.readout_font) =
                    console_text_formats(self.window.scale)?;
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
            && let Some(Hit::LampFader(key)) = hit
        {
            self.light.cards.nudge_brightness(key, steps * 0.05);
            self.paint()?;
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
            Some(
                Hit::LampFader(_)
                    | Hit::Light(
                        lighting_page::Hit::Adjust(_)
                            | lighting_page::Hit::Card(
                                _,
                                lamp_cards::Action::Brightness | lamp_cards::Action::Temperature
                            )
                    )
            )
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
            Some(Hit::LampFader(key)) => {
                let ratio = ((x - FADER_LEFT) / (FADER_RIGHT - FADER_LEFT)).clamp(0., 1.);
                self.light.cards.adjust_brightness_ratio(key, ratio);
                self.paint()?;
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
            Hit::Volume
            | Hit::LampFader(_)
            | Hit::Appearance(_)
            | Hit::Detail(_)
            | Hit::Night
            | Hit::DarkMode
            | Hit::Mute => {}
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
                && (1..=2).contains(&self.light.devices.len())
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
                    && self.light.devices.is_empty()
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
                let mut y = OVERVIEW_PAD;
                let title_font = &self.title_bold_font;
                let readout_font = &self.readout_font;
                let footer_font = &self.micro_font;

                // Top Priority Zone: Direct sculpted sliders first (Lamps + Audio)
                let direct_lamps = has_light && (1..=2).contains(&self.light.devices.len());
                let summary_light = has_light && !direct_lamps;
                let fader_h = 48.;
                let mut faders_drawn = 0usize;

                if direct_lamps {
                    let ids: Vec<String> = self
                        .light
                        .devices
                        .iter()
                        .map(|d| d.id.clone())
                        .collect();
                    for id in ids {
                        let Some(lamp) = self.light.cards.by_device(&id) else {
                            continue;
                        };
                        if faders_drawn > 0 {
                            y += OVERVIEW_GAP;
                        }
                        let view = lamp.view();
                        let snap = view.snapshot.as_ref();
                        let power = snap.and_then(|s| s.power());
                        let is_on = power == Some(true);
                        let brightness = snap.and_then(|s| s.number("brightness"));
                        let level = if is_on {
                            brightness.unwrap_or(60) as f32 / 100.
                        } else {
                            0.
                        };
                        let rgb = lamp_light_rgb(snap);
                        let fader_hit = Hit::LampFader(lamp.key);
                        let toggle_hit = Hit::Light(lighting_page::Hit::Card(
                            lamp.key,
                            lamp_cards::Action::Power,
                        ));
                        let detail_hit = Hit::OpenLamp(lamp.key);
                        let readout = if let Some(error) = view.error {
                            error.to_string()
                        } else if !view.online {
                            "读取中".into()
                        } else if is_on {
                            brightness.map_or_else(|| "已开启".into(), |n| format!("{n}%"))
                        } else {
                            "已关闭".into()
                        };
                        let can_drag = view.online
                            && snap.is_some_and(|s| s.writable("brightness").is_some());
                        paint_sculpted_slider(
                            p,
                            &self.icons,
                            &mut self.areas,
                            y,
                            fader_h,
                            "Lighting",
                            lamp.device.display_name(),
                            &readout,
                            level,
                            is_on,
                            false,
                            rgb,
                            title_font,
                            readout_font,
                            toggle_hit,
                            fader_hit,
                            detail_hit,
                            power.is_some() && view.online,
                            can_drag,
                            self.user_drag == Some(fader_hit),
                            self.hover,
                            self.pressed,
                        );
                        y += fader_h;
                        faders_drawn += 1;
                    }
                } else if summary_light {
                    let (_, on) = self.requested_power.map_or_else(
                        || self.light.summary(),
                        |power| ("正在切换…".into(), Some(power)),
                    );
                    let is_on = on == Some(true);
                    let brightness = self
                        .light
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.number("brightness"));
                    let level = if is_on {
                        brightness.unwrap_or(65) as f32 / 100.
                    } else {
                        0.
                    };
                    let rgb = lamp_light_rgb(self.light.snapshot.as_ref());
                    let readout = if is_on {
                        brightness.map_or_else(|| "已开启".into(), |n| format!("{n}%"))
                    } else {
                        "已关闭".into()
                    };
                    paint_sculpted_slider(
                        p,
                        &self.icons,
                        &mut self.areas,
                        y,
                        fader_h,
                        "Lighting",
                        "灯光",
                        &readout,
                        level,
                        is_on,
                        false,
                        rgb,
                        title_font,
                        readout_font,
                        Hit::Light(lighting_page::Hit::Power),
                        Hit::Page(Page::Lighting),
                        Hit::Page(Page::Lighting),
                        self.light.devices.len() <= 1 && on.is_some() && self.light.can_toggle(),
                        false,
                        false,
                        self.hover,
                        self.pressed,
                    );
                    y += fader_h;
                    faders_drawn += 1;
                }

                if has_volume {
                    if faders_drawn > 0 {
                        y += OVERVIEW_GAP;
                    }
                    let volume = self.state.volume;
                    let muted = volume.is_some_and(|v| v.muted);
                    let level = volume.map_or(0., |v| v.level).clamp(0., 1.);
                    let rgb = if muted {
                        [238, 102, 102]
                    } else if p.light {
                        [52, 60, 72]
                    } else {
                        [236, 240, 246]
                    };
                    let readout = if muted {
                        "已静音".into()
                    } else {
                        volume.map_or_else(
                            || "—".into(),
                            |v| format!("{:.0}%", v.level * 100.),
                        )
                    };
                    paint_sculpted_slider(
                        p,
                        &self.icons,
                        &mut self.areas,
                        y,
                        fader_h,
                        if muted { "Muted" } else { "Volume" },
                        "声音",
                        &readout,
                        level,
                        !muted && level > 0.,
                        muted,
                        rgb,
                        title_font,
                        readout_font,
                        Hit::Mute,
                        Hit::Volume,
                        Hit::Page(Page::Audio),
                        volume.is_some(),
                        volume.is_some(),
                        self.volume_drag.is_some(),
                        self.hover,
                        self.pressed,
                    );
                    y += fader_h;
                    faders_drawn += 1;
                }

                if mask == 0 {
                    let empty_rect = [LEFT, y, RIGHT, y + 44.];
                    let hover = self.hover == Some(Hit::Page(Page::Editor));
                    p.tile(
                        empty_rect,
                        10.,
                        [shade, shade, shade, if hover { 22 } else { 12 }],
                    );
                    p.text(
                        "点击此处选择要显示的模块",
                        [LEFT + 14., y, RIGHT - 14., y + 44.],
                        muted,
                        secondary,
                    );
                    area(&mut self.areas, empty_rect, Hit::Page(Page::Editor));
                    y += 44.;
                }

                // Hairline divider separating top sliders from slim bottom system toolbar
                if faders_drawn > 0 || mask == 0 {
                    p.tile(
                        [LEFT, y + 11., RIGHT, y + 11.75],
                        0.,
                        if p.light { [0, 0, 0, 12] } else { [255, 255, 255, 16] },
                    );
                    y += 22.;
                }

                // Bottom Slim System Utility Bar (1 crisp horizontal row)
                let dark = self.state.dark_mode;
                let dark_is_on = dark == Some(true);
                let mut footer: Vec<(&str, &str, bool, Option<[u8; 3]>, Hit, bool)> = Vec::new();
                if has_wifi {
                    footer.push((
                        "Wifi",
                        "Wi-Fi",
                        self.state.radios.wifi == Some(true),
                        None,
                        Hit::Page(Page::Wifi),
                        true,
                    ));
                }
                if has_bt {
                    footer.push((
                        "Bluetooth",
                        "蓝牙",
                        self.state.radios.bluetooth == Some(true),
                        None,
                        Hit::Page(Page::Bluetooth),
                        true,
                    ));
                }
                footer.push((
                    if dark_is_on { "Dark" } else { "Sun" },
                    if dark_is_on { "深色" } else { "浅色" },
                    dark.is_some(),
                    if dark_is_on { None } else { Some([246, 204, 134]) },
                    Hit::DarkMode,
                    dark.is_some(),
                ));
                if has_night {
                    let night_on = self.state.night == Some(true);
                    footer.push((
                        "Moon",
                        "护眼",
                        night_on,
                        night_on.then_some([246, 204, 134]),
                        Hit::Night,
                        self.state.night.is_some(),
                    ));
                }
                let count = footer.len().max(1);
                let btn_gap = 6.;
                let btn_w = (RIGHT - LEFT - btn_gap * (count - 1) as f32) / count as f32;
                let footer_h = 36.;
                for (idx, (icon_name, label, active, tint, hit, clickable)) in
                    footer.into_iter().enumerate()
                {
                    let bx0 = LEFT + idx as f32 * (btn_w + btn_gap);
                    let rect = [bx0, y, bx0 + btn_w, y + footer_h];
                    paint_footer_pill(
                        p,
                        &self.icons,
                        rect,
                        icon_name,
                        label,
                        active,
                        tint,
                        footer_font,
                        clickable && self.hover == Some(hit),
                        clickable && self.pressed == Some(hit),
                    );
                    if clickable {
                        area(&mut self.areas, rect, hit);
                    }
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

fn overview_height(modules: u32, available: u32, lamp_count: usize) -> f32 {
    let mask = modules & available;
    let has_light = mask & LIGHTING_MODULE != 0;
    let has_volume = mask & 64 != 0;
    let fader_count = if has_light {
        if (1..=2).contains(&lamp_count) {
            lamp_count
        } else {
            1
        }
    } else {
        0
    } + usize::from(has_volume);
    let mut y = OVERVIEW_PAD;
    if fader_count > 0 {
        y += fader_count as f32 * 48. + (fader_count - 1) as f32 * OVERVIEW_GAP;
        y += 22.;
    } else if mask == 0 {
        y += 44. + 22.;
    }
    y += 36.;
    y + OVERVIEW_PAD
}

fn panel_height(page: Page, modules: u32, available: u32, choices: usize) -> f32 {
    match page {
        Page::Overview => overview_height(modules, available, 0),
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

fn console_text_formats(
    scale: f32,
) -> Result<(IDWriteTextFormat, IDWriteTextFormat, IDWriteTextFormat)> {
    let title_bold = popup::ui_font(12.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?;
    let micro = popup::ui_font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?;
    let readout = popup::ui_font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?;
    unsafe {
        readout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
    }
    Ok((title_bold, micro, readout))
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

fn lerp_channel(a: u8, b: u8, t: f32) -> u8 {
    (f32::from(a) + (f32::from(b) - f32::from(a)) * t.clamp(0., 1.)).round() as u8
}

fn lamp_light_rgb(snapshot: Option<&crate::lighting::Snapshot>) -> [u8; 3] {
    if let Some(s) = snapshot {
        if s.number("current-color-mode") == Some(1)
            && let Some(rgb) = s.number("color")
        {
            return [
                ((rgb >> 16) as u8).max(96),
                ((rgb >> 8) as u8).max(96),
                (rgb as u8).max(96),
            ];
        }
        if let Some(temp) = s.number("color-temperature") {
            let k = temp.clamp(2700, 6500) as f32;
            return if k <= 4000. {
                let t = (k - 2700.) / (4000. - 2700.);
                [
                    lerp_channel(255, 255, t),
                    lerp_channel(190, 228, t),
                    lerp_channel(108, 178, t),
                ]
            } else {
                let t = (k - 4000.) / (6500. - 4000.);
                [
                    lerp_channel(255, 210, t),
                    lerp_channel(228, 234, t),
                    lerp_channel(178, 255, t),
                ]
            };
        }
    }
    [255, 218, 148]
}

#[allow(clippy::too_many_arguments)]
fn paint_sculpted_slider(
    p: &Popup,
    icons: &HashMap<&str, Glyph>,
    areas: &mut Vec<ClickArea>,
    y: f32,
    height: f32,
    icon_name: &str,
    title: &str,
    readout: &str,
    level: f32,
    active: bool,
    muted_coral: bool,
    rgb: [u8; 3],
    title_font: &IDWriteTextFormat,
    readout_font: &IDWriteTextFormat,
    toggle_hit: Hit,
    fader_hit: Hit,
    detail_hit: Hit,
    can_toggle: bool,
    can_drag: bool,
    dragging: bool,
    hover: Option<Hit>,
    pressed: Option<Hit>,
) {
    let shade = if p.light { 0 } else { 255 };
    let level = level.clamp(0., 1.);
    let fader_hover = can_drag && hover == Some(fader_hit);
    let toggle_hover = can_toggle && hover == Some(toggle_hit);
    let toggle_press = can_toggle && pressed == Some(toggle_hit);
    let detail_hover = hover == Some(detail_hit);
    let detail_press = pressed == Some(detail_hit);

    // 1. Header row (strictly aligned to [LEFT, RIGHT])
    let icon_rect = [LEFT - 4., y - 1., LEFT + 22., y + 23.];
    if toggle_hover || toggle_press {
        p.tile(
            icon_rect,
            6.,
            [shade, shade, shade, if toggle_press { 26 } else if p.light { 10 } else { 16 }],
        );
    }
    glyph(
        icons,
        icon_name,
        p,
        [LEFT + 9., y + 11.],
        14.5,
        if muted_coral {
            [242, 108, 108, 245]
        } else if active {
            if icon_name == "Lighting" {
                [rgb[0], rgb[1], rgb[2], 245]
            } else {
                p.ink()
            }
        } else {
            p.muted()
        },
    );

    let text_w: f32 = readout
        .chars()
        .map(|c| if c.is_ascii() { 6.6 } else { 11.5 })
        .sum::<f32>()
        .max(16.);
    let chev_cx = RIGHT - 4.;
    let pill_r = RIGHT + 4.;
    let readout_r = chev_cx - 6.;
    let pill_l = readout_r - text_w - 8.;
    let detail_rect = [pill_l, y, pill_r, y + 22.];

    let title_color = if active || muted_coral || detail_hover {
        p.ink()
    } else if p.light {
        [68, 74, 86, 224]
    } else {
        [204, 210, 218, 210]
    };
    p.text(title, [LEFT + 26., y, pill_l - 8., y + 22.], title_color, title_font);

    if detail_hover || detail_press {
        p.tile(
            detail_rect,
            6.,
            [shade, shade, shade, if detail_press { 26 } else if p.light { 10 } else { 16 }],
        );
    }
    let readout_color = if muted_coral {
        [242, 108, 108, 240]
    } else if active || dragging || fader_hover || detail_hover {
        p.ink()
    } else {
        p.muted()
    };
    p.text(
        readout,
        [pill_l, y, readout_r, y + 22.],
        readout_color,
        readout_font,
    );
    let chev_color = if detail_hover {
        p.ink()
    } else if p.light {
        [60, 68, 82, 84]
    } else {
        [255, 255, 255, 62]
    };
    glyph(
        icons,
        "Forward",
        p,
        [chev_cx + if detail_hover { 0.8 } else { 0. }, y + 11.],
        6.5,
        chev_color,
    );

    // 2. Clean, simple flat capsule progress bar (8px rest, 10px on hover/drag)
    let bar_mid = y + 36.;
    let bar_r = if dragging || fader_hover { 5. } else { 4. };
    let bar_top = bar_mid - bar_r;
    let bar_bot = bar_mid + bar_r;
    p.tile(
        [LEFT, bar_top, RIGHT, bar_bot],
        bar_r,
        if p.light {
            [0, 0, 0, if dragging || fader_hover { 20 } else { 14 }]
        } else {
            [255, 255, 255, if dragging || fader_hover { 30 } else { 22 }]
        },
    );

    if (active || muted_coral) && level > 0.0 {
        let min_w = bar_r * 2.;
        let fill_r = (LEFT + level * (RIGHT - LEFT)).max(LEFT + min_w).min(RIGHT);
        let fill_alpha: u8 = if dragging || fader_hover { 248 } else { 226 };
        p.tile(
            [LEFT, bar_top, fill_r, bar_bot],
            bar_r,
            [rgb[0], rgb[1], rgb[2], fill_alpha],
        );
    }

    if can_drag {
        area(areas, [LEFT - 4., y + 24., RIGHT + 4., y + height], fader_hit);
    } else if fader_hit == detail_hit {
        area(areas, [LEFT - 4., y + 24., RIGHT + 4., y + height], fader_hit);
        area(areas, [LEFT + 26., y, pill_l - 6., y + 22.], detail_hit);
    }
    if can_toggle {
        area(areas, icon_rect, toggle_hit);
    }
    area(areas, detail_rect, detail_hit);
}

#[allow(clippy::too_many_arguments)]
fn paint_footer_pill(
    p: &Popup,
    icons: &HashMap<&str, Glyph>,
    rect: [f32; 4],
    icon_name: &str,
    label: &str,
    active: bool,
    tint_rgb: Option<[u8; 3]>,
    font: &IDWriteTextFormat,
    hover: bool,
    pressed: bool,
) {
    let [l, t, r, b] = rect;
    let cy = (t + b) * 0.5;
    let fill = if let Some(rgb) = tint_rgb {
        if active {
            let a: u8 = if pressed { 52 } else if hover { 44 } else { 32 };
            [rgb[0], rgb[1], rgb[2], a]
        } else {
            let a: u8 = if pressed { 24 } else if hover { 18 } else { 9 };
            if p.light { [0, 0, 0, a] } else { [255, 255, 255, a] }
        }
    } else if p.light {
        if active {
            if pressed { [255, 255, 255, 232] } else if hover { [255, 255, 255, 218] } else { [255, 255, 255, 198] }
        } else if pressed {
            [0, 0, 0, 20]
        } else if hover {
            [0, 0, 0, 14]
        } else {
            [0, 0, 0, 8]
        }
    } else if active {
        if pressed { [255, 255, 255, 40] } else if hover { [255, 255, 255, 32] } else { [255, 255, 255, 22] }
    } else if pressed {
        [255, 255, 255, 24]
    } else if hover {
        [255, 255, 255, 18]
    } else {
        [255, 255, 255, 9]
    };
    p.tile(rect, 10., fill);

    let text_w: f32 = label
        .chars()
        .map(|c| if c.is_ascii() { 6.3 } else { 11.5 })
        .sum();
    let icon_sz = 13.;
    let inner_gap = 5.;
    let total_w = icon_sz + inner_gap + text_w;
    let start_x = (l + r - total_w) * 0.5;
    let icon_color = if active {
        tint_rgb.map_or_else(|| p.ink(), |rgb| [rgb[0], rgb[1], rgb[2], 245])
    } else if hover {
        p.ink()
    } else {
        p.muted()
    };
    let text_color = if active || hover { p.ink() } else { p.muted() };
    glyph(icons, icon_name, p, [start_x + icon_sz * 0.5, cy], icon_sz, icon_color);
    p.text(label, [start_x + icon_sz + inner_gap, t, r - 4., b], text_color, font);
}

#[cfg(test)]
mod overview_tests {
    use super::*;

    #[test]
    fn overview_height_matches_option3_sculpted_layout() {
        let available = available_modules(true);
        assert_eq!(
            overview_height(203, available, 2),
            OVERVIEW_PAD + 3. * 48. + 2. * OVERVIEW_GAP + 22. + 36. + OVERVIEW_PAD
        );
        assert_eq!(
            overview_height(75, available, 0),
            OVERVIEW_PAD + 48. + 22. + 36. + OVERVIEW_PAD
        );
        assert_eq!(
            overview_height(0, available, 0),
            OVERVIEW_PAD + 44. + 22. + 36. + OVERVIEW_PAD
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
