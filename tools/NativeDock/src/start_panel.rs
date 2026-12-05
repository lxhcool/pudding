use crate::{
    appearance::App,
    popup::{self, Popup},
    shell,
};
use std::{
    collections::HashMap,
    sync::{OnceLock, mpsc::Receiver},
};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, POINT, RECT},
        Graphics::DirectWrite::{
            DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, IDWriteTextFormat,
        },
        System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        UI::{
            Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP},
            WindowsAndMessaging::*,
        },
    },
    core::{Result, w},
};

const WIDTH: f32 = 354.;
const HEIGHT: f32 = 388.;
const ROW: f32 = 47.;
const VISIBLE: usize = 12;
static CATALOG: OnceLock<Vec<App>> = OnceLock::new();

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Search,
    Scope,
    App(usize),
    Windows,
}

pub enum Action {
    Close,
    Windows,
    Launch(App),
}

pub struct Panel {
    window: Popup,
    pins: Vec<App>,
    catalog: Option<Receiver<Vec<App>>>,
    results: Vec<App>,
    icons: HashMap<String, Option<shell::Icon>>,
    query: Vec<u16>,
    all: bool,
    offset: usize,
    selection: Option<usize>,
    hover: Option<Target>,
    down: Option<Target>,
    original_focus: Option<HWND>,
    fonts: [IDWriteTextFormat; 2],
}

