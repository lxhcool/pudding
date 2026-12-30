use super::lighting_page::Hit;
use super::{ClickArea, Hit as PanelHit, area, card, slider, switch};
use crate::{
    lighting::{
        Device, Snapshot,
        controls::{Change, Lamp},
    },
    popup::Popup,
};
use std::sync::Arc;
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;

const CARD_HEIGHT: f32 = 212.;
const GAP: f32 = 10.;
const TOP: f32 = 47.;
const TWO_COLUMN_WIDTH: f32 = 510.;
const COLORS: [u32; 7] = [
    0xff726f, 0xffb566, 0xffe8a3, 0xa0e9ba, 0x7cb9ff, 0xbaa1ff, 0xf2a3d6,
];

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Power,
    Brightness,
    Temperature,
    Color(u32),
    Seat,
    Details,
}

impl Action {
    fn property(self) -> &'static str {
        match self {
            Self::Brightness => "brightness",
            Self::Temperature => "color-temperature",
            Self::Power => "on",
            Self::Seat => "sensor",
            Self::Color(_) => "color",
            Self::Details => "",
        }
    }
}

#[derive(Default)]
pub struct Cards {
    rows: Vec<(Arc<Lamp>, u64)>,
    offset: usize,
    focused: Option<usize>,
}

impl Cards {
    pub fn focus(&mut self, key: Option<usize>) {
        self.focused = key;
        self.offset = 0;
    }

    pub fn focused(&self) -> Option<usize> {
        self.focused
    }

    fn visible_rows(&self) -> impl Iterator<Item = &(Arc<Lamp>, u64)> {
        self.rows
            .iter()
            .filter(|(lamp, _)| self.focused.is_none_or(|key| key == lamp.key))
    }

    pub fn sync(&mut self, devices: &[Device], selected: Option<&Snapshot>) {
        self.rows = devices
            .iter()
            .map(|d| (Lamp::get(d, selected), 0))
            .collect();
        if self.focused.is_some_and(|key| self.lamp(key).is_none()) {
            self.focused = None;
        }
        self.offset = 0;
    }

    pub fn poll(&mut self, force: bool) -> bool {
        let mut changed = false;
        for (lamp, seen) in &mut self.rows {
            if self.focused.is_some_and(|key| key != lamp.key) {
                continue;
            }
            let revision = lamp.refresh(force);
            changed |= *seen != revision;
            *seen = revision;
        }
        changed
    }

    fn columns(width: f32) -> usize {
        if width >= TWO_COLUMN_WIDTH { 2 } else { 1 }
    }

    pub fn desktop_size(&self, available: [f32; 2]) -> (f32, f32) {
        let [width, height] = available;
        if width < TWO_COLUMN_WIDTH {
            return (width.max(super::WIDTH), 1.);
        }
        let zoom = (width / TWO_COLUMN_WIDTH)
            .min(height / (self.height(width) - 38.))
            .clamp(1., 1.16);
        ((width / zoom).max(TWO_COLUMN_WIDTH), zoom)
    }

    pub fn height(&self, width: f32) -> f32 {
        let rows = self
            .visible_rows()
            .count()
            .div_ceil(Self::columns(width))
            .min(2);
        TOP + rows as f32 * (CARD_HEIGHT + GAP) + 3.
    }

    pub fn scroll(&mut self, steps: i32, width: f32) -> bool {
        let max = self
            .visible_rows()
            .count()
            .div_ceil(Self::columns(width))
            .saturating_sub(2);
        let next = self
            .offset
            .saturating_add_signed(-(steps as isize))
            .min(max);
        let changed = self.offset != next;
        self.offset = next;
        changed
    }

    fn bounds(&self, index: usize, p: &Popup) -> [f32; 4] {
        let width = p.width;
        let inset = if p.is_embedded() { 0.5 } else { 8. };
        let columns = Self::columns(width);
        let w = (width - 2. * inset - GAP * (columns - 1) as f32) / columns as f32;
        let x = inset + (index % columns) as f32 * (w + GAP);
        let y = TOP + (index / columns - self.offset) as f32 * (CARD_HEIGHT + GAP);
        [x, y, x + w, y + CARD_HEIGHT]
    }

    pub fn lamp(&self, key: usize) -> Option<&Arc<Lamp>> {
        self.visible_rows()
            .find(|(lamp, _)| lamp.key == key)
            .map(|(lamp, _)| lamp)
    }

    pub fn by_device(&self, id: &str) -> Option<Arc<Lamp>> {
        self.rows
            .iter()
            .find(|(lamp, _)| lamp.device.id == id)
            .map(|(lamp, _)| lamp.clone())
    }

