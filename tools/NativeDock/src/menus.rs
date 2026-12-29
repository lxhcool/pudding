use crate::{
    glyphs::Glyph,
    graphics::rgba_color,
    jump_list,
    popup::{self, Popup},
    shell::{self, Icon, Tile},
};
use std::{collections::HashMap, path::Path};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, POINT, RECT},
        Graphics::DirectWrite::{DWRITE_FONT_WEIGHT_NORMAL, IDWriteTextFormat},
        UI::WindowsAndMessaging::HICON,
    },
    core::{Result, w},
};

#[derive(Clone)]
pub enum Action {
    Home,
    DockSettings,
    Background,
    Theme(u8),
    TaskManager,
    AutoHide,
    SmartHide,
    FollowMonitor,
    Taskbar,
    CloseDock,
    ExitPudding,
    Launch {
        file: String,
        args: String,
        verb: String,
    },
    OpenApp(String),
    SetInTray(String, bool),
    SetPin(String, bool),
    ChooseWindow(String, bool),
    CloseAll(String),
    ExitApp(String),
    OpenLocation(String),
    CopyPath(String),
    Properties(String),
    RecycleEmpty,
    Jump(jump_list::Entry),
    Wallpaper(String, String),
    HideWallpaper,
    HideRecycleBin,
    OpenStart,
    OpenTrayIcon(crate::tray_overflow::TrayTarget, RECT),
    ExitTrayApp(String),
    WindowsShortcut(u8),
    InputMode(crate::input_method::Target, bool),
    InputProfile(crate::input_method::Target, windows::Win32::UI::TextServices::TF_INPUTPROCESSORPROFILE),
    Sleep,
}