impl Panel {
    pub fn open(
        instance: HINSTANCE,
        anchor: POINT,
        work: RECT,
        scale: f32,
        light: bool,
        pins: &[App],
    ) -> Result<Self> {
        let scale = scale.min((anchor.y - work.top) as f32 / HEIGHT).max(0.5);
        let mut window = Popup::new(
            instance,
            w!("Pudding Start"),
            WIDTH,
            HEIGHT,
            scale,
            light,
            Some(if light {
                [246, 248, 252, 232]
            } else {
                [26, 28, 32, 196]
            }),
        )?;
        window.place_above(anchor, work, false);
        let catalog = if CATALOG.get().is_none() {
            let (send, receive) = std::sync::mpsc::sync_channel(1);
            std::thread::spawn(move || {
                if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
                    let apps = shell::installed_apps(|_, _| true);
                    let _ = send.send(apps);
                    unsafe { RoUninitialize() };
                }
            });
            Some(receive)
        } else {
            None
        };
        let mut panel = Self {
            window,
            catalog,
            pins: pins
                .iter()
                .filter(|app| !app.background && !app.launch_item.is_empty())
                .cloned()
                .collect(),
            results: Vec::new(),
            icons: HashMap::new(),
            query: Vec::new(),
            all: false,
            offset: 0,
            selection: None,
            hover: None,
            down: None,
            original_focus: None,
            fonts: [
                popup::font(13., scale, DWRITE_FONT_WEIGHT_MEDIUM)?,
                popup::font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?,
            ],
        };
        panel.filter();
        panel.paint()?;
        Ok(panel)
    }

    pub fn hwnd(&self) -> HWND {
        self.window.hwnd()
    }

    pub fn contains(&self, point: POINT) -> bool {
        self.window.local(point).is_some()
    }

    pub fn poll(&mut self) -> Result<()> {
        if let Some(apps) = crate::quick_controls::poll_job(&mut self.catalog) {
            if !apps.is_empty() {
                let _ = CATALOG.set(apps);
            }
            self.filter();
            self.paint()?;
        }
        Ok(())
    }

    fn filter(&mut self) {
        let query = String::from_utf16_lossy(&self.query).trim().to_lowercase();
        let source = if self.all || !query.is_empty() {
            CATALOG.get().unwrap_or(&self.pins)
        } else {
            &self.pins
        };
        self.results = source
            .iter()
            .filter(|app| query.is_empty() || app.name.to_lowercase().contains(&query))
            .cloned()
            .collect();
        self.offset = 0;
        self.selection = (!self.results.is_empty() && !query.is_empty()).then_some(0);
    }

    fn cell(index: usize) -> [f32; 4] {
        let x = 12. + (index % 2) as f32 * 166.;
        let y = 63. + (index / 2) as f32 * ROW;
        [x, y, x + 162., y + ROW - 4.]
    }

    fn target(&self, point: POINT) -> Option<Target> {
        let (x, y) = self.window.local(point)?;
        let hit = |b: [f32; 4]| x >= b[0] && x < b[2] && y >= b[1] && y < b[3];
        if hit([12., 12., 227., 47.]) {
            return Some(Target::Search);
        }
        if hit([236., 12., 342., 47.]) {
            return Some(Target::Scope);
        }
        if hit([12., 349., 186., 380.]) {
            return Some(Target::Windows);
        }
        self.results
            .iter()
            .skip(self.offset)
            .take(VISIBLE)
            .enumerate()
            .find(|(index, _)| hit(Self::cell(*index)))
            .map(|(index, _)| Target::App(self.offset + index))
    }

    fn paint(&mut self) -> Result<()> {
        self.window.surface()?;
        let p = &self.window;
        let [main, small] = &self.fonts;
        let mut draw_icons = Vec::new();
        let ink = p.ink();
        let quiet = p.muted();
        let feedback = |key, selected| {
            let shade = if p.light { 0 } else { 255 };
            [
                shade,
                shade,
                shade,
                if self.down == Some(key) {
                    56
                } else if self.hover == Some(key) || selected {
                    32
                } else {
                    12
                },
            ]
        };
        p.tile(
            [12., 12., 227., 47.],
            9.,
            feedback(Target::Search, self.original_focus.is_some()),
        );
        p.tile(
            [236., 12., 342., 47.],
            9.,
            feedback(Target::Scope, self.all),
        );
        let query = String::from_utf16_lossy(&self.query);
        p.text(
            if query.is_empty() {
                "搜索应用"
            } else {
                &query
            },
            [24., 12., 220., 47.],
            if query.is_empty() { quiet } else { ink },
            main,
        );
        p.text(
            if self.all {
                "Dock 常用"
            } else {
                "全部应用"
            },
            [253., 12., 335., 47.],
            ink,
            small,
        );
        if self.results.is_empty() {
            p.text(
                if self.catalog.is_some() {
                    "正在读取应用…"
                } else if self.all || !query.is_empty() {
                    "没有匹配的应用"
                } else {
                    "固定到 Dock 的应用会显示在这里"
                },
                [24., 75., 331., 108.],
                quiet,
                small,
            );
        }
        for (local, app) in self
            .results
            .iter()
            .skip(self.offset)
            .take(VISIBLE)
            .enumerate()
        {
            let i = self.offset + local;
            let bounds = Self::cell(local);
            p.tile(
                bounds,
                8.,
                feedback(Target::App(i), self.selection == Some(i)),
            );
            let icon = self.icons.entry(app.id.clone()).or_insert_with(|| {
                shell::file_icon(&app.launch_item)
                    .or_else(|| app.image_path.as_deref().and_then(shell::file_icon))
            });
            if let Some(icon) = icon {
                draw_icons.push((
                    icon.0,
                    (bounds[0] + 9.) * p.scale,
                    (bounds[1] + 10.) * p.scale,
                ));
            } else {
                let letter = app.name.chars().next().unwrap_or('•').to_string();
                p.text(
                    &letter,
                    [bounds[0] + 12., bounds[1], bounds[0] + 36., bounds[3]],
                    quiet,
                    main,
                );
            }
            p.text(
                &app.name,
                [bounds[0] + 40., bounds[1], bounds[2] - 6., bounds[3]],
                ink,
                small,
            );
        }
        p.tile(
            [12., 349., 186., 380.],
            8.,
            feedback(Target::Windows, false),
        );
        p.text("Windows 开始菜单", [23., 349., 184., 380.], quiet, small);
        if self.results.len() > VISIBLE {
            let range = format!(
                "{}–{} / {}",
                self.offset + 1,
                (self.offset + VISIBLE).min(self.results.len()),
                self.results.len()
            );
            p.text(&range, [258., 349., 339., 380.], quiet, small);
        }
        p.canvas.finish()?;
        for (icon, x, y) in draw_icons {
            p.canvas.icon(
                icon,
                x.round() as i32,
                y.round() as i32,
                (23. * p.scale).round() as i32,
            );
        }
        self.window.show()
    }

    pub fn input(&mut self, message: &MSG, point: POINT) -> Result<Option<Action>> {
        let mut action = None;
        match message.message {
            WM_MOUSEMOVE => {
                let next = self.target(point);
                if next == self.hover {
                    return Ok(None);
                }
                self.hover = next;
            }
            WM_LBUTTONDOWN => self.down = self.target(point),
            WM_LBUTTONUP => {
                let down = self.down.take();
                match self.target(point).filter(|hit| Some(*hit) == down) {
                    Some(Target::Search) => {
                        if self.original_focus.is_none() {
                            self.original_focus = Some(self.window.focus_text());
                        }
                    }
                    Some(Target::Scope) => {
                        self.all = !self.all;
                        self.query.clear();
                        self.filter();
                    }
                    Some(Target::Windows) => action = Some(Action::Windows),
                    Some(Target::App(index)) => {
                        action = self.results.get(index).cloned().map(Action::Launch)
                    }
                    None => {}
                }
            }
            WM_MOUSEWHEEL => {
                let steps = (message.wParam.0 >> 16) as i16 / 120;
                self.offset = (self.offset as i32 - i32::from(steps) * 2).clamp(
                    0,
                    self.results
                        .len()
                        .div_ceil(2)
                        .saturating_mul(2)
                        .saturating_sub(VISIBLE) as i32,
                ) as usize;
            }
            WM_CHAR => {
                let key = message.wParam.0 as u16;
                if key == 8 {
                    self.query.pop();
                } else if key >= 32 && self.query.len() < 120 {
                    self.query.push(key);
                } else {
                    return Ok(None);
                }
                self.filter();
            }
            WM_KEYDOWN => {
                let key = message.wParam.0 as u16;
                if key == VK_ESCAPE.0 {
                    return Ok(Some(Action::Close));
                }
                if key == VK_RETURN.0 {
                    return Ok(self
                        .selection
                        .and_then(|index| self.results.get(index))
                        .cloned()
                        .map(Action::Launch));
                }
                let delta = if key == VK_LEFT.0 {
                    -1
                } else if key == VK_RIGHT.0 {
                    1
                } else if key == VK_UP.0 {
                    -2
                } else if key == VK_DOWN.0 {
                    2
                } else {
                    return Ok(None);
                };
                if !self.results.is_empty() {
                    let index = if let Some(index) = self.selection {
                        (index as i32 + delta).clamp(0, self.results.len() as i32 - 1) as usize
                    } else {
                        self.offset
                    };
                    self.selection = Some(index);
                    if index < self.offset {
                        self.offset = index / 2 * 2;
                    }
                    if index >= self.offset + VISIBLE {
                        self.offset = index / 2 * 2 + 2 - VISIBLE;
                    }
                }
            }
            _ => return Ok(None),
        }
        if action.is_none() {
            self.paint()?;
        }
        Ok(action)
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        if let Some(previous) = self.original_focus.take() {
            self.window.end_text_focus(previous);
        }
    }
}
