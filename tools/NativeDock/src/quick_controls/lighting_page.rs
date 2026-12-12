use super::lamp_cards::{Action, Cards};
use super::{ClickArea, Hit as PanelHit, RIGHT, area, button, slider, switch};
use crate::{
    lighting::{self, Client, Device, Saved, Snapshot, auth, recipes},
    popup::Popup,
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows::{
    Win32::Graphics::{Direct2D::ID2D1Bitmap, DirectWrite::IDWriteTextFormat},
    core::Result,
};

const L: f32 = 18.;
const R: f32 = RIGHT - 8.;
const TRACK_LEFT: f32 = L + 7.;
const TRACK_RIGHT: f32 = R - 7.;
const COLOR_BOUNDS: [f32; 4] = [L, 158., R, 284.];
const PALETTE: [u32; 7] = [
    0xFF726F, 0xFFB566, 0xFFE8A3, 0xA0E9BA, 0x7CB9FF, 0xBAA1FF, 0xF2A3D6,
];

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Color,
    White,
    Scene,
    Recipes,
}

impl Tab {
    fn available(self, lamp: &Snapshot) -> bool {
        match self {
            Self::Color => lamp.writable("color").is_some(),
            Self::White => lamp.writable("color-temperature").is_some(),
            Self::Scene => lamp.writable("mode").is_some_and(|p| !p.choices.is_empty()),
            Self::Recipes => {
                lamp.writable("brightness").is_some()
                    && (Self::White.available(lamp) || Self::Color.available(lamp))
            }
        }
    }