#[derive(Clone)]
enum IconKind {
    None,
    Glyph(&'static str),
    File(String),
    Entry(String, i32),
    App(String),
}

#[derive(Clone)]
pub enum Item {
    Separator,
    Heading(String),
    Row(Row),
}

#[derive(Clone)]
pub struct Row {
    label: String,
    icon: IconKind,
    danger: bool,
    checked: bool,
    action: Option<Action>,
    submenu: Vec<Item>,
}

impl Row {
    fn create(label: impl Into<String>, icon: IconKind, action: Action) -> Item {
        Item::Row(Self {
            label: label.into(),
            icon,
            danger: false,
            checked: false,
            action: Some(action),
            submenu: Vec::new(),
        })
    }
}

fn icon(label: &str, glyph: &'static str, action: Action) -> Item {
    Row::create(label, IconKind::Glyph(glyph), action)
}

fn toggle(label: &str, glyph: &'static str, checked: bool, action: Action) -> Item {
    Item::Row(Row {
        label: label.into(),
        icon: IconKind::Glyph(glyph),
        danger: false,
        checked,
        action: Some(action),
        submenu: Vec::new(),
    })
}

fn plain(label: &str, action: Action) -> Item {
    Row::create(label, IconKind::None, action)
}

fn checked_plain(label: &str, checked: bool, action: Action) -> Item {
    Item::Row(Row {
        label: label.into(),
        icon: IconKind::None,
        danger: false,
        checked,
        action: Some(action),
        submenu: Vec::new(),
    })
}

fn danger(label: &str, glyph: &'static str, action: Action) -> Item {
    Item::Row(Row {
        label: label.into(),
        icon: IconKind::Glyph(glyph),
        danger: true,
        checked: false,
        action: Some(action),
        submenu: Vec::new(),
    })
}

fn submenu(label: &str, glyph: Option<&'static str>, children: Vec<Item>) -> Item {
    Item::Row(Row {
        label: label.into(),
        icon: glyph.map_or(IconKind::None, IconKind::Glyph),
        danger: false,
        checked: false,
        action: None,
        submenu: children,
    })
}

pub fn input_methods(target: crate::input_method::Target) -> Vec<Item> {
    let mut rows = Vec::new();
    if let Some(chinese) = target.chinese() {
        rows.push(checked_plain("中文输入", chinese, Action::InputMode(target, true)));
        rows.push(checked_plain("英文输入", !chinese, Action::InputMode(target, false)));
    }
    if let Ok(profiles) = crate::input_method::list() && !profiles.is_empty() {
        if !rows.is_empty() { rows.push(Item::Separator); }
        rows.extend(profiles.into_iter().map(|p|
            checked_plain(&p.name, p.checked, Action::InputProfile(target, p.native))));
    }
    rows
}

pub fn start_links() -> Vec<Item> {
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let system = Path::new(&windows).join("System32");
    let link = |label: &str, file: String, args: &str, verb: &str| {
        plain(
            label,
            Action::Launch {
                file,
                args: args.into(),
                verb: verb.into(),
            },
        )
    };
    let sys = |label: &str, file: &str, args: &str| {
        link(label, system.join(file).to_string_lossy().into_owned(), args, "")
    };
    vec![
        link("安装的应用", "ms-settings:appsfeatures".into(), "", ""),
        link("电源选项", "ms-settings:powersleep".into(), "", ""),
        sys("事件查看器", "eventvwr.msc", ""),
        link("系统", "ms-settings:about".into(), "", ""),
        sys("设备管理器", "devmgmt.msc", ""),
        link("网络连接", "ms-settings:network-status".into(), "", ""),
        sys("磁盘管理", "diskmgmt.msc", ""),
        sys("计算机管理", "compmgmt.msc", ""),
        link("终端", "wt.exe".into(), "", ""),
        link("终端管理员", "wt.exe".into(), "", "runas"),
        Item::Separator,
        plain("任务管理器", Action::TaskManager),
        link("设置", "ms-settings:".into(), "", ""),
        link(
            "文件资源管理器",
            Path::new(&windows)
                .join("explorer.exe")
                .to_string_lossy()
                .into_owned(),
            "",
            "",
        ),
        plain("搜索", Action::OpenStart),
        plain("运行", Action::WindowsShortcut(b'R')),
        Item::Separator,
        submenu(
            "关机或注销",
            None,
            vec![
                sys("注销", "shutdown.exe", "/l"),
                plain("睡眠", Action::Sleep),
                sys("关机", "shutdown.exe", "/s /t 0"),
                sys("重启", "shutdown.exe", "/r /t 0"),
            ],
        ),
        plain("桌面", Action::WindowsShortcut(b'D')),
    ]
}

pub fn dock(
    theme: u8,
    hidden: bool,
    auto_hide: bool,
    smart_hide: bool,
    follow_monitor: bool,
    pins: &[crate::appearance::App],
) -> Vec<Item> {
    let themes = ["跟随系统", "黑夜", "白天"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| checked_plain(name, i == usize::from(theme), Action::Theme(i as u8)))
        .collect();
    let mut rows = vec![
        icon("打开 Pudding…", "Home", Action::Home),
        icon("Dock 设置…", "Settings", Action::DockSettings),
        icon("常驻应用…", "Pin", Action::Background),
        submenu("主题", Some("Theme"), themes),
        Item::Separator,
        icon("任务管理器", "TaskManager", Action::TaskManager),
        toggle("智能隐藏 Dock", "Pin", smart_hide, Action::SmartHide),
        toggle("自动隐藏 Dock", "Pin", auto_hide, Action::AutoHide),
        toggle("跟随鼠标所在屏幕", "Taskbar", follow_monitor, Action::FollowMonitor),
        toggle("隐藏 Windows 任务栏", "Taskbar", hidden, Action::Taskbar),
        Item::Separator,
        danger("关闭 Dock", "Close", Action::CloseDock),
        danger("退出 Pudding", "Exit", Action::ExitPudding),
    ];
    let restore: Vec<_> = pins.iter().filter(|app| app.in_tray)
        .map(|app| plain(&app.name, Action::SetInTray(app.id.clone(), false))).collect();
    if !restore.is_empty() {
        rows.insert(3, submenu("移回 Dock", Some("Pin"), restore));
    }
    rows
}

pub fn tray_app(
    name: &str,
    image: Option<&str>,
    open: Option<Action>,
    id: Option<String>,
    exit_image: Option<String>,
    exiting: bool,
) -> Vec<Item> {
    let mut rows = Vec::new();
    if let Some(open) = open {
        let icon = image.map_or(IconKind::Glyph("Taskbar"), |path| IconKind::File(path.into()));
        rows.push(Row::create(name, icon, open));
    }
    if let Some(id) = id {
        rows.push(icon("移回 Dock", "Pin", Action::SetInTray(id, false)));
    }
    if let Some(path) = image.filter(|path| Path::new(path).is_file()) {
        append_file_items(&mut rows, path);
    }
    if let Some(image) = exit_image {
        if !rows.is_empty() {
            rows.push(Item::Separator);
        }
        rows.push(exit_app(Action::ExitTrayApp(image), exiting));
    }
    rows
}

fn append_file_items(rows: &mut Vec<Item>, path: &str) {
    if !rows.is_empty() {
        rows.push(Item::Separator);
    }
    rows.extend([
        icon("打开文件所在的位置", "Folder", Action::OpenLocation(path.into())),
        icon("复制文件地址", "CopyPath", Action::CopyPath(path.into())),
        icon("属性", "Properties", Action::Properties(path.into())),
    ]);
}

pub fn overflow(tiles: &[Tile]) -> Vec<Item> {
    let mut rows = vec![Item::Heading(format!("更多应用 ({})", tiles.len()))];
    for tile in tiles {
        let mut label = tile.app.name.clone();
        match tile.indicator {
            shell::Indicator::Active | shell::Indicator::Open => label.push_str("  · 运行中"),
            shell::Indicator::Minimized => label.push_str("  · 已最小化"),
            _ => {}
        }
        rows.push(Row::create(
            label,
            IconKind::App(tile.app.id.clone()),
            Action::OpenApp(tile.app.id.clone()),
        ));
    }
    rows
}

pub fn recycle() -> Vec<Item> {
    let mut empty = danger("清空回收站", "Close", Action::RecycleEmpty);
    if shell::recycle_count() == 0
        && let Item::Row(row) = &mut empty
    {
        row.action = None;
    }
    vec![
        icon(
            "打开回收站",
            "Windows",
            Action::OpenApp(shell::RECYCLE_ID.into()),
        ),
        plain("隐藏回收站", Action::HideRecycleBin),
        Item::Separator,
        empty,
    ]
}

pub fn app(tile: &Tile, pinned: bool, exiting: bool) -> Vec<Item> {
    let app = &tile.app;
    let app_id = &app.id;
    let mut rows = Vec::new();
    for (group, entries) in jump_list::read(tile) {
        let task = group == "任务";
        rows.push(Item::Heading(group));
        for entry in entries {
            let icon = if let Some((path, index)) = &entry.icon {
                IconKind::Entry(path.clone(), *index)
            } else if task {
                IconKind::App(app_id.clone())
            } else if Path::new(&entry.target).is_file() && entry.args.is_empty() {
                IconKind::File(entry.target.clone())
            } else {
                IconKind::Glyph("File")
            };
            rows.push(Row::create(entry.title.clone(), icon, Action::Jump(entry)));
        }
    }
    if !rows.is_empty() {
        rows.push(Item::Separator);
    }
    let wallpaper = app.image_path.as_deref().is_some_and(|path| {
        Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                name.eq_ignore_ascii_case("wallpaper32.exe")
                    || name.eq_ignore_ascii_case("wallpaper64.exe")
            })
    });
    if wallpaper {
        let player = app.image_path.as_ref().unwrap();
        rows.push(plain(
            "更换壁纸",
            Action::Wallpaper(player.clone(), "open".into()),
        ));
        rows.push(plain(
            "暂停壁纸",
            Action::Wallpaper(player.clone(), "pause".into()),
        ));
        rows.push(plain(
            "继续播放壁纸",
            Action::Wallpaper(player.clone(), "play".into()),
        ));
    } else {
        rows.push(Row::create(
            app.name.clone(),
            IconKind::App(app_id.clone()),
            Action::OpenApp(app_id.clone()),
        ));
    }
    let file = app
        .image_path
        .iter()
        .chain(
            tile.windows
                .iter()
                .filter_map(|window| window.image.as_ref()),
        )
        .chain([&app.launch_item])
        .find(|path| Path::new(path).is_absolute() && Path::new(path).is_file());
    if !wallpaper && let Some(path) = file {
        let target =
            if Path::new(&app.launch_item).is_absolute() && Path::new(&app.launch_item).is_file() {
                &app.launch_item
            } else {
                path
            };
        rows.push(icon(
            "以管理员身份运行",
            "Shield",
            Action::Launch {
                file: target.clone(),
                args: String::new(),
                verb: "runas".into(),
            },
        ));
    }
    let mut pin = icon(
        if pinned {
            "从 Dock 取消固定"
        } else {
            "固定到 Dock"
        },
        if pinned { "Unpin" } else { "Pin" },
        Action::SetPin(app_id.clone(), !pinned),
    );
    if !pinned
        && app.launch_item.is_empty()
        && let Item::Row(row) = &mut pin
    {
        row.action = None;
    }
    rows.push(pin);
    if !app.launch_item.is_empty() {
        rows.push(icon("移入托盘", "Taskbar", Action::SetInTray(app_id.clone(), true)));
    }
    if wallpaper && !pinned {
        rows.push(plain("隐藏此常驻图标", Action::HideWallpaper));
    }
    if tile.windows.len() > 1 {
        rows.push(icon(
            "选择窗口…",
            "Windows",
            Action::ChooseWindow(app_id.clone(), false),
        ));
    }
    if let Some(path) = file {
        append_file_items(&mut rows, path);
    }
    if !tile.windows.is_empty() || exiting || shell::can_exit(tile) {
        rows.push(Item::Separator);
    }
    if let [window] = tile.windows.as_slice() {
        debug_assert!(window.owner != 0);
        rows.push(danger(
            "关闭窗口",
            "Close",
            Action::CloseAll(app_id.clone()),
        ));
    } else if tile.windows.len() > 1 {
        rows.push(danger(
            "关闭窗口…",
            "Close",
            Action::ChooseWindow(app_id.clone(), true),
        ));
        rows.push(danger(
            "关闭所有窗口",
            "Close",
            Action::CloseAll(app_id.clone()),
        ));
    }
    if exiting || shell::can_exit(tile) {
        rows.push(exit_app(Action::ExitApp(app_id.clone()), exiting));
    }
    rows
}