    pub fn toggle(&self, key: usize, action: Action) {
        let Some(lamp) = self.lamp(key) else { return };
        let Some(s) = lamp.view().snapshot else {
            return;
        };
        let change = match action {
            Action::Power => s.power().map(|v| Change::Power(!v)),
            Action::Seat => s.seat_sensing().map(|v| Change::Seat(!v)),
            Action::Color(v) => Some(Change::Color(v)),
            _ => None,
        };
        if let Some(change) = change {
            lamp.change(change);
        }
    }

    pub fn adjust_brightness_ratio(&self, key: usize, ratio: f32) {
        let Some((lamp, _)) = self.rows.iter().find(|(lamp, _)| lamp.key == key) else {
            return;
        };
        let Some(s) = lamp.view().snapshot else {
            return;
        };
        let Some(prop) = s.writable("brightness") else {
            return;
        };
        let span = prop.maximum.saturating_sub(prop.minimum);
        let step = prop.step.max(1);
        let value = prop.minimum
            + ((ratio.clamp(0., 1.) * span as f32 / step as f32).round() as u32 * step).min(span);
        if s.power() == Some(false) && value > 0 {
            lamp.change(Change::Power(true));
        }
        lamp.change(Change::Brightness(value));
    }

    pub fn nudge_brightness(&self, key: usize, delta_percent: f32) {
        let Some((lamp, _)) = self.rows.iter().find(|(lamp, _)| lamp.key == key) else {
            return;
        };
        let Some(s) = lamp.view().snapshot else {
            return;
        };
        let Some(prop) = s.writable("brightness") else {
            return;
        };
        let span = prop.maximum.saturating_sub(prop.minimum).max(1) as f32;
        let current = s.number("brightness").unwrap_or(prop.minimum);
        let current_ratio = current.saturating_sub(prop.minimum) as f32 / span;
        let next_ratio = (current_ratio + delta_percent).clamp(0., 1.);
        self.adjust_brightness_ratio(key, next_ratio);
    }

    pub fn adjust(&self, key: usize, action: Action, x: f32, p: &Popup) {
        let Some((index, (lamp, _))) = self
            .visible_rows()
            .enumerate()
            .find(|(_, (lamp, _))| lamp.key == key)
        else {
            return;
        };
        let Some(s) = lamp.view().snapshot else {
            return;
        };
        let Some(prop) = s.writable(action.property()) else {
            return;
        };
        if index / Self::columns(p.width) < self.offset {
            return;
        }
        let [left, _, right, _] = self.bounds(index, p);
        let ratio = ((x - left - 17.) / (right - left - 34.)).clamp(0., 1.);
        let span = prop.maximum.saturating_sub(prop.minimum);
        let step = prop.step.max(1);
        let value =
            prop.minimum + ((ratio * span as f32 / step as f32).round() as u32 * step).min(span);
        lamp.change(match action {
            Action::Brightness => Change::Brightness(value),
            Action::Temperature => Change::Temperature(value),
            _ => return,
        });
    }

