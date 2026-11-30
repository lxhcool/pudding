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
    Tab(Tab),
    Adjust(Control),
    Preset(u32),
    Temperature(u32),
    Scene(u32),
    Hex,
    Refresh,
    Picker,
    Select(usize),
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
    SaveRecipe,
    TryRecipe,
    CloseEditor,
}

pub struct State {
    pub client: Option<Arc<Mutex<Client>>>,
    pub snapshot: Option<Snapshot>,
    pub devices: Vec<Device>,
    pub picker: bool,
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
    pub fn new(store: &recipes::Store, row: Option<usize>) -> Self {
        let recipe = row
            .and_then(|row| store.entries().get(row))
            .cloned()
            .unwrap_or_default();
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
    pub fn new() -> Self {
        let directory = lighting::directory();
        let saved = directory.as_deref().and_then(lighting::cached);
        let (snapshot, devices) = saved
            .map(|saved| (Some(saved.snapshot), saved.devices))
            .unwrap_or_default();
        let client = lighting::shared_client();
        let tab = if snapshot
            .as_ref()
            .and_then(|s| s.number("current-color-mode"))
            == Some(2)
        {
            Tab::White
        } else {
            Tab::Color
        };
        Self {
            client,
            snapshot,
            devices,
            picker: false,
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
                self.online = true;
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
            if let Some(mode) = mode {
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
        let Some(snapshot) = &self.snapshot else {
            return ("连接米家灯具".into(), None);
        };
        if !self.online {
            let status = if self.updated.is_none() {
                "正在读取…"
            } else {
                "灯具暂时离线"
            };
            return (status.into(), snapshot.power());
        }
        let power = snapshot.power();
        let text = match power {
            Some(true) => snapshot
                .number("brightness")
                .map(|value| format!("{value}% · {}", snapshot.device.name))
                .unwrap_or_else(|| "已开启".into()),
            Some(false) => "已关闭".into(),
            None => "灯具暂时离线".into(),
        };
        (text, power)
    }

    pub fn height(&self) -> f32 {
        if self.login.is_some() {
            return 306.;
        }
        if self.picker {
            return 92. + self.devices.len().min(6) as f32 * 34.;
        }
        if self.snapshot.is_none() {
            return 169.;
        }
        self.brightness_y() + 89.
    }

    fn choice_count(&self) -> usize {
        self.snapshot
            .as_ref()
            .and_then(|s| s.writable("mode"))
            .map_or(0, |p| p.choices.len())
    }

    pub fn scroll(&mut self, clicks: i32) -> bool {
        if self.picker {
            let next = (self.offset as i32 - clicks)
                .clamp(0, self.devices.len().saturating_sub(6) as i32)
                as usize;
            let changed = next != self.offset;
            self.offset = next;
            return changed;
        }
        if self.tab == Tab::Recipes && self.editor.is_none() {
            let count = self
                .recipes
                .as_ref()
                .map_or(0, |store| store.entries().len());
            let next =
                (self.offset as i32 - clicks * 2).clamp(0, count.saturating_sub(6) as i32) as usize;
            let changed = next != self.offset;
            self.offset = next;
            return changed;
        }
        if self.tab != Tab::Scene {
            return false;
        }
        let next = (self.offset as i32 - clicks * 2)
            .clamp(0, self.choice_count().saturating_sub(10) as i32) as usize;
        let changed = next != self.offset;
        self.offset = next;
        changed
    }

    fn brightness_y(&self) -> f32 {
        match self.tab {
            Tab::Color => 400.,
            Tab::White => 266.,
            Tab::Scene => 163. + self.choice_count().min(10).div_ceil(2) as f32 * 32.,
            Tab::Recipes if self.editor.is_some() => 453.,
            Tab::Recipes => 379.,
        }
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
        areas: &mut Vec<ClickArea>,
        hover: Option<PanelHit>,
        busy: bool,
        requested_power: Option<bool>,
        input: Option<&[u8]>,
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
        if self.picker {
            p.text("选择灯具", [L, 42., R, 64.], text, primary);
            p.text("完成", [R - 31., 42., R, 64.], muted, body);
            light_area(areas, [R - 45., 40., R, 66.], Hit::Picker);
            for (index, device) in self.devices.iter().enumerate().skip(self.offset).take(6) {
                let y = 67. + (index - self.offset) as f32 * 34.;
                let bounds = [L, y, R, y + 31.];
                let action = Hit::Select(index);
                let selected = self
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.device.id == device.id);
                button(
                    p,
                    bounds,
                    selected || hover == Some(PanelHit::Light(action)),
                );
                p.text(&device.name, [L + 9., y, R - 12., bounds[3]], text, body);
                if !busy && !selected {
                    light_area(areas, bounds, action);
                }
            }
            return Ok(());
        }
        let Some(snapshot) = &self.snapshot else {
            p.text("把灯光放在手边", [L, 52., R, 80.], text, primary);
            p.text("连接米家，调出喜欢的颜色。", [L, 82., R, 110.], muted, body);
            let bounds = [106., 110., 222., 143.];
            button(p, bounds, hover == Some(PanelHit::Light(Hit::Login)));
            p.text(
                if busy {
                    "正在读取…"
                } else {
                    "连接米家"
                },
                [137., 110., 218., 143.],
                text,
                body,
            );
            if !busy {
                light_area(areas, bounds, Hit::Login);
            }
            return Ok(());
        };
        let name = &snapshot.device.name;
        let estimate = name
            .chars()
            .map(|ch| if ch.is_ascii() { 7. } else { 13. })
            .sum::<f32>();
        let name_left = (143. - estimate / 2.).max(L);
        p.text(name, [name_left, 54., R - 55., 80.], text, primary);
        if self.devices.len() > 1 {
            p.text("⌄", [R - 72., 54., R - 55., 80.], muted, body);
            light_area(areas, [L, 50., R - 50., 81.], Hit::Picker);
        }
        let power = requested_power.or_else(|| self.summary().1);
        let status = if requested_power.is_some() {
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
            [L + 1., 87., L + 5., 91.],
            2.,
            if self.online && power == Some(true) {
                [165, 198, 170, 255]
            } else {
                [164, 163, 177, 180]
            },
        );
        p.text(&status, [L + 10., 80., R - 45., 98.], muted, secondary);
        switch(p, R - 20., 75., power);
        if self.can_toggle() {
            light_area(areas, [R - 40., 62., R, 88.], Hit::Power);
        }
        if !self.online && !busy {
            p.text("重新连接", [R - 94., 82., R - 24., 107.], muted, body);
            light_area(areas, [R - 98., 82., R - 24., 107.], Hit::Login);
        }
        let active = self.online && !busy;
        let tab_width = (R - L - 8.) / 4.;
        let tabs = [L, 110., R, 146.];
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
        for (index, (tab, label)) in [
            (Tab::Color, "彩光"),
            (Tab::White, "白光"),
            (Tab::Scene, "场景"),
            (Tab::Recipes, "我的"),
        ]
        .into_iter()
        .enumerate()
        {
            let x = L + 4. + tab_width * index as f32;
            let bounds = [x, 113., x + tab_width - 2., 142.];
            let action = Hit::Tab(tab);
            button(
                p,
                bounds,
                self.tab == tab || hover == Some(PanelHit::Light(action)),
            );
            p.text(
                label,
                [x + 22., 113., bounds[2], 142.],
                if self.tab == tab { text } else { muted },
                body,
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
                            [TRACK_LEFT, 293., TRACK_RIGHT, 319.],
                            Hit::Adjust(Control::Hue),
                        );
                        light_area(areas, hex_bounds, Hit::Hex);
                    }
                }
            }
            Tab::White => {
                if let Some(prop) = snapshot.writable("color-temperature") {
                    let value = self.number("color-temperature").unwrap_or(prop.minimum);
                    p.text("色温", [L, 157., R, 180.], text, body);
                    p.text(
                        &format!("{value} K"),
                        [R - 52., 157., R, 180.],
                        muted,
                        secondary,
                    );
                    gradient(
                        p,
                        [TRACK_LEFT, 188., TRACK_RIGHT, 194.],
                        &[
                            (0., [255, 178, 88, 255]),
                            (0.5, [255, 240, 213, 255]),
                            (1., [196, 222, 255, 255]),
                        ],
                        false,
                        3.,
                    )?;
                    knob(p, 191., progress(value, prop.minimum, prop.maximum));
                    p.text("暖", [L, 198., L + 20., 216.], muted, secondary);
                    p.text("冷", [R - 15., 198., R, 216.], muted, secondary);
                    if active {
                        light_area(
                            areas,
                            [TRACK_LEFT, 179., TRACK_RIGHT, 200.],
                            Hit::Adjust(Control::Temperature),
                        );
                    }
                    let width = (R - L) / 3.;
                    for (i, (label, value)) in [("暖光", 2700), ("自然", 4000), ("冷白", 6500)]
                        .into_iter()
                        .enumerate()
                    {
                        let x = L + width * i as f32;
                        let bounds = [x, 220., x + width - 3., 248.];
                        let action = Hit::Temperature(value);
                        button(p, bounds, hover == Some(PanelHit::Light(action)));
                        p.text(label, [x + 22., 220., bounds[2], 248.], text, body);
                        if active && (prop.minimum..=prop.maximum).contains(&value) {
                            light_area(areas, bounds, action);
                        }
                    }
                }
            }
            Tab::Scene => {
                if let Some(prop) = snapshot.writable("mode") {
                    for (i, scene) in prop.choices.iter().skip(self.offset).take(10).enumerate() {
                        let width = (R - L) / 2.;
                        let x = L + width * (i % 2) as f32;
                        let y = 158. + (i / 2) as f32 * 32.;
                        let bounds = [x, y, x + width - 4., y + 28.];
                        let action = Hit::Scene(scene.value);
                        button(
                            p,
                            bounds,
                            hover == Some(PanelHit::Light(action))
                                || snapshot.number("mode") == Some(scene.value),
                        );
                        p.text(&scene.name, [x + 10., y, bounds[2], bounds[3]], text, body);
                        if active {
                            light_area(areas, bounds, action);
                        }
                    }
                }
            }
            Tab::Recipes => {
                self.paint_recipes(p, fonts, areas, hover, active);
            }
        }
        if let Some(prop) = snapshot.writable("brightness") {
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
                    [TRACK_LEFT, y + 24., TRACK_RIGHT, y + 48.],
                    Hit::Adjust(Control::Brightness),
                );
            }
        }
        if self.online && !busy {
            p.text(
                "已连接 · 实时同步",
                [L, p.height - 32., R, p.height - 13.],
                muted,
                secondary,
            );
        }
        Ok(())
    }

    fn paint_recipes(
        &self,
        p: &Popup,
        fonts: &[IDWriteTextFormat; 3],
        areas: &mut Vec<ClickArea>,
        hover: Option<PanelHit>,
        active: bool,
    ) {
        let [primary, small, body] = fonts;
        let text = p.ink();
        let muted = p.muted();
        let draw_button =
            |areas: &mut Vec<ClickArea>, rect: [f32; 4], label: &str, hit: Hit, enabled: bool| {
                button(p, rect, hover == Some(PanelHit::Light(hit)));
                p.text(
                    label,
                    [rect[0] + 7., rect[1], rect[2], rect[3]],
                    if enabled { text } else { muted },
                    body,
                );
                if enabled {
                    light_area(areas, rect, hit);
                }
            };
        if let Some(editor) = &self.editor {
            p.text(
                if editor.row.is_some() {
                    "编辑灯光预设"
                } else {
                    "新建灯光预设"
                },
                [L, 117., R, 140.],
                text,
                primary,
            );
            for (i, name) in ["静态", "呼吸", "渐变", "循环"].into_iter().enumerate() {
                let x = L + i as f32 * 61.;
                let rect = [x, 181., x + 58., 203.];
                if editor.recipe.effect == i as u8 {
                    p.tile(rect, 6., p.hover());
                }
                draw_button(areas, rect, name, Hit::Effect(i as u8), true);
            }
            for (i, name) in ["彩光", "白光"].into_iter().enumerate() {
                let x = L + i as f32 * 67.;
                let white = i != 0;
                let rect = [x, 208., x + 64., 230.];
                if editor.recipe.white == white {
                    p.tile(rect, 6., p.hover());
                }
                draw_button(
                    areas,
                    rect,
                    name,
                    Hit::White(white),
                    !white || editor.recipe.effect < 2,
                );
            }
            let fields = [
                (0, "预设名称", [L, 141., R, 176.]),
                (
                    if editor.recipe.white { 2 } else { 1 },
                    if editor.recipe.white {
                        "色温（K）"
                    } else {
                        "颜色（HEX，用逗号分隔）"
                    },
                    [L, 234., R, 269.],
                ),
                (3, "亮度（%）", [L, 276., 151., 311.]),
                (4, "一轮时长（秒）", [168., 276., R, 311.]),
                (5, "呼吸最低亮度（%）", [L, 317., 151., 352.]),
            ];
            for (id, name, rect) in fields {
                if id == 4 && editor.recipe.effect == 0 || id == 5 && editor.recipe.effect != 1 {
                    continue;
                }
                p.text(
                    name,
                    [rect[0], rect[1], rect[2], rect[1] + 14.],
                    muted,
                    small,
                );
                let field = [rect[0], rect[1] + 15., rect[2], rect[3]];
                p.tile(
                    field,
                    5.,
                    if editor.field == Some(id) {
                        [112, 154, 214, 54]
                    } else {
                        [127, 127, 137, 30]
                    },
                );
                p.text(
                    &String::from_utf16_lossy(&editor.values[id]),
                    [field[0] + 6., field[1], field[2] - 4., field[3]],
                    text,
                    body,
                );
                light_area(areas, field, Hit::Field(id));
            }
            draw_button(
                areas,
                [L, 370., L + 67., 399.],
                "返回",
                Hit::CloseEditor,
                true,
            );
            draw_button(
                areas,
                [R - 117., 370., R - 60., 399.],
                "试用",
                Hit::TryRecipe,
                active,
            );
            draw_button(
                areas,
                [R - 54., 370., R, 399.],
                "保存",
                Hit::SaveRecipe,
                true,
            );
        } else if let Some(store) = &self.recipes {
            p.text("我的灯光", [L, 120., R, 150.], muted, small);
            draw_button(
                areas,
                [R - 47., 122., R, 149.],
                "新建",
                Hit::NewRecipe,
                true,
            );
            for (index, recipe) in store.entries().iter().enumerate().skip(self.offset).take(6) {
                let visible_index = index - self.offset;
                let width = (R - L) / 2.;
                let x = L + width * (visible_index % 2) as f32;
                let y = 153. + (visible_index / 2) as f32 * 48.;
                let rect = [x, y, x + width - 4., y + 45.];
                let action = Hit::RunRecipe(index);
                button(p, rect, hover == Some(PanelHit::Light(action)));
                let custom = recipes::Store::custom(index);
                let right = if custom { rect[2] - 20. } else { rect[2] };
                p.text(&recipe.name, [x + 7., y + 1., right, y + 21.], text, body);
                p.text(
                    &recipe.summary(),
                    [x + 7., y + 20., right, y + 40.],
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
            if store.can_undo() {
                draw_button(
                    areas,
                    [L, 305., L + 82., 333.],
                    "撤销移除",
                    Hit::UndoRecipe,
                    true,
                );
            }
            if recipes::active().is_some() {
                draw_button(
                    areas,
                    [R - 82., 305., R, 333.],
                    "停止灯效",
                    Hit::StopRecipe,
                    true,
                );
            }
        }
    }
}

fn light_area(areas: &mut Vec<ClickArea>, bounds: [f32; 4], hit: Hit) {
    area(areas, bounds, PanelHit::Light(hit));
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
    p.tile([x - 5., y - 5., x + 5., y + 5.], 5., [246, 247, 249, 255]);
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
