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
            DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER,
            IDWriteTextFormat,
        },
        Media::Audio::Endpoints::IAudioEndpointVolume,
        System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_LBUTTON},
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
const WIDTH: f32 = 328.;
const LEFT: f32 = 10.;
const RIGHT: f32 = WIDTH - LEFT;
const VOLUME_LEFT: f32 = 57.;
const VOLUME_RIGHT: f32 = 249.;
const VOLUME_THUMB_RADIUS: f32 = 5.;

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
    Edit(u32),
    Radio(u32),
    Night,
    Volume,
    Mute,
    Refresh,
    Detail(usize),
    Apply,
    Remove,
    Input,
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
    loaded: bool,
}

impl Snapshot {
    pub(crate) fn read() -> Receiver<Self> {
        start_job(|| {
            let radios = devices::radios().unwrap_or_default();
            Self {
                volume: devices::read_volume().ok(),
                night: devices::night_light(),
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
    center_font: IDWriteTextFormat,
    device_font: IDWriteTextFormat,
    icons: HashMap<&'static str, Glyph>,
    state: Snapshot,
    modules: u32,
    available_modules: u32,
    controls: Controls,
    choices: Vec<Device>,
    selected: Option<usize>,
    areas: Vec<ClickArea>,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    requested_power: Option<bool>,
    verify_power_at: Option<Instant>,
    offset: usize,
    user_drag: Option<Hit>,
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
        light: bool,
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
            light,
            Some(settings.appearance.status_tint(light)),
        )?;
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
        let window = Popup::embedded(instance, parent, bounds, 83., dpi, light)?;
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
        let center_font = popup::font(12., scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        unsafe {
            center_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        }
        let mut panel = Self {
            fonts: [
                popup::font(13., scale, DWRITE_FONT_WEIGHT_MEDIUM)?,
                popup::font(11., scale, DWRITE_FONT_WEIGHT_NORMAL)?,
                popup::font(12., scale, DWRITE_FONT_WEIGHT_NORMAL)?,
            ],
            center_font,
            device_font: popup::font(13., scale, DWRITE_FONT_WEIGHT_NORMAL)?,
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
            choices: Vec::new(),
            selected: None,
            areas: Vec::new(),
            hover: None,
            pressed: None,
            requested_power: None,
            verify_power_at: None,
            offset: 0,
            user_drag: None,
            volume_drag: None,
            volume_changed_since_scan: false,
            task: None,
            sensors: None,
            overview_light: None,
            next_poll: Instant::now() + Duration::from_millis(1500),
            access: None,
            message: None,
            light: lighting_page::State::new(settings.preferences.lighting_enabled),
            low_energy: HashMap::new(),
            input: Zeroizing::new(Vec::new()),
            input_focus: None,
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
            ("Forward", "M 9,5 L 16,12 L 9,19"),
            ("Back", "M 15,5 L 8,12 L 15,19"),
            ("Refresh", "M 20,4 V 9 H 15 M 20,9 A 8,8 0 1 0 20,15"),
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
        let height = if self.page == Page::Lighting {
            self.light.height()
        } else {
            panel_height(self.page, self.modules, self.available_modules, self.choices.len())
        };
        if (self.window.height - height).abs() <= 0.01 {
            return Ok(());
        }
        if let Some((parent, bounds, dpi)) = self.host {
            self.window = Popup::embedded(
                self.instance,
                parent,
                bounds,
                height,
                dpi,
                self.window.light,
            )?;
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

    pub(crate) fn snapshot(&self) -> Snapshot {
        self.state.clone()
    }
    pub fn repaint(&mut self) -> Result<()> {
        self.paint()
    }
    pub fn light_snapshot(&self) -> Option<&crate::lighting::Snapshot> {
        self.light.snapshot.as_ref()
    }
    pub fn light_preview(&self) -> Option<crate::lighting::Snapshot> {
        self.light.preview_snapshot()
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
        if self.input_focus.is_none() {
            self.input_focus = Some(self.window.focus_text());
        }
    }

    fn clear_input(&mut self) {
        self.input.zeroize();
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
        if self.page == Page::Lighting {
            if let Some(editor) = self
                .light
                .editor
                .as_mut()
                .filter(|editor| editor.field.is_some())
            {
                if matches!(code, 13 | 27) {
                    self.clear_input();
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
        if self.volume_drag.is_some() { return Ok(()); }
        let target = self.hit(point).filter(|hit| *hit != Hit::Volume);
        if target != self.hover {
            self.hover = target;
            self.paint()?;
        }
        Ok(())
    }

    pub fn scroll(&mut self, clicks: i32) -> Result<()> {
        if self.page == Page::Lighting && self.light.scroll(clicks) {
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

    pub fn wheel(&mut self, point: POINT, delta: i16) -> Result<()> {
        if self.volume_drag.is_none() && self.hit(point) == Some(Hit::Volume) {
            if let Some(volume) = self.state.volume {
                self.set_slider_volume(volume.level + f32::from(delta) / 120. * 0.02)?;
            }
            return Ok(());
        }
        self.scroll(i32::from(delta) / 120)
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
        self.volume_drag.is_some()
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
        self.hover = hit.filter(|hit| *hit != Hit::Volume);
        if hit == Some(Hit::Volume) {
            if let Some(volume) = self.state.volume
                && let Ok(endpoint) = devices::volume_endpoint()
            {
                let thumb = VOLUME_LEFT + volume.level * (VOLUME_RIGHT - VOLUME_LEFT);
                let offset = self.window.client(point).0 - thumb;
                let grab_offset = if offset.abs() <= VOLUME_THUMB_RADIUS { offset } else { 0. };
                self.volume_drag = Some(VolumeDrag { endpoint, grab_offset });
                unsafe { SetCapture(self.hwnd()) };
                if grab_offset == 0. { return self.drag(point); }
            }
            return Ok(None);
        }
        if matches!(
            hit,
            Some(Hit::Appearance(_) | Hit::Light(lighting_page::Hit::Adjust(_)))
        ) {
            self.clear_input();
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
                let position = f64::from(((x - 19.) / 286.).clamp(0., 1.));
                match index {
                    0 => self.controls.icon_size = (16. + position * 32.).round(),
                    1 => self.controls.hover_scale = (100. + position * 75.).round() / 100.,
                    _ => self.controls.bottom_gap = (position * 48.).round(),
                }
                self.paint()?;
                return Ok(Some(Change::Appearance(self.controls)));
            }
            Some(Hit::Light(lighting_page::Hit::Adjust(control))) => {
                self.light.preview(control, x, y);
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
            return change;
        }
        let pressed = self.pressed.take();
        if self.user_drag.is_some() {
            let result = self.drag(point);
            if let Some(Hit::Light(lighting_page::Hit::Adjust(control))) = self.user_drag {
                if let Some(value) = self.light.commit(control) {
                    self.write_light(control.property(), serde_json::json!(value));
                }
            }
            self.user_drag = None;
            let _ = unsafe { ReleaseCapture() };
            return result;
        }
        let Some(hit) = self.hit(point).filter(|hit| Some(*hit) == pressed) else {
            self.paint()?;
            return Ok(None);
        };
        let mut change = None;
        match hit {
            Hit::Page(page) => {
                self.clear_input();
                self.light.clear_login();
                self.light.picker = false;
                self.light.editor = None;
                self.page = page;
                self.hover = None;
                self.message = None;
                self.selected = None;
                self.offset = 0;
                self.choices.clear();
                self.scan();
                self.resize()?;
            }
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
                self.clear_input();
                self.selected = Some(index);
                self.resize()?;
            }
            Hit::Input => self.focus_input(),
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
                let preview = Settings::new(std::path::PathBuf::new(), std::path::PathBuf::new());
                self.controls = preview.appearance.controls;
                change = Some(Change::Appearance(self.controls));
            }
            Hit::Volume | Hit::Appearance(_) | Hit::Detail(_) | Hit::Night | Hit::Mute => {}
        }
        self.paint()?;
        Ok(change)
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
        match action {
            Light::Power => {
                if let Some(power) = self
                    .requested_power
                    .or_else(|| self.light.snapshot.as_ref().and_then(|item| item.power()))
                {
                    self.requested_power = Some(!power);
                    self.verify_power_at = None;
                    self.overview_light = None;
                    crate::lighting::recipes::stop();
                    self.submit_power();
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
            Light::Picker => {
                self.light.picker = !self.light.picker;
                self.light.offset = 0;
                self.resize()?;
            }
            Light::Select(index) => {
                if self.task.is_none() {
                    if let (Some(device), Some(client)) = (
                        self.light.devices.get(index).cloned(),
                        self.light.client.clone(),
                    ) {
                        let previous = self.light.snapshot.clone();
                        let devices = self.light.devices.clone();
                        self.light.picker = false;
                        self.message = Some("正在读取灯具…");
                        self.resize()?;
                        self.submit(move || {
                            let mut client =
                                client.lock().unwrap_or_else(|error| error.into_inner());
                            let result = client
                                .open(device, previous)
                                .inspect(|snapshot| client.save(devices, snapshot.clone()));
                            Reply::Light(result)
                        });
                    }
                }
            }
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
                if let Some(store) = &self.light.recipes {
                    let row = if let Light::EditRecipe(index) = action {
                        Some(index)
                    } else {
                        None
                    };
                    self.light.editor = Some(lighting_page::Editor::new(store, row));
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
                recipes::stop();
                self.scan_light();
            }
            _ => {}
        }
        Ok(())
    }

    fn write_light(&mut self, name: &'static str, value: serde_json::Value) {
        if self.task.is_some() {
            return;
        }
        if let Some((client, snapshot)) = self.light.operation() {
            crate::lighting::recipes::stop();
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

    pub fn poll(&mut self, now: Instant) -> Result<()> {
        self.window.tick(now)?;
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
        let mut changed = false;
        if self.hover.is_some() && self.user_drag.is_none() {
            let mut cursor = POINT::default();
            if unsafe { GetCursorPos(&mut cursor) }.is_ok() && self.window.local(cursor).is_none() {
                self.hover = None;
                changed = true;
            }
        }
        if self.pressed.is_some()
            && self.user_drag.is_none()
            && unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } >= 0
            && self.hover.is_none()
        {
            self.pressed = None;
            changed = true;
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
                            self.message = self.light.complete_discovery(result);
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
        Ok(())
    }

    fn scan(&mut self) {
        if self.task.is_some() {
            return;
        }
        let page = self.page;
        match page {
            Page::Overview => {
                self.read_sensors();
                if self.modules & self.available_modules & LIGHTING_MODULE != 0 && self.light.needs_refresh() {
                    self.read_light_in_background();
                }
            }
            Page::Lighting
                if self.light.snapshot.is_none()
                    && crate::lighting::directory()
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
                    crate::shell::background_apps()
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
        if self.task.is_some() {
            return;
        }
        if let Some(client) = self.light.client.clone() {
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

    fn paint(&mut self) -> Result<()> {
        self.areas.clear();
        self.window.surface()?;
        if self.window.is_embedded() {
            let p = &self.window;
            let input = self.input_focus.is_some().then_some(self.input.as_slice());
            self.light.paint(
                p,
                &self.fonts,
                &self.center_font,
                &mut self.areas,
                self.hover,
                self.task.is_some(),
                self.requested_power,
                input,
                self.message,
            )?;
            feedback(p, &self.areas, self.hover, self.pressed);
            p.canvas.finish()?;
            return self.window.show();
        }
        let [primary, secondary, body] = &self.fonts;
        let p = &self.window;
        let normal = p.ink();
        let muted = p.muted();
        let title_left = if matches!(self.page, Page::Overview | Page::Editor) {
            19.
        } else {
            48.
        };
        let detail_radio = match self.page {
            Page::Wifi => Some((1, self.state.radios.wifi)),
            Page::Bluetooth => Some((2, self.state.radios.bluetooth)),
            _ => None,
        };
        let title_top = if detail_radio.is_some() {
            10.
        } else if self.page == Page::Audio {
            18.
        } else {
            12.
        };
        p.text(
            self.page.title(),
            [title_left, title_top, RIGHT - 75., title_top + 24.],
            normal,
            primary,
        );
        if self.page == Page::Overview || self.page == Page::Editor {
            button(
                p,
                [RIGHT - 42., 11., RIGHT, 35.],
                self.hover
                    == Some(Hit::Page(if self.page == Page::Overview {
                        Page::Editor
                    } else {
                        Page::Overview
                    })),
            );
            p.text(
                if self.page == Page::Overview {
                    "编辑"
                } else {
                    "完成"
                },
                [RIGHT - 34., 11., RIGHT, 35.],
                muted,
                body,
            );
            area(
                &mut self.areas,
                [RIGHT - 42., 11., RIGHT, 35.],
                Hit::Page(if self.page == Page::Overview {
                    Page::Editor
                } else {
                    Page::Overview
                }),
            );
        } else {
            let header_y = if detail_radio.is_some() || self.page == Page::Audio {
                30.
            } else {
                27.
            };
            glyph(&self.icons, "Back", p, [26., header_y], 9., normal);
            area(
                &mut self.areas,
                [11., header_y - 15., 41., header_y + 15.],
                Hit::Page(Page::Overview),
            );
            if self.page != Page::Dock {
                glyph(
                    &self.icons,
                    "Refresh",
                    p,
                    [RIGHT - 16., header_y],
                    11.,
                    normal,
                );
                let action = if self.page == Page::Lighting {
                    Hit::Light(lighting_page::Hit::Refresh)
                } else {
                    Hit::Refresh
                };
                area(
                    &mut self.areas,
                    [RIGHT - 31., header_y - 15., RIGHT - 1., header_y + 15.],
                    action,
                );
            }
            if let Some((flag, on)) = detail_radio {
                p.text(
                    &if flag == 1 {
                        self.state.wifi_status()
                    } else {
                        radio_summary(on)
                    },
                    [title_left, 32., RIGHT - 85., 48.],
                    muted,
                    secondary,
                );
                switch(p, RIGHT - 58., header_y, on);
                if on.is_some() && self.task.is_none() {
                    area(
                        &mut self.areas,
                        switch_target(RIGHT - 58., header_y),
                        Hit::Radio(flag),
                    );
                }
            }
        }
        match self.page {
            Page::Overview | Page::Editor => {
                let mut y = 43.;
                for module in MODULES {
                    if self.available_modules & module.flag == 0 {
                        continue;
                    }
                    if self.page == Page::Overview && self.modules & module.flag == 0 {
                        continue;
                    }
                    let edited = self.page == Page::Editor;
                    if module.flag == 64 && !edited {
                        let shade = if p.light { 0 } else { 255 };
                        p.tile([19., y + 6.5, 309., y + 7.5], 0., [shade, shade, shade, 24]);
                        paint_audio(
                            &self.icons,
                            p,
                            primary,
                            &mut self.areas,
                            y + 18.,
                            self.state.volume,
                        );
                        y += 54.;
                        continue;
                    }
                    let height = if edited { 37. } else { 50. };
                    let row = [10., y, RIGHT, y + height];
                    let page_hit = module.page.map(Hit::Page);
                    let toggle = if edited {
                        Some(Hit::Edit(module.flag))
                    } else {
                        match module.flag {
                            1 | 2 => Some(Hit::Radio(module.flag)),
                            LIGHTING_MODULE => Some(Hit::Light(lighting_page::Hit::Power)),
                            8 => Some(Hit::Night),
                            _ => None,
                        }
                    };
                    button(p, row, page_hit.is_some() && self.hover == page_hit);
                    let center = y + height / 2.;
                    let (subtitle, on) = if edited {
                        ("".to_string(), Some(self.modules & module.flag != 0))
                    } else {
                        match module.flag {
                            1 | 2 | 8 if !self.state.loaded => ("读取中…".into(), None),
                            1 => (self.state.wifi_status(), self.state.radios.wifi),
                            2 => (
                                radio_summary(self.state.radios.bluetooth),
                                self.state.radios.bluetooth,
                            ),
                            8 => (radio_summary(self.state.night), self.state.night),
                            LIGHTING_MODULE => self.requested_power.map_or_else(
                                || self.light.summary(),
                                |power| ("正在切换…".into(), Some(power)),
                            ),
                            _ => ("未连接".into(), None),
                        }
                    };
                    badge(p, &self.icons, module.glyph, center, on.unwrap_or(false));
                    let cut = if edited { center - 11. } else { center - 17. };
                    p.text(module.name, [59., cut, 224., cut + 22.], normal, primary);
                    if !subtitle.is_empty() {
                        p.text(
                            &subtitle,
                            [59., center + 2., 232., center + 18.],
                            muted,
                            secondary,
                        );
                    }
                    if let Some(action) = page_hit.filter(|_| !edited) {
                        glyph(&self.icons, "Forward", p, [RIGHT - 15., center], 8., muted);
                        area(&mut self.areas, row, action);
                    }
                    if let Some(action) = toggle {
                        switch(p, RIGHT - 48., center, on);
                        if on.is_some()
                            && (edited || module.flag != LIGHTING_MODULE || self.light.can_toggle())
                        {
                            area(&mut self.areas, switch_target(RIGHT - 48., center), action);
                        }
                    } else if module.flag == LIGHTING_MODULE && !edited {
                        switch(p, RIGHT - 48., center, None);
                    }
                    y += height;
                }
                if self.modules & self.available_modules == 0 && self.page == Page::Overview {
                    p.text(
                        "在「编辑」里选择要显示的模块。",
                        [19., 43., RIGHT, 67.],
                        muted,
                        secondary,
                    );
                }
            }
            Page::Dock => {
                for (index, (label, value, progress)) in [
                    (
                        "图标大小",
                        format!("{:.0}", self.controls.icon_size),
                        (self.controls.icon_size - 16.) / 32.,
                    ),
                    (
                        "悬停放大",
                        format!("{:.2}×", self.controls.hover_scale),
                        (self.controls.hover_scale - 1.) / 0.75,
                    ),
                    (
                        "底部留白",
                        format!("{:.0}", self.controls.bottom_gap),
                        self.controls.bottom_gap / 48.,
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let y = 43. + index as f32 * 43.;
                    p.text(label, [19., y, 224., y + 20.], normal, body);
                    p.text(&value, [250., y, RIGHT, y + 20.], muted, secondary);
                    slider(p, 19., 305., y + 27., progress as f32);
                    area(
                        &mut self.areas,
                        [12., y + 16., 312., y + 39.],
                        Hit::Appearance(index),
                    );
                }
                button(
                    p,
                    [225., 177., RIGHT, 206.],
                    self.hover == Some(Hit::Defaults),
                );
                p.text("恢复默认", [242., 177., RIGHT, 206.], normal, body);
                area(&mut self.areas, [225., 177., RIGHT, 206.], Hit::Defaults);
            }
            Page::Lighting => {
                let input = self.input_focus.is_some().then_some(self.input.as_slice());
                self.light.paint(
                    p,
                    &self.fonts,
                    &self.center_font,
                    &mut self.areas,
                    self.hover,
                    self.task.is_some(),
                    self.requested_power,
                    input,
                    self.message,
                )?;
            }
            _ => {
                let mut y = 60.;
                for (i, row) in self.choices.iter().enumerate().skip(self.offset).take(5) {
                    let action = Hit::Detail(i);
                    let bounds = [LEFT + 1., y, RIGHT - 1., y + 47.];
                    button(
                        p,
                        bounds,
                        self.hover == Some(action) || self.selected == Some(i),
                    );
                    p.text(
                        row.name(),
                        [21., y + 5., RIGHT - 10., y + 26.],
                        normal,
                        &self.device_font,
                    );
                    p.text(
                        &row.summary(),
                        [21., y + 25., RIGHT - 10., y + 41.],
                        muted,
                        secondary,
                    );
                    area(&mut self.areas, bounds, action);
                    y += 47.;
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
                        [15., 58., RIGHT, 91.],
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
                        Device::Audio(_) => ("选择输出", false),
                        Device::App(_) => ("固定", true),
                    };
                    let y = y + 9.;
                    if self.wifi_password() {
                        let bounds = [19., y, RIGHT - 89., y + 31.];
                        p.tile(
                            bounds,
                            7.,
                            if self.typing() {
                                [112, 154, 214, 54]
                            } else {
                                [127, 127, 137, 30]
                            },
                        );
                        let displayed = if self.input.is_empty() {
                            "Wi-Fi 密码".into()
                        } else {
                            "●".repeat(self.input.len().min(25))
                        };
                        p.text(
                            &displayed,
                            [28., bounds[1], bounds[2] - 8., bounds[3]],
                            normal,
                            body,
                        );
                        if self.task.is_none() {
                            area(&mut self.areas, bounds, Hit::Input);
                        }
                    }
                    let bounds = [RIGHT - 71., y, RIGHT - 1., y + 32.];
                    let enabled = selected.is_some_and(Device::can_apply) && self.task.is_none();
                    p.tile(
                        bounds,
                        8.,
                        if !enabled {
                            [127, 127, 137, 32]
                        } else if self.hover == Some(Hit::Apply) {
                            [16, 185, 129, 79]
                        } else {
                            [16, 185, 129, 40]
                        },
                    );
                    p.stroke(
                        bounds,
                        8.,
                        if enabled {
                            [16, 185, 129, 85]
                        } else {
                            [80, 96, 89, 70]
                        },
                    );
                    p.text(
                        label,
                        [RIGHT - 52., y, RIGHT - 3., y + 32.],
                        if enabled { normal } else { muted },
                        body,
                    );
                    if enabled {
                        area(&mut self.areas, bounds, Hit::Apply);
                    }
                    if remove && enabled {
                        let bounds = [LEFT, y, LEFT + 70., y + 31.];
                        button(p, bounds, self.hover == Some(Hit::Remove));
                        p.text("取消固定", [LEFT + 7., y, LEFT + 72., y + 31.], muted, body);
                        area(&mut self.areas, bounds, Hit::Remove);
                    }
                }
            }
        }
        if self.page != Page::Lighting
            && let Some(message) = self.message
        {
            p.text(
                message,
                [19., p.height - 23., RIGHT, p.height - 5.],
                muted,
                secondary,
            );
        }
        feedback(p, &self.areas, self.hover, self.pressed);
        p.canvas.finish()?;
        self.window.show()
    }
}

fn available_modules(lighting_enabled: bool) -> u32 {
    MODULES.iter()
        .filter(|module| lighting_enabled || module.flag != LIGHTING_MODULE)
        .fold(0, |mask, module| mask | module.flag)
}

fn panel_height(page: Page, modules: u32, available: u32, choices: usize) -> f32 {
    match page {
        Page::Overview => {
            let total = MODULES
                .iter()
                .filter(|module| modules & available & module.flag != 0)
                .map(|module| if module.flag == 64 { 54. } else { 50. })
                .sum::<f32>();
            (43. + total + 11.).max(82.)
        }
        Page::Editor => 53. + 37. * available.count_ones() as f32,
        Page::Dock => 218.,
        Page::Lighting => 83.,
        _ if choices == 0 => 95.,
        _ => 113. + choices.min(5) as f32 * 47.,
    }
}

fn area(areas: &mut Vec<ClickArea>, bounds: [f32; 4], action: Hit) {
    areas.push(ClickArea { bounds, action });
}

fn feedback(p: &Popup, areas: &[ClickArea], hover: Option<Hit>, pressed: Option<Hit>) {
    let Some(hit) = hover else { return };
    if let Some(area) = areas.iter().rev().find(|area| area.action == hit) {
        let shade = if p.light { 0 } else { 255 };
        let switch = matches!(
            hit,
            Hit::Radio(_) | Hit::Night | Hit::Edit(_) | Hit::Light(lighting_page::Hit::Power)
        );
        p.tile(
            area.bounds,
            if switch { 12. } else { 7. },
            [
                shade,
                shade,
                shade,
                if pressed == Some(hit) { 55 } else { 28 },
            ],
        );
    }
}

fn switch_target(x: f32, y: f32) -> [f32; 4] {
    [x - 20., y - 12., x + 20., y + 12.]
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
            p.pixel(1.2),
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
    let bounds = [19.5, y - 15., 49.5, y + 15.];
    p.tile(bounds, 8., color);
    let shade = if p.light { 0 } else { 255 };
    p.stroke(
        bounds,
        8.,
        [shade, shade, shade, if enabled { 40 } else { 18 }],
    );
    glyph(icons, icon, p, [34.5, y], 14., p.ink());
}

fn switch(p: &Popup, x: f32, y: f32, enabled: Option<bool>) {
    let on = enabled == Some(true);
    let track = if on {
        [16, 185, 129, 255]
    } else if p.light {
        [0, 0, 0, 24]
    } else {
        [255, 255, 255, 24]
    };
    let bounds = [x - 17., y - 9., x + 17., y + 9.];
    p.tile(bounds, 9., track);
    let shade = if p.light || on { 0 } else { 255 };
    p.stroke(bounds, 9., [shade, shade, shade, if on { 90 } else { 40 }]);
    let thumb = if on {
        [255, 255, 255, 255]
    } else {
        [200, 196, 206, if enabled.is_none() { 100 } else { 255 }]
    };
    let center = x + if on { 8. } else { -8. };
    p.tile([center - 6., y - 6., center + 6., y + 6.], 6., thumb);
}

fn paint_audio(
    icons: &HashMap<&str, Glyph>,
    p: &Popup,
    font: &IDWriteTextFormat,
    areas: &mut Vec<ClickArea>,
    y: f32,
    volume: Option<Volume>,
) {
    let center = y + 15.;
    let muted = volume.is_some_and(|volume| volume.muted);
    glyph(
        icons,
        if muted { "Muted" } else { "Volume" },
        p,
        [34., center],
        13.,
        p.ink(),
    );
    glyph(icons, "Forward", p, [RIGHT - 16., center], 8., p.muted());
    let shade = if p.light { 0 } else { 255 };
    let x = VOLUME_LEFT + volume.map_or(0., |volume| volume.level) * (VOLUME_RIGHT - VOLUME_LEFT);
    p.tile(
        [VOLUME_LEFT, center - 2., VOLUME_RIGHT, center + 2.],
        2.,
        [shade, shade, shade, 38],
    );
    if x > VOLUME_LEFT {
        p.tile(
            [VOLUME_LEFT, center - 2., x, center + 2.],
            2.,
            [52, 211, 153, 255],
        );
    }
    p.tile(
        [x - VOLUME_THUMB_RADIUS, center - VOLUME_THUMB_RADIUS,
         x + VOLUME_THUMB_RADIUS, center + VOLUME_THUMB_RADIUS],
        VOLUME_THUMB_RADIUS,
        p.ink(),
    );
    let readout = volume.map_or_else(
        || "—".into(),
        |volume| format!("{:.0}%", volume.level * 100.),
    );
    p.text(&readout, [262., y, RIGHT - 25., y + 29.], p.muted(), font);
    if volume.is_some() {
        area(areas, [18., y, 45., y + 30.], Hit::Mute);
        area(
            areas,
            [VOLUME_LEFT - 5., y, VOLUME_RIGHT + 5., y + 30.],
            Hit::Volume,
        );
    }
    area(
        areas,
        [RIGHT - 27., y, RIGHT, y + 30.],
        Hit::Page(Page::Audio),
    );
}

fn slider(p: &Popup, left: f32, right: f32, y: f32, progress: f32) {
    let line = if p.light {
        [0, 0, 0, 32]
    } else {
        [255, 255, 255, 46]
    };
    p.tile([left, y - 2., right, y + 2.], 2., line);
    let x = left + progress.clamp(0., 1.) * (right - left);
    if x > left {
        p.tile([left, y - 2., x, y + 2.], 2., p.ink());
    }
    p.tile([x - 5., y - 5., x + 5., y + 5.], 5., p.ink());
}

fn radio_summary(value: Option<bool>) -> String {
    match value {
        Some(true) => "已开启",
        Some(false) => "已关闭",
        None => "不可用",
    }
    .into()
}