    pub fn paint(
        &self,
        p: &Popup,
        fonts: &[IDWriteTextFormat; 3],
        right_font: &IDWriteTextFormat,
        areas: &mut Vec<ClickArea>,
        details_ready: bool,
    ) {
        let [title, small, body] = fonts;
        let columns = Self::columns(p.width);
        for (i, (lamp, _)) in self
            .visible_rows()
            .enumerate()
            .skip(self.offset * columns)
            .take(2 * columns)
        {
            let bounds = self.bounds(i, p);
            let [left, y, right, bottom] = bounds;
            let (l, r) = (left + 17., right - 17.);
            let view = lamp.view();
            let s = view.snapshot.as_ref();
            let hit = |a| PanelHit::Light(Hit::Card(lamp.key, a));
            if p.is_embedded() {
                let (_, surface) = crate::app_window::lighting_surfaces(p.light);
                p.tile(bounds, 13., surface);
            }
            card(p, bounds);
            p.text(
                lamp.device.display_name(),
                [l, y + 6., r - 45., y + 31.],
                p.ink(),
                title,
            );
            let state = if let Some(error) = view.error {
                error
            } else if view.pending {
                "正在同步…"
            } else if !view.online {
                "正在读取…"
            } else if s.and_then(Snapshot::power) == Some(true) {
                "已开启"
            } else {
                "已关闭"
            };
            p.text(state, [l, y + 29., r - 30., y + 47.], p.muted(), small);
            switch(p, r - 18., y + 24., s.and_then(Snapshot::power));
            let Some(s) = s else { continue };
            if view.online && s.writable("on").is_some() && s.power().is_some() {
                area(
                    areas,
                    [r - 38., y + 5., right - 2., y + 45.],
                    hit(Action::Power),
                );
            }
            for (action, label, unit, dy) in [
                (Action::Brightness, "亮度", "%", 53.),
                (Action::Temperature, "色温", " K", 96.),
            ] {
                let name = action.property();
                let Some(prop) = s.writable(name) else {
                    continue;
                };
                let value = s.number(name);
                p.text(label, [l, y + dy, r - 84., y + dy + 18.], p.ink(), body);
                let label = value
                    .map(|v| format!("{v}{unit}"))
                    .unwrap_or_else(|| "—".into());
                p.text(
                    &label,
                    [r - 80., y + dy, r, y + dy + 18.],
                    p.muted(),
                    right_font,
                );
                let t = value.unwrap_or(prop.minimum).saturating_sub(prop.minimum) as f32
                    / prop.maximum.saturating_sub(prop.minimum).max(1) as f32;
                slider(p, l, r, y + dy + 30., t.clamp(0., 1.));
                if view.online && value.is_some() {
                    area(
                        areas,
                        [l - 6., y + dy + 18., r + 6., y + dy + 42.],
                        hit(action),
                    );
                }
            }
            if s.writable("color").is_some() {
                p.text("彩光", [l, y + 145., l + 38., y + 167.], p.ink(), body);
                let spacing = (r - l - 56.) / 6.;
                for (j, color) in COLORS.into_iter().enumerate() {
                    let cx = l + 49. + j as f32 * spacing;
                    p.tile(
                        [cx - 7., y + 149., cx + 7., y + 163.],
                        7.,
                        [(color >> 16) as u8, (color >> 8) as u8, color as u8, 255],
                    );
                    if s.number("color") == Some(color) && s.number("current-color-mode") != Some(2)
                    {
                        p.stroke([cx - 10., y + 146., cx + 10., y + 166.], 10., p.ink());
                    }
                    if view.online {
                        area(
                            areas,
                            [cx - 10., y + 144., cx + 10., y + 169.],
                            hit(Action::Color(color)),
                        );
                    }
                }
            } else if s.writable("sensor").is_some() {
                p.text("入座感应", [l, y + 144., r - 54., y + 167.], p.ink(), body);
                switch(p, r - 18., y + 156., s.seat_sensing());
                if view.online && s.seat_sensing().is_some() {
                    area(areas, [l, y + 140., r + 6., y + 173.], hit(Action::Seat));
                }
            }
            p.tile(
                [l, bottom - 35., r, bottom - 34.],
                0.,
                if p.light {
                    [0, 0, 0, 18]
                } else {
                    [255, 255, 255, 24]
                },
            );
            p.text(
                "更多调节",
                [l, bottom - 33., r - 20., bottom - 2.],
                p.muted(),
                body,
            );
            p.text(
                "›",
                [r - 20., bottom - 33., r, bottom - 2.],
                p.muted(),
                right_font,
            );
            if view.online && !view.pending && details_ready {
                area(
                    areas,
                    [l, bottom - 33., right, bottom],
                    hit(Action::Details),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_a_lamp_scopes_the_controls_to_its_device_across_refresh_and_back() {
        let device = |id, model| {
            serde_json::from_value::<Device>(serde_json::json!({
                "Id": id, "Name": id, "Model": model, "SpecType": "", "Online": false
            }))
            .unwrap()
        };
        let bed = device("test-bed", "xiaomi.light.bed3");
        let monitor = device("test-monitor", "lymax.light.jfzndm");
        let mut cards = Cards::default();
        cards.sync(&[bed.clone(), monitor.clone()], None);
        let bed_key = cards.by_device(&bed.id).unwrap().key;
        let monitor_key = cards.by_device(&monitor.id).unwrap().key;
        let overview_height = cards.height(super::super::WIDTH);
        for (selected, other) in [(bed_key, monitor_key), (monitor_key, bed_key)] {
            cards.focus(Some(selected));
            cards.sync(&[monitor.clone(), bed.clone()], None);
            assert_eq!(
                cards
                    .visible_rows()
                    .map(|(lamp, _)| lamp.key)
                    .collect::<Vec<_>>(),
                [selected]
            );
            assert!(cards.height(super::super::WIDTH) < overview_height);
            assert!(cards.lamp(selected).is_some() && cards.lamp(other).is_none());
            cards.focus(None);
            assert_eq!(cards.visible_rows().count(), 2);
        }
        cards.focus(Some(monitor_key));
        cards.sync(&[bed], None);
        assert_eq!(cards.focused(), None);
    }
}