fn exit_app(action: Action, exiting: bool) -> Item {
    let mut item = danger(if exiting { "正在退出…" } else { "退出应用" }, "Exit", action);
    if exiting && let Item::Row(row) = &mut item {
        row.action = None;
    }
    item
}

pub enum Selection {
    Action(Action),
    Submenu(Vec<Item>, POINT, RECT),
}

pub enum Placement {
    AboveLeft,
    AboveCenter,
    Beside(RECT),
}

pub struct Menu {
    popup: Popup,
    rows: Vec<Item>,
    normal: IDWriteTextFormat,
    heading: IDWriteTextFormat,
    glyphs: HashMap<&'static str, Glyph>,
    icons: HashMap<usize, Icon>,
    active: Option<usize>,
    pressed: Option<usize>,
    scroll: f32,
    simple: bool,
}

const MENU_PADDING: f32 = 7.;
const SUBMENU_GAP: f32 = 6.;

pub(crate) fn submenu_bounds(work: RECT, parent: RECT, row_y: i32, width: i32, height: i32, gap: i32) -> RECT {
    let width = width.min(work.right - work.left);
    let height = height.min(work.bottom - work.top);
    let right = (work.right - parent.right - gap).max(0);
    let left = (parent.left - work.left - gap).max(0);
    let above = (parent.top - work.top - gap).max(0);
    let below = (work.bottom - parent.bottom - gap).max(0);

    // On a narrow display, use the space above or below before truncating labels.
    if right.max(left) < width && (above.max(below) >= height || right.max(left) == 0) {
        let height = height.min(above.max(below));
        let x = parent.left.clamp(work.left, work.right - width);
        let y = if above >= height { parent.top - gap - height } else { parent.bottom + gap };
        return RECT { left: x, top: y, right: x + width, bottom: y + height };
    }

    let width = width.min(right.max(left));
    let x = if right >= width { parent.right + gap } else { parent.left - gap - width };
    let y = row_y.clamp(work.top, work.bottom - height);
    RECT { left: x, top: y, right: x + width, bottom: y + height }
}