    fn initial(lamp: &Snapshot) -> Self {
        if lamp.number("current-color-mode") == Some(2) && Self::White.available(lamp) {
            return Self::White;
        }
        [Self::Color, Self::White, Self::Scene]
            .into_iter()
            .find(|tab| tab.available(lamp))
            .unwrap_or(Self::White)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Control {
    Color,
    Hue,
    Temperature,
    Brightness,
}

impl Control {
    pub fn property(self) -> &'static str {
        match self {
            Self::Color | Self::Hue => "color",
            Self::Temperature => "color-temperature",
            Self::Brightness => "brightness",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Hit {
    Power,
    SeatSensing(bool),
    Tab(Tab),
    Adjust(Control),
    Preset(u32),
    Temperature(u32),
    Brightness(u32),
    Scene(u32),
    Hex,
    Refresh,
    AllLights,
    Card(usize, Action),
    Login,
    CancelLogin,
    NewRecipe,
    EditRecipe(usize),
    RunRecipe(usize),
    RemoveRecipe(usize),
    UndoRecipe,
    StopRecipe,
    Field(usize),
    Effect(u8),
    White(bool),
    PickEditorColor(u32),
    PickEditorTemp(u32),
    CaptureCurrent,
    SaveRecipe,
    TryRecipe,
    CloseEditor,
}

pub struct State {
    pub client: Option<Arc<Mutex<Client>>>,
    pub snapshot: Option<Snapshot>,
    pub devices: Vec<Device>,
    pub details: bool,
    pub cards: Cards,
    pub login: Option<auth::Session>,
    qr: Option<(Vec<u8>, ID2D1Bitmap)>,
    updated: Option<Instant>,
    online: bool,
    pub tab: Tab,
    pub offset: usize,
    hue: Option<f32>,
    preview: Option<(Control, u32)>,
    pub recipes: Option<recipes::Store>,
    pub editor: Option<Editor>,
}

pub struct Editor {
    row: Option<usize>,
    recipe: recipes::Recipe,
    values: [Vec<u16>; 6],
    pub field: Option<usize>,
}

impl Editor {
    pub fn new(store: &recipes::Store, row: Option<usize>, lamp: &Snapshot) -> Self {
        let recipe = row
            .and_then(|row| store.entries().get(row))
            .cloned()
            .unwrap_or_else(|| recipes::Recipe {
                white: !Tab::Color.available(lamp),
                temperature: lamp.number("color-temperature").unwrap_or(2700),
                ..Default::default()
            });
        let values = [
            recipe.name.clone(),
            recipe.colors.join(", "),
            recipe.temperature.to_string(),
            recipe.brightness.to_string(),
            format!("{:.0}", recipe.period_seconds),
            recipe.minimum_brightness.to_string(),
        ]
        .map(|text| text.encode_utf16().collect());
        Self {
            row,
            recipe,
            values,
            field: None,
        }
    }

    pub fn value(&self) -> lighting::Result<recipes::Recipe> {
        let mut recipe = self.recipe.clone();
        let parts = self
            .values
            .each_ref()
            .map(|value| String::from_utf16_lossy(value));
        recipe.name = parts[0].clone();
        if !recipe.white {
            recipe.colors = parts[1]
                .split([',', '，'])
                .map(str::trim)
                .map(str::to_string)
                .collect();
        }
        let invalid = "请检查亮度、色温和周期。";
        if recipe.white {
            recipe.temperature = parts[2].trim().parse().map_err(|_| invalid)?;
        }
        recipe.brightness = parts[3].trim().parse().map_err(|_| invalid)?;
        if recipe.effect != 0 {
            recipe.period_seconds = parts[4].trim().parse().map_err(|_| invalid)?;
        }
        if recipe.effect == 1 {
            recipe.minimum_brightness = parts[5].trim().parse().map_err(|_| invalid)?;
        }
        recipe.normalize()
    }

    pub fn row(&self) -> Option<usize> {
        self.row
    }
    pub fn effect(&mut self, effect: u8) {
        self.recipe.effect = effect;
        if effect >= 2 {
            self.recipe.white = false;
        }
    }
    pub fn white(&mut self, white: bool) {
        self.recipe.white = white && self.recipe.effect < 2;
    }

    pub fn pick_color(&mut self, color: u32) {
        self.recipe.white = false;
        let hex = format!("#{:06X}", color & 0xFFFFFF);
        let text = if matches!(self.recipe.effect, 2 | 3) {
            let current = String::from_utf16_lossy(&self.values[1]);
            let mut list: Vec<String> = current
                .split([',', '，'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if list.len() >= 5 {
                list.remove(0);
            }
            if !list.last().is_some_and(|last| last.eq_ignore_ascii_case(&hex)) {
                list.push(hex);
            }
            list.join(", ")
        } else {
            hex
        };
        self.values[1] = text.encode_utf16().collect();
    }

    pub fn pick_temp(&mut self, temp: u32) {
        self.recipe.white = true;
        self.values[2] = temp.to_string().encode_utf16().collect();
    }

    pub fn capture_from(&mut self, snapshot: &Snapshot) {
        if let Some(bri) = snapshot.number("brightness") {
            self.values[3] = bri.clamp(1, 100).to_string().encode_utf16().collect();
        }
        let is_white = (!Tab::Color.available(snapshot)
            || snapshot.number("current-color-mode") == Some(2))
            && self.recipe.effect < 2;
        if is_white {
            self.recipe.white = true;
            if let Some(temp) = snapshot.number("color-temperature") {
                self.values[2] = temp.to_string().encode_utf16().collect();
            }
        } else if let Some(color) = snapshot.number("color") {
            self.pick_color(color);
        }
    }

    pub fn enter(&mut self, code: u16) {
        let Some(field) = self.field else {
            return;
        };
        let value = &mut self.values[field];
        match code {
            8 => {
                if value
                    .pop()
                    .is_some_and(|last| (0xdc00..=0xdfff).contains(&last))
                    && value
                        .last()
                        .is_some_and(|last| (0xd800..=0xdbff).contains(last))
                {
                    value.pop();
                }
            }
            32..=65533
                if field == 0
                    || field == 1
                        && ((code as u8).is_ascii_hexdigit()
                            || matches!(code, 32 | 35 | 44 | 65292))
                    || field >= 2 && (48..=57).contains(&code) =>
            {
                if value.len() < [48, 80, 5, 3, 3, 3][field] {
                    value.push(code);
                }
            }
            _ => {}
        }
    }
}

impl State {
    pub fn new(enabled: bool) -> Self {
        let directory = enabled.then(lighting::directory).flatten();
        let saved = directory.as_deref().and_then(lighting::cached);
        let (snapshot, devices) = saved
            .map(|saved| (Some(saved.snapshot), saved.devices))
            .unwrap_or_default();
        let client = enabled.then(lighting::shared_client).flatten();
        let tab = snapshot.as_ref().map(Tab::initial).unwrap_or(Tab::White);
        let mut cards = Cards::default();
        cards.sync(&devices, snapshot.as_ref());
        Self {
            client,
            snapshot,
            devices,
            details: false,
            cards,
            login: None,
            qr: None,
            updated: None,
            online: false,
            tab,
            offset: 0,
            hue: None,
            preview: None,
            recipes: None,
            editor: None,
        }
    }

    pub fn complete_discovery(&mut self, result: lighting::Result<Saved>) -> Option<&'static str> {
        match result {
            Ok(saved) => {
                self.cards.sync(&saved.devices, Some(&saved.snapshot));
                self.devices = saved.devices;
                self.complete(Ok(saved.snapshot))
            }
            Err(error) => self.complete(Err(error)),
        }
    }

    pub fn set_qr(&mut self, p: &Popup, bytes: Vec<u8>) -> Result<()> {
        let bitmap = p.canvas.bitmap_from_bytes(&bytes)?;
        self.qr = Some((bytes, bitmap));
        Ok(())
    }

    pub fn reset_bitmap(&mut self, p: &Popup) {
        if let Some((bytes, bitmap)) = &mut self.qr {
            if let Ok(image) = p.canvas.bitmap_from_bytes(bytes) {
                *bitmap = image;
            }
        }
    }

    pub fn clear_login(&mut self) {
        self.login = None;
        self.qr = None;
    }

    pub fn complete(&mut self, result: lighting::Result<Snapshot>) -> Option<&'static str> {
        self.updated = Some(Instant::now());
        self.preview = None;
        match result {
            Ok(snapshot) => {
                if self
                    .snapshot
                    .as_ref()
                    .is_none_or(|old| old.device.id != snapshot.device.id)
                {
                    self.tab = Tab::initial(&snapshot);
                    self.hue = None;
                    self.offset = 0;
                    self.editor = None;
                }
                self.online = !snapshot.values.is_empty();
                self.snapshot = Some(snapshot);
                None
            }
            Err(error) => {
                self.online = false;
                Some(error)
            }
        }
    }

    pub fn operation(&self) -> Option<(Arc<Mutex<Client>>, Snapshot)> {
        Some((self.client.clone()?, self.snapshot.clone()?))
    }

    pub fn needs_refresh(&self) -> bool {
        self.needs_refresh_after(6)
    }

    pub fn needs_refresh_after(&self, seconds: u64) -> bool {
        self.snapshot.is_some()
            && self
                .updated
                .is_none_or(|time| time.elapsed() >= Duration::from_secs(seconds))
    }

    pub fn preview_snapshot(&self) -> Option<Snapshot> {
        let mut snapshot = self.snapshot.clone()?;
        if let Some((control, value)) = self.preview {
            snapshot
                .values
                .insert(control.property().into(), serde_json::json!(value));
            let mode = match control {
                Control::Color | Control::Hue => Some(1),
                Control::Temperature => Some(2),
                _ => None,
            };
            if let Some(mode) =
                mode.filter(|_| snapshot.properties.contains_key("current-color-mode"))
            {
                snapshot
                    .values
                    .insert("current-color-mode".into(), serde_json::json!(mode));
            }
        }
        Some(snapshot)
    }

    pub fn can_toggle(&self) -> bool {
        self.client.is_some()
            && self
                .snapshot
                .as_ref()
                .is_some_and(|s| s.power().is_some() && s.writable("on").is_some())
    }

    pub fn power_is_current(&self) -> bool {
        self.online && self.updated.is_some()
    }

    pub fn summary(&self) -> (String, Option<bool>) {
        if self.devices.len() > 1 && !self.details {
            return (format!("{} 盏灯", self.devices.len()), None);
        }
        let Some(snapshot) = &self.snapshot else {
            return ("连接米家灯具".into(), None);
        };
        if !self.online {
            let status = if self.updated.is_none() {
                "正在读取…"
            } else {
                "灯具暂时离线"
            };
            return (
                format!("{status} · {}", snapshot.device.name),
                snapshot.power(),
            );
        }
        let power = snapshot.power();
        let text = match power {
            Some(true) => snapshot
                .number("brightness")
                .map(|value| format!("{value}%"))
                .unwrap_or_else(|| "已开启".into()),
            Some(false) => "已关闭".into(),
            None => "灯具暂时离线".into(),
        };
        (format!("{text} · {}", snapshot.device.name), power)
    }

    pub fn grouped(&self) -> bool {
        self.has_cards() && !self.details && self.login.is_none()
    }

    pub fn can_return_to_list(&self) -> bool {
        self.details && self.has_cards() && self.login.is_none()
    }

    pub fn has_cards(&self) -> bool {
        self.devices.len() > 1 || self.cards.focused().is_some()
    }

    pub fn height(&self, width: f32) -> f32 {
        if self.login.is_some() {
            return 306.;
        }
        if self.grouped() {
            return self.cards.height(width);
        }
        if self.snapshot.is_none() {
            return 114.;
        }
        self.brightness_y() + 62.
    }

    fn choice_count(&self) -> usize {
        self.snapshot
            .as_ref()
            .and_then(|s| s.writable("mode"))
            .map_or(0, |p| p.choices.len())
    }

    pub fn scroll(&mut self, clicks: i32, width: f32) -> bool {
        if self.grouped() {
            return self.cards.scroll(clicks, width);
        }
        if self.tab == Tab::Recipes && self.editor.is_none() {
            let count =
                self.recipes
                    .as_ref()
                    .zip(self.snapshot.as_ref())
                    .map_or(0, |(store, lamp)| {
                        store
                            .entries()
                            .iter()
                            .filter(|r| r.supported_by(lamp))
                            .count()
                    });
            let next =
                (self.offset as i32 - clicks * 2).clamp(0, count.saturating_sub(8) as i32) as usize;
            let changed = next != self.offset;
            self.offset = next;
            return changed;
        }
        if self.tab != Tab::Scene {
            return false;
        }
        let next = (self.offset as i32 - clicks * 2)
            .clamp(0, self.choice_count().saturating_sub(12) as i32) as usize;
        let changed = next != self.offset;
        self.offset = next;
        changed
    }

    fn brightness_y(&self) -> f32 {
        // Keep identical panel height across all 4 tabs and the recipe editor so nothing jumps!
        398.
    }

    fn number(&self, name: &str) -> Option<u32> {
        self.preview
            .filter(|(control, _)| control.property() == name)
            .map(|(_, value)| value)
            .or_else(|| self.snapshot.as_ref()?.number(name))
    }

    pub fn preview(&mut self, control: Control, x: f32, y: f32) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let Some(property) = snapshot.writable(control.property()) else {
            return;
        };
        let (left, right) = if control == Control::Color {
            (L, R)
        } else {
            (TRACK_LEFT, TRACK_RIGHT)
        };
        let t = ((x - left) / (right - left)).clamp(0., 1.);
        let current = self.number("color").unwrap_or(0xffffff);
        let (hue, saturation, value) = rgb_to_hsv(current);
        let value = match control {
            Control::Color => hsv_to_rgb(
                self.hue.unwrap_or(hue),
                t,
                (1. - (y - COLOR_BOUNDS[1]) / 126.).clamp(0., 1.),
            ),
            Control::Hue => {
                let hue = (t * 359.).round();
                self.hue = Some(hue);
                hsv_to_rgb(hue, saturation, value)
            }
            _ => {
                let span = property.maximum.saturating_sub(property.minimum);
                let step = property.step.max(1);
                property.minimum + ((span as f32 * t / step as f32).round() as u32 * step).min(span)
            }
        };
        self.preview = Some((
            control,
            value.clamp(property.minimum, property.maximum.max(property.minimum)),
        ));
    }

    pub fn commit(&mut self, control: Control) -> Option<u32> {
        self.preview
            .filter(|(preview, _)| *preview == control)
            .map(|(_, value)| value)
    }

    pub fn preview_preset(&mut self, value: u32) {
        self.hue = None;
        self.preview = Some((Control::Color, value));
    }

    pub fn paint(
        &self,
        p: &Popup,
        fonts: &[IDWriteTextFormat; 3],
        center: &IDWriteTextFormat,
        right_font: &IDWriteTextFormat,
        areas: &mut Vec<ClickArea>,
        hover: Option<PanelHit>,
        busy: bool,
        requested_power: Option<bool>,
        input: Option<&[u8]>,
        message: Option<&str>,
    ) -> Result<()> {
        let [primary, secondary, body] = fonts;
        let text = p.ink();
        let muted = p.muted();
        if self.login.is_some() {
            p.text("使用米家或小米账号扫描二维码", [L, 44., R, 69.], text, body);
            if let Some((_, image)) = &self.qr {
                let bounds = [72., 73., 256., 257.];
                p.tile(bounds, 6., [255; 4]);
                p.canvas.bitmap(image, p.rect([77., 78., 251., 252.]));
            } else {
                p.text("正在获取二维码…", [108., 140., R, 169.], muted, body);
            }
            let bounds = [123., 265., 205., 291.];
            button(p, bounds, hover == Some(PanelHit::Light(Hit::CancelLogin)));
            p.text("取消", [152., 265., 201., 291.], text, body);
            light_area(areas, bounds, Hit::CancelLogin);
            return Ok(());
        }
        if self.grouped() {
            self.cards.paint(p, fonts, right_font, areas, !busy);
            return Ok(());
        }
        let Some(snapshot) = &self.snapshot else {
            let bounds = [106., 55., 222., 88.];
            button(p, bounds, hover == Some(PanelHit::Light(Hit::Login)));
            p.text(
                if busy {
                    "正在读取…"
                } else {
                    "连接米家"
                },
                bounds,
                text,
                center,
            );
            if !busy {
                light_area(areas, bounds, Hit::Login);
            }
            return Ok(());
        };
        let list_back = self.can_return_to_list();
        if list_back {
            let top = if p.is_embedded() { 39. } else { 9. };
            let back = [L, top, L + 114., top + 28.];
            let tint = if p.light { [0, 0, 0, 13] } else { [255, 255, 255, 20] };
            p.tile(back, 8., tint);
            button(p, back, hover == Some(PanelHit::Light(Hit::AllLights)));
            let label = if self.cards.focused().is_some() { "←  返回灯具控制" } else { "←  返回灯具列表" };
            p.text(label, back, text, center);
            light_area(areas, back, Hit::AllLights);
        }
        let (name_y, status_y, switch_y) = if list_back && p.is_embedded() {
            (69., 91., 82.)
        } else {
            (54., 80., 75.)
        };
        p.text(
            snapshot.device.display_name(),
            [L, name_y, R - 46., name_y + 24.],
            text,
            primary,
        );
        let power = requested_power.or_else(|| self.summary().1);
        let status = if let Some(msg) = message {
            msg.to_string()
        } else if requested_power.is_some() {
            "正在切换…".into()
        } else if self.online {
            format!(
                "{} · {}",
                if snapshot.power() == Some(true) {
                    "已开启"
                } else {
                    "已关闭"
                },
                snapshot.connection_label()
            )
        } else if busy {
            "正在连接".into()
        } else {
            "灯具暂时离线".into()
        };
        p.tile(
            [L + 1., status_y + 7., L + 5., status_y + 11.],
            2.,
            if self.online && power == Some(true) {
                [165, 198, 170, 255]
            } else {
                [164, 163, 177, 180]
            },
        );
        p.text(&status, [L + 10., status_y, R - 45., status_y + 18.], muted, secondary);
        switch(p, R - 20., switch_y, power);
        if self.can_toggle() {
            light_area(areas, [R - 40., switch_y - 13., R, switch_y + 13.], Hit::Power);
        }
        if !self.online && !busy {
            let reconnect = [R - 104., status_y, R - 44., status_y + 19.];
            p.text("重新连接", reconnect, muted, body);
            light_area(areas, reconnect, Hit::Login);
        }
        let active = self.online && !busy;
        let tabs = [L, 110., R, 146.];
        let tab_gap = 3.0f32;
        let available_tabs = [
            (Tab::Color, "彩光"),
            (Tab::White, "白光"),
            (Tab::Scene, "场景"),
            (Tab::Recipes, "我的"),
        ]
        .into_iter()
        .filter(|(tab, _)| tab.available(snapshot));
        let count = available_tabs.clone().count().max(1) as f32;
        let tab_width = (R - L - 6. - tab_gap * (count - 1.)) / count;
        p.tile(
            tabs,
            9.,
            if p.light {
                [245, 246, 248, 255]
            } else {
                [22, 22, 26, 223]
            },
        );
        p.stroke(
            tabs,
            9.,
            if p.light {
                [74, 80, 94, 45]
            } else {
                [91, 91, 105, 91]
            },
        );
        for (index, (tab, label)) in available_tabs.enumerate() {
            let x = L + 3. + (tab_width + tab_gap) * index as f32;
            let bounds = [x, 113., x + tab_width, 143.];
            let action = Hit::Tab(tab);
            button(
                p,
                bounds,
                self.tab == tab || hover == Some(PanelHit::Light(action)),
            );
            p.text(
                label,
                bounds,
                if self.tab == tab { text } else { muted },
                center,
            );
            light_area(areas, bounds, action);
        }
        match self.tab {
            Tab::Color => {
                if snapshot.writable("color").is_some() {
                    let color = self.number("color").unwrap_or(0xffffff);
                    let (hue, saturation, value) = rgb_to_hsv(color);
                    let hue = self.hue.unwrap_or(hue);
                    let base = rgba(hsv_to_rgb(hue, 1., 1.));
                    gradient(p, COLOR_BOUNDS, &[(0., [255; 4]), (1., base)], false, 7.)?;
                    gradient(
                        p,
                        COLOR_BOUNDS,
                        &[(0., [0; 4]), (1., [0, 0, 0, 255])],
                        true,
                        7.,
                    )?;
                    let x = L + (R - L) * saturation;
                    let y = COLOR_BOUNDS[1] + (1. - value) * 126.;
                    p.tile([x - 5., y - 5., x + 5., y + 5.], 5., [255; 4]);
                    p.tile([x - 3., y - 3., x + 3., y + 3.], 3., rgba(color));
                    let hues = std::array::from_fn::<_, 7, _>(|i| {
                        (i as f32 / 6., rgba(hsv_to_rgb(i as f32 * 60., 0.66, 1.)))
                    });
                    gradient(p, [TRACK_LEFT, 302., TRACK_RIGHT, 309.], &hues, false, 3.5)?;
                    knob(p, 305.5, hue / 359.);
                    for (index, preset) in PALETTE.into_iter().enumerate() {
                        let x = L + 21. + (R - L - 42.) * index as f32 / 6.;
                        let action = Hit::Preset(preset);
                        let bounds = [x - 13.5, 323., x + 13.5, 350.];
                        button(p, bounds, hover == Some(PanelHit::Light(action)));
                        p.tile([x - 8.5, 328., x + 8.5, 345.], 8.5, rgba(preset));
                        if active {
                            light_area(areas, bounds, action);
                        }
                    }
                    p.text("HEX", [L + 1., 360., L + 34., 386.], muted, secondary);
                    let hex_bounds = [L + 30., 360., R, 386.];
                    p.tile(
                        hex_bounds,
                        6.,
                        if input.is_some() {
                            [112, 154, 214, 54]
                        } else {
                            [127, 127, 137, 30]
                        },
                    );
                    p.stroke(hex_bounds, 6., [127, 127, 137, 50]);
                    p.tile([L + 39., 368.5, L + 48., 377.5], 4.5, rgba(color));
                    let printable = input
                        .map(|bytes| String::from_utf8_lossy(bytes).to_string())
                        .unwrap_or_else(|| format!("#{color:06X}"));
                    p.text(&printable, [L + 58., 360., R - 10., 386.], text, body);
                    if active {
                        light_area(areas, COLOR_BOUNDS, Hit::Adjust(Control::Color));
                        light_area(
                            areas,
                            [L, 293., R, 319.],
                            Hit::Adjust(Control::Hue),
                        );
                        light_area(areas, hex_bounds, Hit::Hex);
                    }
                }
            }
            Tab::White => {
                if let Some(prop) = snapshot.writable("color-temperature") {
                    let value = self.number("color-temperature").unwrap_or(prop.minimum);
                    let card_bg = if p.light {
                        [0, 0, 0, 10]
                    } else {
                        [255, 255, 255, 13]
                    };
                    let selected_bg = if p.light {
                        [0, 0, 0, 24]
                    } else {
                        [255, 255, 255, 30]
                    };
                    p.text("色温", [L, 158., R, 180.], text, body);
                    p.text(
                        &format!("{value} K"),
                        [R - 52., 158., R, 180.],
                        muted,
                        secondary,
                    );
                    gradient(
                        p,
                        [TRACK_LEFT, 189., TRACK_RIGHT, 195.],
                        &[
                            (0., [255, 178, 88, 255]),
                            (0.5, [255, 240, 213, 255]),
                            (1., [196, 222, 255, 255]),
                        ],
                        false,
                        3.,
                    )?;
                    knob(p, 192., progress(value, prop.minimum, prop.maximum));
                    p.text("暖", [L, 200., L + 20., 216.], muted, secondary);
                    p.text("冷", [R - 15., 200., R, 216.], muted, secondary);
                    if active {
                        light_area(
                            areas,
                            [L, 180., R, 202.],
                            Hit::Adjust(Control::Temperature),
                        );
                    }
                    let presets = [
                        ("烛光", 2000u32, [255, 166, 78, 255]),
                        ("暖黄", 2700, [255, 201, 128, 255]),
                        ("柔和", 3300, [255, 224, 174, 255]),
                        ("自然", 4000, [255, 242, 219, 255]),
                        ("专注", 5000, [236, 244, 255, 255]),
                        ("冷白", 6500, [198, 224, 255, 255]),
                    ];
                    let col_w = (R - L - 12.) / 3.;
                    for (i, (label, temp, dot)) in presets
                        .into_iter()
                        .filter(|(_, temp, _)| (prop.minimum..=prop.maximum).contains(temp))
                        .enumerate()
                    {
                        let x = L + (col_w + 6.) * (i % 3) as f32;
                        let y = 226. + (i / 3) as f32 * 48.;
                        let bounds = [x, y, x + col_w, y + 42.];
                        let action = Hit::Temperature(temp);
                        let is_selected = value.abs_diff(temp) <= 200;
                        p.tile(bounds, 8., if is_selected { selected_bg } else { card_bg });
                        button(p, bounds, hover == Some(PanelHit::Light(action)));
                        p.tile([x + 10., y + 10., x + 18., y + 18.], 4., dot);
                        p.text(label, [x + 23., y + 4., bounds[2] - 4., y + 23.], text, body);
                        p.text(
                            &format!("{temp}K"),
                            [x + 10., y + 22., bounds[2] - 4., y + 38.],
                            muted,
                            secondary,
                        );
                        if active {
                            light_area(areas, bounds, action);
                        }
                    }
                    if snapshot.writable("sensor").is_some() {
                        let bounds = [L, 336., R, 378.];
                        p.text("入座感应", [L + 8., 336., R - 105., 378.], text, body);
                        let enabled = snapshot.seat_sensing();
                        if let Some(enabled) = enabled {
                            switch(p, R - 21., 357., Some(enabled));
                            if active {
                                light_area(areas, bounds, Hit::SeatSensing(!enabled));
                            }
                        } else {
                            p.text("暂未读到", [R - 64., 336., R, 378.], muted, secondary);
                        }
                    } else {
                        p.text("快捷亮度", [L, 326., R, 344.], muted, secondary);
                        let cur_bri = self.number("brightness").unwrap_or(0);
                        let b_w = (R - L - 18.) / 4.;
                        for (i, bri) in [20u32, 45, 75, 100].into_iter().enumerate() {
                            let x = L + (b_w + 6.) * i as f32;
                            let bounds = [x, 348., x + b_w, 378.];
                            let action = Hit::Brightness(bri);
                            let is_selected = cur_bri.abs_diff(bri) <= 4;
                            p.tile(bounds, 8., if is_selected { selected_bg } else { card_bg });
                            button(p, bounds, hover == Some(PanelHit::Light(action)));
                            p.text(&format!("{bri}%"), bounds, text, center);
                            if active && snapshot.writable("brightness").is_some() {
                                light_area(areas, bounds, action);
                            }
                        }
                    }
                }
            }
            Tab::Scene => {
                if let Some(prop) = snapshot.writable("mode") {
                    let card_bg = if p.light {
                        [0, 0, 0, 10]
                    } else {
                        [255, 255, 255, 13]
                    };
                    let selected_bg = if p.light {
                        [0, 0, 0, 24]
                    } else {
                        [255, 255, 255, 30]
                    };
                    let total = prop.choices.len();
                    let visible = 12usize;
                    let width = (R - L - 6.) / 2.;
                    for (i, scene) in prop
                        .choices
                        .iter()
                        .skip(self.offset)
                        .take(visible)
                        .enumerate()
                    {
                        let x = L + width * (i % 2) as f32;
                        let y = 158. + (i / 2) as f32 * 36.;
                        let bounds = [x, y, x + width - 4., y + 31.];
                        let action = Hit::Scene(scene.value);
                        let is_selected = snapshot.number("mode") == Some(scene.value);
                        p.tile(bounds, 8., if is_selected { selected_bg } else { card_bg });
                        button(p, bounds, hover == Some(PanelHit::Light(action)));
                        p.text(&scene.name, [x + 11., y, bounds[2], bounds[3]], text, body);
                        if active {
                            light_area(areas, bounds, action);
                        }
                    }
                    if total > visible {
                        let track_top = 160.;
                        let track_h = 208.;
                        let thumb_h = (track_h * visible as f32 / total as f32).max(24.);
                        let max_off = (total - visible).max(1) as f32;
                        let thumb_y =
                            track_top + (track_h - thumb_h) * (self.offset as f32 / max_off);
                        let shade = if p.light { 0 } else { 255 };
                        p.tile(
                            [R - 2.5, thumb_y, R + 0.5, thumb_y + thumb_h],
                            1.5,
                            [shade, shade, shade, 58],
                        );
                    }
                }
            }
            Tab::Recipes => {
                self.paint_recipes(p, fonts, center, areas, hover, active);
            }
        }
        if !(self.tab == Tab::Recipes && self.editor.is_some())
            && let Some(prop) = snapshot.writable("brightness")
        {
            let value = self.number("brightness").unwrap_or(prop.minimum);
            let y = self.brightness_y();
            p.text("亮度", [L, y, R, y + 20.], text, body);
            p.text(
                &format!("{value}%"),
                [R - 32., y, R, y + 20.],
                muted,
                secondary,
            );
            slider(
                p,
                TRACK_LEFT,
                TRACK_RIGHT,
                y + 36.,
                progress(value, prop.minimum, prop.maximum),
            );
            if active {
                light_area(
                    areas,
                    [L, y + 24., R, y + 48.],
                    Hit::Adjust(Control::Brightness),
                );
            }
        }
        Ok(())
    }

    fn paint_recipes(
        &self,
        p: &Popup,
        fonts: &[IDWriteTextFormat; 3],
        center: &IDWriteTextFormat,
        areas: &mut Vec<ClickArea>,
        hover: Option<PanelHit>,
        active: bool,
    ) {
        let Some(lamp) = &self.snapshot else { return };
        let [primary, small, body] = fonts;
        let text = p.ink();
        let muted = p.muted();
        let draw_button =
            |areas: &mut Vec<ClickArea>, rect: [f32; 4], label: &str, hit: Hit, enabled: bool| {
                button(p, rect, hover == Some(PanelHit::Light(hit)));
                p.text(label, rect, if enabled { text } else { muted }, center);
                if enabled {
                    light_area(areas, rect, hit);
                }
            };
        if let Some(editor) = &self.editor {
            let card_bg = if p.light {
                [0, 0, 0, 10]
            } else {
                [255, 255, 255, 14]
            };
            let active_bg = if p.light {
                [0, 0, 0, 26]
            } else {
                [255, 255, 255, 34]
            };
            let border_idle = if p.light {
                [0, 0, 0, 22]
            } else {
                [255, 255, 255, 24]
            };
            let border_focus = [74, 158, 255, 175];
            let pill_btn = |areas: &mut Vec<ClickArea>,
                            rect: [f32; 4],
                            label: &str,
                            hit: Hit,
                            selected: bool,
                            enabled: bool| {
                p.tile(rect, 7., if selected { active_bg } else { card_bg });
                if selected {
                    p.stroke(rect, 7., border_idle);
                }
                button(p, rect, enabled && hover == Some(PanelHit::Light(hit)));
                p.text(label, rect, if enabled { text } else { muted }, center);
                if enabled {
                    light_area(areas, rect, hit);
                }
            };
            let input_box = |areas: &mut Vec<ClickArea>,
                             id: usize,
                             rect: [f32; 4],
                             placeholder: &str| {
                let focused = editor.field == Some(id);
                p.tile(
                    rect,
                    7.,
                    if focused {
                        [74, 158, 255, 24]
                    } else {
                        card_bg
                    },
                );
                p.stroke(rect, 7., if focused { border_focus } else { border_idle });
                let val = String::from_utf16_lossy(&editor.values[id]);
                let empty = val.trim().is_empty();
                p.text(
                    if empty { placeholder } else { &val },
                    [rect[0] + 10., rect[1], rect[2] - 8., rect[3]],
                    if empty { muted } else { text },
                    body,
                );
                light_area(areas, rect, Hit::Field(id));
            };

            // Header + one-click capture from live lamp
            p.text(
                if editor.row.is_some() {
                    "编辑灯光预设"
                } else {
                    "新建灯光预设"
                },
                [L, 154., R - 96., 180.],
                text,
                primary,
            );
            pill_btn(
                areas,
                [R - 92., 154., R, 180.],
                "采自当前灯",
                Hit::CaptureCurrent,
                false,
                active,
            );

            // Preset name
            p.text("预设名称", [L, 183., R, 196.], muted, small);
            input_box(areas, 0, [L, 198., R, 222.], "输入名称，如：深夜专注");

            // 6 lighting effects in a uniform 3x2 grid (height = 24, gap = 6)
            let effects = ["静态", "呼吸", "渐变", "循环", "烛火", "雷雨"];
            let eff_w = (R - L - 12.) / 3.;
            for (i, name) in effects.into_iter().enumerate() {
                if i >= 2 && !Tab::Color.available(lamp) {
                    continue;
                }
                let ex = L + (eff_w + 6.) * (i % 3) as f32;
                let ey = 230. + (i / 3) as f32 * 28.;
                pill_btn(
                    areas,
                    [ex, ey, ex + eff_w, ey + 24.],
                    name,
                    Hit::Effect(i as u8),
                    editor.recipe.effect == i as u8,
                    true,
                );
            }

            // Color / White mode toggle (uniform 62x24 pills) + live color preview dots flush right
            for (i, name) in ["彩光", "白光"].into_iter().enumerate() {
                if !Tab::Color.available(lamp) || !Tab::White.available(lamp) {
                    break;
                }
                let mx = L + i as f32 * 68.;
                let white = i != 0;
                pill_btn(
                    areas,
                    [mx, 290., mx + 62., 314.],
                    name,
                    Hit::White(white),
                    editor.recipe.white == white,
                    !white || editor.recipe.effect < 2,
                );
            }
            if !editor.recipe.white {
                let hex_str = String::from_utf16_lossy(&editor.values[1]);
                let preview_colors: Vec<u32> = hex_str
                    .split([',', '，'])
                    .filter_map(|s| u32::from_str_radix(s.trim().trim_start_matches('#'), 16).ok())
                    .take(5)
                    .collect();
                for (i, hex) in preview_colors.into_iter().enumerate() {
                    let cx = R - 6. - i as f32 * 16.;
                    p.tile([cx - 6., 296., cx + 6., 308.], 6., rgba(hex));
                }
            }

            // Visual quick-pick palette aligned flush to [L, R]
            if editor.recipe.white {
                let temperatures = [2200u32, 2700, 4000, 6500].into_iter().filter(|temp| {
                    lamp.writable("color-temperature")
                        .is_some_and(|p| (p.minimum..=p.maximum).contains(temp))
                });
                let count = temperatures.clone().count().max(1) as f32;
                let tw = (R - L - 6. * (count - 1.)) / count;
                let cur_t: u32 = String::from_utf16_lossy(&editor.values[2])
                    .trim()
                    .parse()
                    .unwrap_or(0);
                for (i, temp) in temperatures.enumerate() {
                    let tx = L + (tw + 6.) * i as f32;
                    pill_btn(
                        areas,
                        [tx, 320., tx + tw, 344.],
                        &format!("{temp}K"),
                        Hit::PickEditorTemp(temp),
                        cur_t.abs_diff(temp) <= 150,
                        true,
                    );
                }
                input_box(areas, 2, [L, 350., R, 374.], "色温（K），如 2700");
            } else {
                const QUICK_COLORS: [u32; 8] = [
                    0xFF726F, 0xFFB566, 0xFFE8A3, 0x9CE4BB, 0x7BA5FF, 0xB196EE, 0xF2A3D6, 0xFFFFFF,
                ];
                let dot_r = 7.5f32;
                let step = (R - L - dot_r * 2.) / 7.;
                for (i, col) in QUICK_COLORS.into_iter().enumerate() {
                    let cx = L + dot_r + step * i as f32;
                    let cy = 332.;
                    let hit = Hit::PickEditorColor(col);
                    let bounds = [cx - 11., cy - 11., cx + 11., cy + 11.];
                    button(p, bounds, hover == Some(PanelHit::Light(hit)));
                    p.tile(
                        [cx - dot_r, cy - dot_r, cx + dot_r, cy + dot_r],
                        dot_r,
                        rgba(col),
                    );
                    light_area(areas, bounds, hit);
                }
                input_box(
                    areas,
                    1,
                    [L, 350., R, 374.],
                    if matches!(editor.recipe.effect, 2 | 3) {
                        "点上方圆点追加多色，或输入 HEX"
                    } else {
                        "点上方圆点选色，或输入 #FFB566"
                    },
                );
            }

            // Parameter row: Brightness | Period (if dynamic) | Min brightness (if breathing)
            let show_period = editor.recipe.effect != 0;
            let show_min = editor.recipe.effect == 1;
            let cols = 1 + usize::from(show_period) + usize::from(show_min);
            let fw = (R - L - (cols - 1) as f32 * 8.) / cols as f32;
            let mut slot = 0usize;
            for (id, label, show) in [
                (3, "亮度 (%)", true),
                (4, "周期 (秒)", show_period),
                (5, "最低亮 (%)", show_min),
            ] {
                if !show {
                    continue;
                }
                let fx = L + (fw + 8.) * slot as f32;
                p.text(label, [fx, 379., fx + fw, 391.], muted, small);
                input_box(areas, id, [fx, 393., fx + fw, 416.], "");
                slot += 1;
            }

            // Bottom action bar: uniform 72x28 centered buttons (返回 | 试用 | 保存)
            let btn_w = 72.0f32;
            let btn_y1 = 423.0f32;
            let btn_y2 = 450.0f32;
            pill_btn(
                areas,
                [L, btn_y1, L + btn_w, btn_y2],
                "返回",
                Hit::CloseEditor,
                false,
                true,
            );
            pill_btn(
                areas,
                [R - btn_w * 2. - 8., btn_y1, R - btn_w - 8., btn_y2],
                "试用",
                Hit::TryRecipe,
                false,
                active,
            );
            let save_rect = [R - btn_w, btn_y1, R, btn_y2];
            let save_hover = hover == Some(PanelHit::Light(Hit::SaveRecipe));
            p.tile(
                save_rect,
                8.,
                if save_hover {
                    [16, 185, 129, 235]
                } else {
                    [16, 185, 129, 195]
                },
            );
            p.text("保存", save_rect, [255, 255, 255, 255], center);
            light_area(areas, save_rect, Hit::SaveRecipe);
        } else if let Some(store) = &self.recipes {
            let entries = store
                .entries()
                .iter()
                .enumerate()
                .filter(|(_, r)| r.supported_by(lamp));
            let total = entries.clone().count();
            p.text("我的灯光", [L, 155., L + 64., 181.], muted, small);
            draw_button(
                areas,
                [R - 47., 155., R, 181.],
                "新建",
                Hit::NewRecipe,
                true,
            );
            let mut action_right = R - 53.;
            let active_recipe = recipes::active(&lamp.device.id);
            if active_recipe.is_some() {
                draw_button(
                    areas,
                    [action_right - 72., 155., action_right, 181.],
                    "停止灯效",
                    Hit::StopRecipe,
                    true,
                );
                action_right -= 78.;
            }
            if store.can_undo() {
                draw_button(
                    areas,
                    [action_right - 72., 155., action_right, 181.],
                    "撤销移除",
                    Hit::UndoRecipe,
                    true,
                );
            }
            let visible = 8usize;
            let card_bg = if p.light {
                [0, 0, 0, 10]
            } else {
                [255, 255, 255, 13]
            };
            let selected_bg = if p.light {
                [0, 0, 0, 24]
            } else {
                [255, 255, 255, 30]
            };
            for (visible_index, (index, recipe)) in
                entries.skip(self.offset).take(visible).enumerate()
            {
                let width = (R - L - 6.) / 2.;
                let x = L + width * (visible_index % 2) as f32;
                let y = 188. + (visible_index / 2) as f32 * 48.;
                let rect = [x, y, x + width - 4., y + 43.];
                let action = Hit::RunRecipe(index);
                let is_running = active_recipe.as_deref() == Some(recipe.name.as_str());
                p.tile(rect, 8., if is_running { selected_bg } else { card_bg });
                button(p, rect, hover == Some(PanelHit::Light(action)));
                let dot_color = if recipe.white {
                    if recipe.temperature <= 2800 {
                        [255, 198, 122, 255]
                    } else if recipe.temperature <= 4200 {
                        [255, 240, 212, 255]
                    } else {
                        [204, 228, 255, 255]
                    }
                } else {
                    recipe
                        .colors
                        .first()
                        .and_then(|hex| u32::from_str_radix(hex.trim().trim_start_matches('#'), 16).ok())
                        .map_or([255, 181, 102, 255], rgba)
                };
                p.tile([x + 9., y + 8., x + 16., y + 15.], 3.5, dot_color);
                let custom = recipes::Store::custom(index);
                let right = if custom { rect[2] - 20. } else { rect[2] };
                p.text(&recipe.name, [x + 21., y + 2., right, y + 21.], text, body);
                p.text(
                    &recipe.summary(),
                    [x + 9., y + 21., right, y + 40.],
                    muted,
                    small,
                );
                if active {
                    light_area(areas, [x, y, right, rect[3]], action);
                }
                if custom {
                    draw_button(
                        areas,
                        [right - 2., y + 1., rect[2], y + 21.],
                        "⋯",
                        Hit::EditRecipe(index),
                        true,
                    );
                    draw_button(
                        areas,
                        [right - 2., y + 21., rect[2], rect[3]],
                        "×",
                        Hit::RemoveRecipe(index),
                        true,
                    );
                }
            }
            if total > visible {
                let track_top = 188.;
                let track_h = 178.;
                let thumb_h = (track_h * visible as f32 / total as f32).max(24.);
                let max_off = (total - visible).max(1) as f32;
                let thumb_y = track_top + (track_h - thumb_h) * (self.offset as f32 / max_off);
                let shade = if p.light { 0 } else { 255 };
                p.tile([R - 2.5, thumb_y, R + 0.5, thumb_y + thumb_h], 1.5, [shade, shade, shade, 58]);
            }
        }
    }
}

fn light_area(areas: &mut Vec<ClickArea>, bounds: [f32; 4], hit: Hit) {
    area(areas, bounds, PanelHit::Light(hit));
}

#[cfg(test)]
#[test]
fn switching_to_white_only_lamp_drops_rgb_controls_and_previews() {
    use serde_json::json;
    let lamp = |id: &str, rgb: bool| {
        let mut lamp: Snapshot = serde_json::from_value(json!({
            "Device": {"Id":id,"Name":id,"Model":id,"SpecType":id,"Online":true},
            "Properties":{}, "Values":{"brightness":65,"color-temperature":4000}
        }))
        .unwrap();
        for name in ["brightness", "color-temperature", "color"] {
            if name == "color" && !rgb {
                continue;
            }
            lamp.properties.insert(
                name.into(),
                serde_json::from_value(json!({
                    "Name":name,"Service":2,"Id":2,"Readable":true,"Writable":true,
                    "Minimum":1,"Maximum":65535,"Step":1,"Choices":[]
                }))
                .unwrap(),
            );
        }
        lamp
    };
    let mut state = State::new(false);
    state.complete(Ok(lamp("bed", true)));
    assert!(state.tab == Tab::Color);
    state.preview_preset(0xff0011);
    state.complete(Ok(lamp("desk", false)));
    assert!(state.tab == Tab::White && state.preview.is_none());
    let desk = state.snapshot.as_ref().unwrap();
    assert!(!Tab::Color.available(desk));
    assert!(!recipes::Recipe::default().supported_by(desk));
    assert!(
        recipes::Recipe {
            white: true,
            ..Default::default()
        }
        .supported_by(desk)
    );
    state.complete(Ok(lamp("bed", true)));
    assert!(state.tab == Tab::Color);
}

fn gradient(
    p: &Popup,
    bounds: [f32; 4],
    stops: &[(f32, [u8; 4])],
    vertical: bool,
    radius: f32,
) -> Result<()> {
    let start = p.point([bounds[0], bounds[1]]);
    let end = if vertical {
        p.point([bounds[0], bounds[3]])
    } else {
        [p.pixel(bounds[2]), start[1]]
    };
    let brush = p.canvas.gradient_between(start, end, stops)?;
    p.canvas
        .fill_gradient(p.rect(bounds), p.pixel(radius), &brush);
    Ok(())
}

fn progress(value: u32, min: u32, max: u32) -> f32 {
    value.saturating_sub(min) as f32 / max.saturating_sub(min).max(1) as f32
}

fn knob(p: &Popup, y: f32, progress: f32) {
    let x = TRACK_LEFT + (TRACK_RIGHT - TRACK_LEFT) * progress.clamp(0., 1.);
    p.tile([x - 6.5, y - 5.5, x + 6.5, y + 7.5], 6.5, [0, 0, 0, 52]);
    p.tile([x - 6.5, y - 6.5, x + 6.5, y + 6.5], 6.5, [255, 255, 255, 255]);
}

fn rgba(rgb: u32) -> [u8; 4] {
    [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255]
}

fn hsv_to_rgb(hue: f32, saturation: f32, value: f32) -> u32 {
    let c = value * saturation;
    let h = hue.rem_euclid(360.) / 60.;
    let x = c * (1. - (h % 2. - 1.).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.),
        1 => (x, c, 0.),
        2 => (0., c, x),
        3 => (0., x, c),
        4 => (x, 0., c),
        _ => (c, 0., x),
    };
    let byte = |component: f32| ((component + value - c) * 255.).round() as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

fn rgb_to_hsv(rgb: u32) -> (f32, f32, f32) {
    let [r, g, b, _] = rgba(rgb).map(|byte| f32::from(byte) / 255.);
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    let hue = if delta == 0. {
        0.
    } else if max == r {
        (g - b) / delta
    } else if max == g {
        (b - r) / delta + 2.
    } else {
        (r - g) / delta + 4.
    };
    (
        (hue * 60.).rem_euclid(360.),
        if max == 0. { 0. } else { delta / max },
        max,
    )
}
