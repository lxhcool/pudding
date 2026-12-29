use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL;

#[derive(Clone, Copy)]
pub(super) struct Marquee {
    start: [f32; 2],
    end: [f32; 2],
    stage: [f32; 4],
    base: Selection,
    original: Selection,
}

impl Marquee {
    pub(super) fn bounds(self) -> [f32; 4] {
        let [x, y] = self.start;
        let [a, b] = self.end;
        [x.min(a), y.min(b), x.max(a), y.max(b)]
    }
}

fn down(key: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key.0.into()) < 0 }
}

impl State {
    pub(super) fn select(&mut self, selection: Selection, preferred: Widget) {
        self.selection = selection;
        let active = if selection.contains(preferred) {
            Some(preferred)
        } else {
            selection.members().next()
        };
        if let Some(k) = active {
            self.selected_card = k;
        }
        self.focus = active.map(Hit::Place);
    }
}

impl AppWindow {
    pub(super) fn free_editor(&self, _model: &Model<'_>) -> bool {
        self.state.feature == Feature::Widgets
            && self.state.widget_tab == 0
            && self.state.picker.is_none()
            && self.state.pending.is_none()
            && self.state.layout_open
    }

    pub(super) fn begin_marquee(&mut self, x: f32, y: f32) {
        let Some(stage) = self
            .areas
            .iter()
            .find(|a| a.hit == Hit::Canvas)
            .map(|a| a.rect)
        else {
            return;
        };
        let original = self.state.selection;
        let base = if down(VK_CONTROL) || down(VK_SHIFT) {
            original
        } else {
            Selection::default()
        };
        self.state.marquee = Some(Marquee {
            start: [x, y],
            end: [x, y],
            stage,
            base,
            original,
        });
        self.state.select(base, self.state.selected_card);
        unsafe {
            SetCapture(self.hwnd());
        }
        self.invalidate();
    }

    pub(super) fn update_marquee(&mut self, x: f32, y: f32) {
        let Some(m) = &mut self.state.marquee else {
            return;
        };
        let [l, t, r, b] = m.stage;
        m.end = [x.clamp(l, r), y.clamp(t, b)];
        let [l, t, r, b] = m.bounds();
        let mut group = m.base;
        if (r - l).max(b - t) >= 3. {
            for area in &self.areas {
                if let Hit::Place(k) = area.hit {
                    let [a, c, d, e] = area.rect;
                    if l < d && r > a && t < e && b > c && !group.contains(k) {
                        group.toggle(k);
                    }
                }
            }
        }
        self.state.select(group, self.state.selected_card);
        self.invalidate();
    }

    pub(super) fn begin_card(&mut self, kind: Widget, x: f32, y: f32, model: &Model<'_>) {
        let gallery = matches!(self.state.pressed, Some(Hit::SelectCard(_)));
        let resize = matches!(self.state.pressed, Some(Hit::Resize(_)));
        let mut group = Selection::one(kind);
        if self.free_editor(model) && !gallery && !resize {
            if down(VK_CONTROL) || down(VK_SHIFT) {
                group = self.state.selection;
                group.toggle(kind);
                if !group.contains(kind) {
                    self.state.select(group, self.state.selected_card);
                    self.state.pressed = Some(Hit::Canvas);
                    self.invalidate();
                    return;
                }
            } else if self.state.selection.contains(kind) {
                group = self.state.selection;
            }
        }
        self.state.select(group, kind);
        self.state.widget_drag = Some(WidgetDrag {
            kind,
            resize,
            group,
            additive: down(VK_CONTROL) || down(VK_SHIFT),
            start: [x, y],
            point: [x, y],
            gallery,
            moving: false,
        });
        unsafe {
            SetCapture(self.hwnd());
        }
        self.invalidate();
    }

    pub(super) fn selection_key(&mut self, key: u32, model: &Model<'_>) -> bool {
        if !self.free_editor(model) {
            return false;
        }
        if self.state.marquee.is_some() || self.state.widget_drag.is_some() {
            if key == 27 {
                if let Some(m) = self.state.marquee.take() {
                    self.state.select(m.original, self.state.selected_card);
                }
                self.state.widget_drag = None;
                self.state.pressed = None;
                let _ = unsafe { ReleaseCapture() };
            }
            return true;
        }
        match key {
            9 if self.state.focus.is_none()
                || matches!(self.state.focus, Some(Hit::Place(_) | Hit::Canvas)) =>
            {
                let layout = model.desktop_layout();
                let grid = layout.arrange(crate::desktop_clock::layout::desktop_display());
                let from = self
                    .state
                    .selection
                    .contains(self.state.selected_card)
                    .then_some(self.state.selected_card);
                let Some(kind) = grid.cycle(from, down(VK_SHIFT)) else {
                    return false;
                };
                self.state.select(Selection::one(kind), kind);
                self.state.scroll = 0.;
            }
            65 if down(VK_CONTROL) => {
                let layout = model.desktop_layout();
                let mut group = Selection::default();
                for k in crate::desktop_clock::layout::ALL {
                    if layout.get(k).enabled {
                        group.toggle(k);
                    }
                }
                self.state.select(group, self.state.selected_card);
                self.state.scroll = 0.;
            }
            27 if self.state.selection.len() > 0 => {
                self.state
                    .select(Selection::default(), self.state.selected_card);
            }
            _ => return false,
        }
        true
    }
}