#[cfg(test)]
mod placement_tests {
    use super::*;

    fn rect([left, top, right, bottom]: [i32; 4]) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn submenu_keeps_its_gap_on_either_side_and_at_the_work_area_edge() {
        let work = rect([-800, 0, 0, 600]);
        let parent = rect([-570, 100, -370, 360]);
        assert_eq!(submenu_bounds(work, parent, 200, 180, 120, 9), rect([-361, 200, -181, 320]));
        let parent = rect([-240, 380, -40, 560]);
        assert_eq!(submenu_bounds(work, parent, 510, 180, 120, 9), rect([-429, 480, -249, 600]));
    }

    #[test]
    fn narrow_work_area_uses_free_space_without_covering_the_parent() {
        let work = rect([0, 0, 400, 600]);
        let parent = rect([80, 260, 300, 600]);
        assert_eq!(submenu_bounds(work, parent, 300, 200, 120, 6), rect([80, 134, 280, 254]));
        let work = rect([0, 0, 400, 220]);
        let parent = rect([100, 20, 260, 210]);
        assert_eq!(submenu_bounds(work, parent, 140, 180, 120, 6), rect([266, 100, 400, 220]));
    }
}

impl Menu {
    pub fn open(
        instance: HINSTANCE,
        rows: Vec<Item>,
        scale: f32,
        work: RECT,
        anchor: POINT,
        simple: bool,
        placement: Placement,
    ) -> Result<Self> {
        Self::open_styled(instance, rows, scale, work, anchor, simple, placement, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_styled(
        instance: HINSTANCE,
        rows: Vec<Item>,
        scale: f32,
        work: RECT,
        anchor: POINT,
        simple: bool,
        placement: Placement,
        tint: Option<[u8; 4]>,
        radius: Option<f32>,
    ) -> Result<Self> {
        let normal = popup::font(13., scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        let heading = popup::font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        let has_check = rows
            .iter()
            .any(|item| matches!(item, Item::Row(row) if row.checked));
        let other = if simple {
            if has_check { 50. } else { 34. }
        } else if has_check {
            78.
        } else {
            62.
        };
        let width = rows
            .iter()
            .filter_map(|item| match item {
                Item::Row(row) => Some(row.label.as_str()),
                Item::Heading(text) => Some(text.as_str()),
                _ => None,
            })
            .map(|text| {
                text.chars()
                    .map(|ch| if ch.is_ascii() { 7.2 } else { 13. })
                    .sum::<f32>()
                    + other
            })
            .fold(if simple { 148. } else { 173.333 }, f32::max)
            .min(340.);
        let available_bottom = if matches!(placement, Placement::Beside(_)) {
            work.bottom
        } else {
            anchor.y
        };
        let height = (rows.iter().map(Item::height).sum::<f32>() + 2. * MENU_PADDING)
            .min(((available_bottom - work.top) as f32 / scale).max(40.));
        let width_px = (width * scale).round() as i32;
        let bounds = match placement {
            Placement::Beside(parent) => Some(submenu_bounds(
                work, parent, anchor.y, width_px,
                (height * scale).round() as i32, (SUBMENU_GAP * scale).round() as i32,
            )),
            _ => None,
        };
        let (width, height) = bounds.map_or((width, height), |r| (
            (r.right - r.left) as f32 / scale, (r.bottom - r.top) as f32 / scale,
        ));
        let mut popup = Popup::new(
            instance,
            w!("Pudding Rust Context Menu"),
            width,
            height,
            scale,
            tint,
        )?;
        if let Some(r) = radius {
            popup.set_radius(r);
        }
        if let Some(r) = bounds {
            popup.fade_in_place(POINT { x: r.left, y: r.top });
        } else {
            let mut top_anchor = anchor;
            if matches!(placement, Placement::AboveCenter) {
                top_anchor.x -= width_px / 2;
            }
            popup.place_above(top_anchor, work, false);
        }
        let mut view = Self {
            popup,
            rows,
            normal,
            heading,
            glyphs: HashMap::new(),
            icons: HashMap::new(),
            active: None,
            pressed: None,
            scroll: 0.,
            simple,
        };
        for (index, item) in view.rows.iter().enumerate() {
            if let Item::Row(row) = item {
                match &row.icon {
                    IconKind::Glyph(name) if !view.glyphs.contains_key(name) => {
                        if let Ok(glyph) = Glyph::from_dock_resource(&view.popup.canvas, name) {
                            view.glyphs.insert(name, glyph);
                        }
                    }
                    IconKind::File(path) => {
                        if let Some(icon) = shell::file_icon(path) {
                            view.icons.insert(index, icon);
                        }
                    }
                    IconKind::Entry(path, offset) => {
                        if let Some(icon) = shell::shortcut_icon(path, *offset) {
                            view.icons.insert(index, icon);
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(view)
    }

    pub fn labels(&self) -> Vec<&str> {
        self.rows
            .iter()
            .filter_map(|item| match item {
                Item::Row(row) => Some(row.label.as_str()),
                Item::Heading(title) => Some(title.as_str()),
                _ => None,
            })
            .collect()
    }

    pub fn hwnd(&self) -> HWND {
        self.popup.hwnd()
    }
    pub fn contains(&self, point: POINT) -> bool {
        self.popup.local(point).is_some()
    }
    pub fn tick(&mut self, now: std::time::Instant) -> Result<bool> {
        self.popup.tick(now)
    }
    pub fn begin_close(&mut self) {
        self.popup.begin_close();
    }
    pub fn is_closed(&self) -> bool {
        self.popup.is_closed()
    }

    pub fn press(&mut self, point: POINT) {
        self.active = self.hit(point);
        self.pressed = self.active;
    }

    pub fn release(&mut self, point: POINT) -> Option<Selection> {
        let pressed = self.pressed.take()?;
        (self.hit(point) == Some(pressed))
            .then(|| self.selection(pressed))
            .flatten()
    }

    pub fn selected(&self) -> Option<Selection> {
        self.selection(self.active?)
    }

    fn selection(&self, index: usize) -> Option<Selection> {
        let Item::Row(row) = self.rows.get(index)? else {
            return None;
        };
        if !row.submenu.is_empty() {
            let y = self.rows[..index].iter().map(Item::height).sum::<f32>() + MENU_PADDING
                - self.scroll;
            Some(Selection::Submenu(
                row.submenu.clone(),
                POINT {
                    x: self.popup.origin.x,
                    y: self.popup.origin.y + self.popup.pixel(y - MENU_PADDING).round() as i32,
                },
                self.popup.bounds(),
            ))
        } else {
            row.action.clone().map(Selection::Action)
        }
    }

    pub fn hover(&mut self, point: POINT) -> bool {
        let next = self.hit(point);
        let changed = self.active != next;
        self.active = next;
        changed
    }

    pub fn step(&mut self, step: i32) -> bool {
        let count = self.rows.len() as i32;
        if count == 0 {
            return false;
        }
        let start = self
            .active
            .map_or(if step > 0 { -1 } else { 0 }, |i| i as i32);
        for moved in 1..=count {
            let index = (start + step * moved).rem_euclid(count) as usize;
            if matches!(&self.rows[index], Item::Row(row) if row.action.is_some() || !row.submenu.is_empty())
            {
                self.active = Some(index);
                let top = self.rows[..index].iter().map(Item::height).sum::<f32>();
                let bottom = top + self.rows[index].height();
                self.scroll = if top < self.scroll {
                    top
                } else if bottom > self.scroll + self.popup.height - 2. * MENU_PADDING {
                    bottom - self.popup.height + 2. * MENU_PADDING
                } else {
                    self.scroll
                };
                return true;
            }
        }
        false
    }

    pub fn scroll(&mut self, clicks: i32) -> bool {
        let max = (self.rows.iter().map(Item::height).sum::<f32>() - self.popup.height
            + 2. * MENU_PADDING)
            .max(0.);
        let target = (self.scroll - clicks as f32 * 60.).clamp(0., max);
        let changed = self.scroll != target;
        self.scroll = target;
        changed
    }

    fn hit(&self, point: POINT) -> Option<usize> {
        let (_x, y) = self.popup.local(point)?;
        if y < MENU_PADDING || y > self.popup.height - MENU_PADDING {
            return None;
        }
        let position = y - MENU_PADDING + self.scroll;
        let mut bottom = 0.;
        self.rows.iter().position(|item| { bottom += item.height(); position < bottom })
            .filter(|&index| matches!(&self.rows[index], Item::Row(row) if row.action.is_some() || !row.submenu.is_empty()))
    }

    pub fn paint(&mut self, app_icon: impl Fn(&str) -> Option<HICON>) -> Result<()> {
        let p = &mut self.popup;
        p.surface()?;
        let p = &self.popup;
        let has_simple_check = self.simple
            && self
                .rows
                .iter()
                .any(|item| matches!(item, Item::Row(row) if row.checked));
        let draw_check = |cx_dip: f32, cy_dip: f32, col: [u8; 4]| {
            let cx = p.pixel(cx_dip);
            let cy = p.pixel(cy_dip);
            let s = p.pixel(1.45).max(1.3);
            let c = rgba_color(col);
            p.canvas
                .line([cx - p.pixel(3.5), cy + p.pixel(0.2)], [cx - p.pixel(1.0), cy + p.pixel(2.7)], s, c);
            p.canvas
                .line([cx - p.pixel(1.0), cy + p.pixel(2.7)], [cx + p.pixel(3.8), cy - p.pixel(2.5)], s, c);
        };
        let mut y = MENU_PADDING - self.scroll;
        let mut icon_pass = Vec::new();
        p.canvas
            .clip(p.rect([1., MENU_PADDING, p.width - 1., p.height - MENU_PADDING]));
        for (index, item) in self.rows.iter().enumerate() {
            let bottom = y + item.height();
            if bottom > MENU_PADDING && y < p.height - MENU_PADDING {
                match item {
                    Item::Separator => {
                        let ink = if p.light {
                            [0, 0, 0, 18]
                        } else {
                            [255, 255, 255, 22]
                        };
                        let mid = p.pixel(y + item.height() * 0.5).round() + 0.5;
                        p.canvas.line(
                            [p.pixel(14.), mid],
                            [p.pixel(p.width - 14.), mid],
                            1.,
                            rgba_color(ink),
                        );
                    }
                    Item::Heading(label) => p.text(
                        label,
                        [14., y + 2., p.width - 14., bottom],
                        p.muted(),
                        &self.heading,
                    ),
                    Item::Row(row) => {
                        let hover = self.active == Some(index);
                        let enabled = row.action.is_some() || !row.submenu.is_empty();
                        let ink = if !enabled {
                            p.muted()
                        } else if hover && row.danger {
                            if p.light {
                                [220, 38, 38, 255]
                            } else {
                                [252, 165, 165, 255]
                            }
                        } else {
                            p.ink()
                        };
                        let mid_y = (y + bottom) * 0.5;
                        if !hover && row.checked && self.simple {
                            let pill = [6., y + 1., p.width - 6., bottom - 1.];
                            p.tile(
                                pill,
                                9.,
                                [
                                    if p.light { 0 } else { 255 },
                                    if p.light { 0 } else { 255 },
                                    if p.light { 0 } else { 255 },
                                    if p.light { 12 } else { 18 },
                                ],
                            );
                        }
                        if hover {
                            let mut bg = if row.danger {
                                [239, 68, 68, if p.light { 30 } else { 42 }]
                            } else {
                                p.hover()
                            };
                            if self.pressed == Some(index) {
                                bg[3] = bg[3].saturating_add(18);
                            }
                            let pill = [6., y + 1., p.width - 6., bottom - 1.];
                            p.tile(pill, 9., bg);
                            let rim = if row.danger {
                                [248, 113, 113, 48]
                            } else if p.light {
                                [0, 0, 0, 14]
                            } else {
                                [255, 255, 255, 24]
                            };
                            p.canvas.stroke(
                                p.rect([pill[0] + 0.5, pill[1] + 0.5, pill[2] - 0.5, pill[3] - 0.5]),
                                p.pixel(8.5),
                                1.,
                                rgba_color(rim),
                            );
                        }
                        let label_x = if self.simple {
                            if has_simple_check { 34. } else { 15. }
                        } else {
                            42.
                        };
                        let right_pad = if !row.submenu.is_empty() || (!self.simple && row.checked) {
                            28.
                        } else {
                            14.
                        };
                        p.text(
                            &row.label,
                            [label_x, y, p.width - right_pad, bottom],
                            ink,
                            &self.normal,
                        );
                        let check_color = if p.light {
                            [200, 122, 24, 245]
                        } else {
                            [244, 179, 80, 245]
                        };
                        if row.checked {
                            if self.simple {
                                draw_check(19., mid_y, check_color);
                            } else {
                                draw_check(p.width - 17., mid_y, check_color);
                            }
                        }
                        if !row.submenu.is_empty() {
                            let cx = p.pixel(p.width - 15.);
                            let cy = p.pixel(mid_y);
                            let dx = p.pixel(2.2);
                            let dy = p.pixel(3.6);
                            let stroke = p.pixel(1.35).max(1.25);
                            let arrow =
                                rgba_color([ink[0], ink[1], ink[2], if hover { 235 } else { 150 }]);
                            p.canvas.line([cx - dx, cy - dy], [cx + dx, cy], stroke, arrow);
                            p.canvas.line([cx + dx, cy], [cx - dx, cy + dy], stroke, arrow);
                        }
                        if let IconKind::Glyph(name) = row.icon
                            && let Some(glyph) = self.glyphs.get(name)
                        {
                            glyph.draw(
                                &p.canvas,
                                [p.pixel(24.), p.pixel(mid_y)],
                                p.pixel(12.2),
                                rgba_color(ink),
                                p.pixel(1.2),
                            );
                        } else if y >= 3. && bottom <= p.height - 3. {
                            let handle = match &row.icon {
                                IconKind::App(id) => app_icon(id),
                                IconKind::File(_) | IconKind::Entry(..) => {
                                    self.icons.get(&index).map(|icon| icon.0)
                                }
                                _ => None,
                            };
                            if let Some(handle) = handle {
                                icon_pass.push((handle, mid_y - 7.5));
                            }
                        }
                    }
                }
            }
            y = bottom;
        }
        p.canvas.unclip();
        p.canvas.finish()?;
        for (icon, y) in icon_pass {
            p.canvas.icon(
                icon,
                p.pixel(16.5).round() as i32,
                p.pixel(y).round() as i32,
                p.pixel(15.).round() as i32,
            );
        }
        self.popup.show()
    }
}

impl Item {
    fn height(&self) -> f32 {
        match self {
            Self::Separator => 11.,
            Self::Heading(_) => 24.,
            Self::Row(_) => 32.,
        }
    }
}
