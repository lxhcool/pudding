//! One status popup for the optional desktop tools.
pub mod backup;
pub mod dialog;
pub mod info;
pub(crate) mod monitor;
pub mod scene;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Module {
    Load,
    Search,
    Text,
    Clipboard,
    Shelf,
    Scene,
}

impl Module {
    pub fn name(self) -> &'static str {
        match self {
            Self::Load => "性能监控",
            Self::Search => "搜索",
            Self::Text => "每日一言、待办或歌词",
            Self::Clipboard => "剪贴板",
            Self::Shelf => "文件暂存",
            Self::Scene => "场景",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub kind: Module,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub slots: [Slot; 6],
    pub button: bool,
    pub hotkey: u16,
    pub everything: bool,
    pub text: u8,
    pub gpu: bool,
    pub monitor: u32,
    pub mirrors: bool,
    #[serde(deserialize_with = "crate::desktop_clock::layout::read_cards")]
    pub cards: crate::desktop_clock::layout::Cards,
    pub arrangement: crate::desktop_clock::layout::Arrangement,
    pub card_order: Option<crate::desktop_clock::layout::Order>,
    // Accept the three switches from legacy workspace files.
    #[serde(skip_serializing)]
    pub calendar: bool,
    #[serde(skip_serializing)]
    pub task: bool,
    #[serde(skip_serializing)]
    pub weather: bool,
    pub scene_audio: bool,
    pub scene_lights: bool,
    pub scene_wallpaper: bool,
    pub scene_quiet: bool,
}
impl Default for Config {
    fn default() -> Self {
        use Module::*;
        Self {
            slots: [Search, Load, Text, Clipboard, Shelf, Scene].map(|kind| Slot {
                kind,
                enabled: kind != Search,
            }),
            button: true,
            hotkey: 0x0120,
            everything: false,
            text: 0,
            gpu: false,
            monitor: 0,
            mirrors: false,
            cards: crate::desktop_clock::layout::defaults(),
            card_order: None,
            arrangement: Default::default(),
            calendar: false,
            task: false,
            weather: false,
            scene_audio: false,
            scene_lights: false,
            scene_wallpaper: false,
            scene_quiet: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Auto,
    Smart,
    Follow,
    Monitor,
    Mirrors,
    Hotkey,
    SetKey(u16),
    SearchButton,
    Everything,
    Gpu,
    Text,
    Output,
    Configure(crate::desktop_clock::layout::Widget),
    Toggle(usize),
    Button,
    Move(usize, usize),
    Clipboard,
    Shelf,
    Scene(u8),
    Audio,
    Lights,
    Wallpaper,
    Quiet,
    Backup,
    Restore,
    ExportTheme,
    ImportTheme,
    Diagnostics,
    Reset,
    Welcome(bool),
    ShowModules,
    ShowScenes,
}

pub fn key_label(key: u16) -> Option<String> {
    if key == 0 {
        return Some("关闭".into());
    }
    let mods = key >> 8;
    if !(1..=7).contains(&mods) {
        return None;
    }
    let mut parts = Vec::new();
    if mods & 2 != 0 {
        parts.push("Ctrl".into())
    }
    if mods & 1 != 0 {
        parts.push("Alt".into())
    }
    if mods & 4 != 0 {
        parts.push("Shift".into())
    }
    let code = (key & 255) as u8;
    parts.push(match code {
        b'0'..=b'9' | b'A'..=b'Z' if mods & 3 != 0 => char::from(code).to_string(),
        112..=123 => format!("F{}", code - 111),
        32 if mods & 3 != 0 => "空格".into(),
        _ => return None,
    });
    Some(parts.join(" + "))
}
pub const TEXT: [&str; 3] = ["每日一言", "待办计时", "当前歌词"];
pub const SCENE: [&str; 5] = ["默认", "工作", "游戏", "观影", "睡眠"];
impl Config {
    pub fn migrate_cards(&mut self) {
        use crate::desktop_clock::layout::Widget::*;
        for (kind, flag) in [
            (Calendar, &mut self.calendar),
            (Task, &mut self.task),
            (Weather, &mut self.weather),
        ] {
            self.cards[kind as usize].enabled |= std::mem::take(flag);
        }
        self.arrangement.normalize_shapes();
    }
    pub fn valid(&self) -> bool {
        self.cards.iter().all(|c| c.valid())
            && self.arrangement.valid()
            && self.card_order.is_none_or(|o| o.valid())
            && key_label(self.hotkey).is_some()
            && (self.text as usize) < TEXT.len()
            && self
                .slots
                .iter()
                .enumerate()
                .all(|(i, s)| self.slots[..i].iter().all(|t| t.kind != s.kind))
    }
    pub fn contains(&self, kind: Module) -> bool {
        self.slots.iter().any(|s| s.enabled && s.kind == kind)
    }
    // Retain the six stored entries so older preferences and backups keep their
    // enabled flags and relative order, even if Search used to sit in the middle.
    pub fn popup_slots(&self) -> impl Iterator<Item = (usize, Slot)> + '_ {
        self.slots
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, s)| s.kind != Module::Search)
    }
    pub fn has_tools(&self) -> bool {
        self.popup_slots().any(|(_, s)| s.enabled)
    }
    pub fn search_width(&self) -> f64 {
        if self.contains(Module::Search) {
            32.
        } else {
            0.
        }
    }
    pub fn button_width(self) -> f64 {
        0.
    }
    pub fn change(&mut self, action: Tool) -> bool {
        use Tool::*;
        match action {
            Toggle(i) if i < 6 => self.slots[i].enabled ^= true,
            Button => self.button ^= true,
            SearchButton => {
                if let Some(s) = self.slots.iter_mut().find(|s| s.kind == Module::Search) {
                    s.enabled ^= true;
                }
            }
            Move(a, b) if a < 6 && b < 6 => {
                if a < b {
                    self.slots[a..=b].rotate_left(1)
                } else {
                    self.slots[b..=a].rotate_right(1)
                }
            }
            Text => self.text = (self.text + 1) % 3,
            SetKey(code) if key_label(code).is_some() => self.hotkey = code,
            Everything => self.everything ^= true,
            Gpu => self.gpu ^= true,
            Mirrors => {
                self.mirrors ^= true;
                self.monitor = 0;
            }
            Audio => self.scene_audio ^= true,
            Lights => self.scene_lights ^= true,
            Wallpaper => self.scene_wallpaper ^= true,
            Quiet => self.scene_quiet ^= true,
            _ => return false,
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_hotkeys() {
        assert_eq!(key_label(0x346).unwrap(), "Ctrl + Alt + F");
        assert!(key_label(65).is_none() && key_label(0x441).is_none());
        assert_eq!(key_label(0x120).unwrap(), "Alt + 空格");
    }
    #[test]
    fn search_stays_independent_after_reordering_or_disabling_tools() {
        let mut old = Config::default();
        old.change(Tool::Move(0, 3));
        let mut c: Config = serde_json::from_value(serde_json::to_value(old).unwrap()).unwrap();
        assert_eq!(
            c.popup_slots().map(|(_, s)| s.kind).collect::<Vec<_>>(),
            vec![
                Module::Load,
                Module::Text,
                Module::Clipboard,
                Module::Shelf,
                Module::Scene
            ]
        );
        assert_eq!(c.search_width(), 0.);
        assert_eq!(c.button_width(), 0.);
        c.change(Tool::SearchButton);
        assert_eq!(c.search_width(), 32.);
        assert_eq!(c.button_width(), 0.);
        c.change(Tool::SearchButton);
        assert_eq!(c.search_width(), 0.);
        c.change(Tool::SearchButton);
        for (i, _) in old.popup_slots() {
            c.change(Tool::Toggle(i));
        }
        assert_eq!(c.button_width(), 0.);
        assert!(!c.has_tools());
        assert_eq!(c.search_width(), 32.);
    }
    #[test]
    fn tools_share_one_button() {
        let mut c = Config::default();
        assert_eq!(c.button_width(), 0.);
        c.change(Tool::Button);
        assert_eq!(c.button_width(), 0.);
        assert!(!c.contains(Module::Search));
        c.change(Tool::Button);
        for i in 0..5 {
            c.change(Tool::Toggle(i));
            assert_eq!(c.button_width(), 0.);
        }
        c.change(Tool::Toggle(5));
        assert_eq!(c.button_width(), 0.);
        c.change(Tool::Move(0, 2));
        assert_eq!(c.slots[2].kind, Module::Search);
        assert!(c.valid());
        c.slots[0] = c.slots[1];
        assert!(!c.valid());
    }
}
