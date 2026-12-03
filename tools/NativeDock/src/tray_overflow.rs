use crate::{
    app_runtime::TRAY_TOOLTIP,
    desktop::WindowMask,
    graphics::CroppedIcon,
    media_control,
    popup::{self, Popup},
    shell::{self, Icon, Tile},
    shell_actions,
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HWND, POINT, RECT},
        Graphics::DirectWrite::{
            DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER,
            IDWriteTextFormat,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, RegCloseKey, RegEnumKeyExW,
                RegGetValueW, RegOpenKeyExW, RRF_RT_REG_SZ,
            },
            Variant::VARIANT,
        },
        UI::{
            Accessibility::*,
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
                SendInput, VIRTUAL_KEY, VK_APPS,
            },
            WindowsAndMessaging::{
                FindWindowW, IsWindowVisible, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE,
                SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos,
            },
        },
    },
    core::{Interface, PCWSTR, PWSTR, Result, w},
};

struct TrayEntry {
    raw_name: String,
    display_name: String,
    exe_path: Option<String>,
}

pub enum Action {
    LeftClick(String),
    RightClick(String),
}

enum TrayIcon {
    Artwork(CroppedIcon),
    Native(Icon),
}

pub struct Panel {
    popup: Popup,
    entries: Vec<TrayEntry>,
    icons: HashMap<usize, TrayIcon>,
    title_font: IDWriteTextFormat,
    empty_font: IDWriteTextFormat,
    badge_font: IDWriteTextFormat,
    hovered: Option<usize>,
    pressed: Option<usize>,
    cells: Vec<[f32; 4]>,
}

const COLS: usize = 4;
const CELL_W: f32 = 48.;
const CELL_H: f32 = 46.;
const ICON_SIZE: f32 = 22.;
const ICON_MAX_SIZE: f32 = 24.;
const ICON_INK_SIZE: f32 = 20.;
const GAP: f32 = 6.;
const PAD_X: f32 = 11.;
const HEADER_H: f32 = 34.;
const BOTTOM_PADDING: f32 = 10.;
const PANEL_W: f32 = PAD_X * 2. + COLS as f32 * CELL_W + (COLS - 1) as f32 * GAP;
const CLOUD_MUSIC_TRAY_NAME: &str = "网易云音乐";

impl Panel {
    pub fn open(
        instance: windows::Win32::Foundation::HINSTANCE,
        anchor: POINT,
        work: RECT,
        scale: f32,
        light: bool,
        tint: [u8; 4],
        hints: &[(String, String)],
        visible: &DockApps,
    ) -> Result<Self> {
        let entries = list_entries(hints, visible);
        let rows = entries.len().max(1).div_ceil(COLS).min(5);
        let grid_h = if entries.is_empty() {
            48.
        } else {
            rows as f32 * CELL_H + (rows - 1) as f32 * GAP
        };
        let height = HEADER_H + grid_h + BOTTOM_PADDING;
        let mut popup = Popup::new(
            instance,
            w!("Pudding Rust Tray Overflow"),
            PANEL_W,
            height,
            scale,
            light,
            Some(tint),
        )?;
        popup.place_above(anchor, work, false);
        let title_font = popup::font(12.5, scale, DWRITE_FONT_WEIGHT_MEDIUM)?;
        let empty_font = popup::font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        let badge_font = popup::font(13., scale, DWRITE_FONT_WEIGHT_MEDIUM)?;
        unsafe { badge_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
        let mut icons = HashMap::new();
        for (i, entry) in entries.iter().take(COLS * 5).enumerate() {
            if let Some(path) = &entry.exe_path
                && let Some(icon) = shell::file_icon(path)
            {
                let artwork = match popup.canvas.cropped_icon_bitmap(icon.0) {
                    Ok(bitmap) => TrayIcon::Artwork(bitmap),
                    Err(_) => TrayIcon::Native(icon),
                };
                icons.insert(i, artwork);
            }
        }
        let mut panel = Self {
            popup,
            entries,
            icons,
            title_font,
            empty_font,
            badge_font,
            hovered: None,
            pressed: None,
            cells: Vec::new(),
        };
        panel.paint()?;
        Ok(panel)
    }

    pub fn hwnd(&self) -> HWND {
        self.popup.hwnd()
    }

    pub fn contains(&self, point: POINT) -> bool {
        self.popup.local(point).is_some()
    }

    pub fn tick(&mut self, now: Instant) -> Result<bool> {
        self.popup.tick(now)
    }

    pub fn begin_close(&mut self) {
        self.popup.begin_close();
    }

    pub fn is_closed(&self) -> bool {
        self.popup.is_closed()
    }

    fn hit(&self, point: POINT) -> Option<usize> {
        let (x, y) = self.popup.local(point)?;
        self.cells
            .iter()
            .position(|bounds| x >= bounds[0] && x < bounds[2] && y >= bounds[1] && y < bounds[3])
    }

    pub fn hover(&mut self, point: POINT) -> Result<()> {
        let next = self.hit(point);
        if next != self.hovered {
            self.hovered = next;
            self.paint()?;
        }
        Ok(())
    }

    pub fn down(&mut self, point: POINT) -> Result<()> {
        let hit = self.hit(point);
        self.hovered = hit;
        self.pressed = hit;
        self.paint()
    }

    pub fn release(&mut self, point: POINT, right_click: bool) -> Option<Action> {
        let pressed = self.pressed.take();
        let hit = self.hit(point);
        if !right_click && hit != pressed {
            let _ = self.paint();
            return None;
        }
        let name = self.entries.get(hit?)?.raw_name.clone();
        if right_click {
            Some(Action::RightClick(name))
        } else {
            Some(Action::LeftClick(name))
        }
    }

    pub fn paint(&mut self) -> Result<()> {
        self.cells.clear();
        self.popup.surface()?;
        let p = &self.popup;
        let ink = p.ink();
        let muted = p.muted();
        let shade = if p.light { 0 } else { 255 };

        p.text(
            "系统托盘",
            [PAD_X + 2., 10., PANEL_W - PAD_X, 28.],
            ink,
            &self.title_font,
        );

        let mut icon_pass = Vec::new();
        if self.entries.is_empty() {
            p.text(
                "暂无其他托盘应用",
                [PAD_X, HEADER_H + 8., PANEL_W - PAD_X, HEADER_H + 38.],
                muted,
                &self.empty_font,
            );
        } else {
            for (index, entry) in self.entries.iter().take(COLS * 5).enumerate() {
                let col = index % COLS;
                let row = index / COLS;
                let x = PAD_X + col as f32 * (CELL_W + GAP);
                let y = HEADER_H + row as f32 * (CELL_H + GAP);
                let rect = [x, y, x + CELL_W, y + CELL_H];
                let bg = if self.pressed == Some(index) {
                    [shade, shade, shade, if p.light { 34 } else { 42 }]
                } else if self.hovered == Some(index) {
                    [shade, shade, shade, if p.light { 20 } else { 28 }]
                } else {
                    [shade, shade, shade, if p.light { 8 } else { 11 }]
                };
                p.tile(rect, 9., bg);
                let center = [x + CELL_W / 2., y + CELL_H / 2.];
                let badge = centered_bounds(center, [ICON_SIZE; 2]);
                match self.icons.get(&index) {
                    Some(TrayIcon::Artwork(image)) => {
                        let size = unsafe { image.bitmap.GetPixelSize() };
                        let width = size.width as f32;
                        let height = size.height as f32;
                        let longest = width.max(height);
                        // A small lift for sparse artwork keeps it legible beside solid icons.
                        let scale = (ICON_INK_SIZE / image.ink_area.sqrt())
                            .clamp(ICON_SIZE / longest, ICON_MAX_SIZE / longest);
                        let bounds = centered_bounds(center, [width * scale, height * scale]);
                        p.canvas
                            .bitmap(&image.bitmap, bounds.map(|value| p.pixel(value)));
                    }
                    Some(TrayIcon::Native(icon)) => icon_pass.push((icon.0, badge[0], badge[1])),
                    None => {
                        let initial = entry
                            .display_name
                            .chars()
                            .next()
                            .map(|c| c.to_uppercase().to_string())
                            .unwrap_or_else(|| "•".into());
                        p.tile(
                            badge,
                            ICON_SIZE / 2.,
                            [shade, shade, shade, if p.light { 16 } else { 22 }],
                        );
                        p.text(&initial, badge, ink, &self.badge_font);
                    }
                }
                self.cells.push(rect);
            }
        }

        p.canvas.finish()?;
        for (hicon, x, y) in icon_pass {
            p.canvas.icon(
                hicon,
                p.pixel(x).round() as i32,
                p.pixel(y).round() as i32,
                p.pixel(ICON_SIZE).round() as i32,
            );
        }
        self.popup.show()
    }
}

fn centered_bounds([cx, cy]: [f32; 2], [width, height]: [f32; 2]) -> [f32; 4] {
    let (half_w, half_h) = (width / 2., height / 2.);
    [cx - half_w, cy - half_h, cx + half_w, cy + half_h]
}

fn clean_tooltip(raw: &str) -> String {
    let first_line = raw
        .split(['\r', '\n'])
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("");
    first_line.trim_end_matches('#').trim().to_string()
}

fn executable_key(path: &str) -> Option<String> {
    let path = path.trim().replace('/', "\\").to_lowercase();
    let path = path.strip_prefix("shell:appsfolder\\").unwrap_or(&path);
    let normalized = if let Some(unc) = path.strip_prefix(r"\\?\unc\") {
        format!(r"\\{unc}")
    } else {
        path.strip_prefix(r"\\?\")
            .filter(|absolute| absolute.as_bytes().get(1) == Some(&b':'))
            .unwrap_or(path)
            .to_owned()
    };
    let path = Path::new(&normalized);
    (path.is_absolute() && path.extension().is_some_and(|extension| extension == "exe"))
        .then_some(normalized)
}

#[derive(Default)]
pub(crate) struct DockApps {
    executables: HashSet<String>,
    names: HashSet<String>,
}

impl DockApps {
    pub(crate) fn visible(tiles: &[Tile]) -> Self {
        let mut apps = Self::default();
        for tile in tiles {
            let app = &tile.app;
            match app.id.as_str() {
                shell::SETTINGS_ID => {
                    apps.names.extend(["pudding".into(), TRAY_TOOLTIP.to_lowercase()]);
                    if let Ok(exe) = std::env::current_exe()
                        && let Some(key) = exe.to_str().and_then(executable_key)
                    {
                        apps.executables.insert(key);
                    }
                }
                shell::RECYCLE_ID | shell::OVERFLOW_ID => {}
                _ => {
                    apps.names.insert(clean_tooltip(&app.name).to_lowercase());
                    // Explorer's shell process also owns system controls that are not File Explorer.
                    if !app.id.eq_ignore_ascii_case("Microsoft.Windows.Explorer") {
                        let paths = [
                            app.image_path.as_deref(),
                            Some(app.launch_item.as_str()),
                            Some(app.id.as_str()),
                        ]
                        .into_iter()
                        .flatten()
                        .chain(tile.windows.iter().filter_map(|window| window.image.as_deref()));
                        apps.executables.extend(paths.filter_map(executable_key));
                    }
                }
            }
        }
        apps
    }

    pub(crate) fn add_player_labels(
        &mut self,
        executable: &str,
        caption: &str,
        track: Option<(&str, &str)>,
    ) {
        if !executable_key(executable).is_some_and(|path| self.executables.contains(&path)) {
            return;
        }

        let caption = clean_tooltip(caption);
        if !caption.is_empty() {
            self.names.insert(caption.to_lowercase());
        }
        if let Some((title, artist)) = track {
            let title = clean_tooltip(title).to_lowercase();
            let artist = clean_tooltip(artist).to_lowercase();
            if !title.is_empty() {
                if !artist.is_empty() {
                    self.names.insert(format!("{title} - {artist}"));
                }
                self.names.insert(title);
            }
        }
    }

    fn contains(&self, display_name: &str, registry: &[(String, String)]) -> bool {
        let name = display_name.to_lowercase();
        if name.is_empty() {
            return false;
        }
        if display_name.eq_ignore_ascii_case(TRAY_TOOLTIP) {
            return self.names.contains(&name);
        }
        let exact_paths = registry
            .iter()
            .filter(|(tooltip, _)| clean_tooltip(tooltip).to_lowercase() == name)
            .filter_map(|(_, path)| executable_key(path));
        if let Some(visible) = self.includes_registered_paths(exact_paths) {
            return visible;
        }
        // Cloud Music prefixes the live song tooltip with its registered app name.
        if name
            .strip_prefix(CLOUD_MUSIC_TRAY_NAME)
            .is_some_and(|suffix| suffix.starts_with(char::is_whitespace))
        {
            let player_paths = registry
                .iter()
                .filter(|(tooltip, path)| {
                    clean_tooltip(tooltip) == CLOUD_MUSIC_TRAY_NAME && media_control::is_netease(path)
                })
                .filter_map(|(_, path)| executable_key(path));
            if let Some(visible) = self.includes_registered_paths(player_paths) {
                return visible;
            }
        }
        self.names.contains(&name)
    }

    fn includes_registered_paths(&self, mut paths: impl Iterator<Item = String>) -> Option<bool> {
        let path = paths.next()?;
        Some(self.executables.contains(&path) && paths.all(|other| other == path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{appearance::App, shell::Indicator};

    fn tile(id: &str, title: &str, path: &str) -> Tile {
        Tile {
            app: App::new(id, title, path),
            windows: Vec::new(),
            indicator: Indicator::Background,
        }
    }

    #[test]
    fn tray_excludes_exact_dock_matches_and_keeps_unrelated_entries() {
        let visible = DockApps::visible(&[tile("app.id", "聊天", r"C:\Apps\Chat.exe")]);
        let registry = [
            ("聊天后台\n已连接".into(), r"\\?\c:\APPS\CHAT.EXE".into()),
            ("聊天".into(), r"D:\Tools\Chat.exe".into()),
        ];
        assert!(visible.contains("聊天后台", &registry));
        assert!(!visible.contains("聊天", &registry));
        assert!(visible.contains("聊天", &[]));
        assert!(!visible.contains("聊天助手", &[]));
        assert!(!visible.contains("", &[]));
    }

    #[test]
    fn tray_keeps_ambiguous_rows_and_hides_puddings_own_entry() {
        let visible = DockApps::visible(&[
            tile("app.id", "聊天", r"C:\Apps\Chat.exe"),
            tile(shell::SETTINGS_ID, "Pudding · Dock 设置", ""),
            tile(shell::OVERFLOW_ID, "更多应用", ""),
        ]);
        let registry = [
            ("聊天".into(), r"C:\Apps\Chat.exe".into()),
            ("聊天".into(), r"D:\Tools\Chat.exe".into()),
            (TRAY_TOOLTIP.into(), r"C:\Previous\Pudding.exe".into()),
        ];
        assert!(!visible.contains("聊天", &registry));
        assert!(visible.contains(TRAY_TOOLTIP, &registry));
        assert!(!visible.contains("更多应用", &[]));
    }

    #[test]
    fn tray_filters_live_player_titles_only_for_the_visible_executable() {
        let path = r"D:\Program Files\NetEase\CloudMusic\cloudmusic.exe";
        let mut visible = DockApps::visible(&[tile("music", "网易云音乐", path)]);
        let registry = [("网易云音乐".into(), path.into())];
        visible.add_player_labels(path, "Valley - 第六回声", Some(("Valley", "第六回声")));

        assert!(visible.contains("Valley - 第六回声", &registry));
        assert!(visible.contains("Valley", &registry));
        assert!(!visible.contains("第六回声", &registry));
        assert!(!visible.contains("Valley Mixer", &registry));
        let other_app = [("Valley".into(), r"C:\Tools\Valley.exe".into())];
        assert!(!visible.contains("Valley", &other_app));

        let mut unlisted = DockApps::default();
        unlisted.add_player_labels(path, "Valley - 第六回声", Some(("Valley", "第六回声")));
        assert!(!unlisted.contains("Valley - 第六回声", &registry));
    }

    #[test]
    fn tray_matches_the_cloud_music_application_prefix_in_live_playback_tooltips() {
        let path = r"D:\Program Files\NetEase\CloudMusic\cloudmusic.exe";
        let visible = DockApps::visible(&[tile("music", "网易云音乐", path)]);
        let registry = [("网易云音乐".into(), path.into())];
        let label = "网易云音乐 恢弘的大梦 - 鲸鱼马戏团";
        assert!(visible.contains(label, &registry));
        assert!(!visible.contains("网易云音乐助手", &registry));
        assert!(!visible.contains(label, &[]));
        assert!(!DockApps::default().contains(label, &registry));

        let conflicting_registry = [
            registry[0].clone(),
            (label.into(), r"C:\Tools\Other.exe".into()),
        ];
        assert!(!visible.contains(label, &conflicting_registry));
    }
}

fn expand_known_folder(path: &str) -> String {
    let trimmed = path.trim();
    if let Some((guid, rest)) = trimmed
        .strip_prefix('{')
        .and_then(|s| s.split_once("}\\"))
    {
        let upper = guid.to_ascii_uppercase();
        let base = match upper.as_str() {
            "6D809377-6AF0-444B-8957-A3773F02200E" | "905E63B6-C1BF-494E-B29C-65B732D3D21A" => {
                std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into())
            }
            "7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E" => std::env::var("ProgramFiles(x86)")
                .unwrap_or_else(|_| r"C:\Program Files (x86)".into()),
            "1AC14E77-02E7-4E5D-B744-2EB1AE5198B7" => {
                let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
                format!(r"{root}\System32")
            }
            "F38BF404-1D43-42F2-9305-67DE0B28FC23" => {
                std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())
            }
            "F1B32785-6FBA-4FCF-9D55-7B8E7F157091" => {
                std::env::var("LOCALAPPDATA").unwrap_or_default()
            }
            "3EB685DB-65F9-4CF6-A03A-E3EF65729F3D" => {
                std::env::var("APPDATA").unwrap_or_default()
            }
            _ => String::new(),
        };
        if !base.is_empty() {
            return format!(r"{base}\{rest}");
        }
    }
    trimmed.to_string()
}

fn registry_tray_paths() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut root = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Control Panel\\NotifyIconSettings"),
            Some(0),
            KEY_READ,
            &mut root,
        )
    } != ERROR_SUCCESS
    {
        return out;
    }
    let mut index = 0u32;
    let mut name_buf = [0u16; 128];
    loop {
        let mut len = name_buf.len() as u32;
        if unsafe {
            RegEnumKeyExW(
                root,
                index,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        } != ERROR_SUCCESS
        {
            break;
        }
        index += 1;
        let sub_name = &name_buf[..len as usize];
        let mut sub_z: Vec<u16> = sub_name.to_vec();
        sub_z.push(0);
        let mut sub = HKEY::default();
        if unsafe { RegOpenKeyExW(root, PCWSTR(sub_z.as_ptr()), Some(0), KEY_READ, &mut sub) }
            != ERROR_SUCCESS
        {
            continue;
        }
        let read_str = |value: PCWSTR| -> Option<String> {
            let mut buf = [0u16; 512];
            let mut bytes = (buf.len() * 2) as u32;
            let mut kind = REG_SZ;
            if unsafe {
                RegGetValueW(
                    sub,
                    None,
                    value,
                    RRF_RT_REG_SZ,
                    Some(&mut kind),
                    Some(buf.as_mut_ptr().cast()),
                    Some(&mut bytes),
                )
            } == ERROR_SUCCESS
                && bytes >= 2
            {
                let chars = (bytes as usize / 2).saturating_sub(1);
                let s = String::from_utf16_lossy(&buf[..chars]).trim().to_string();
                (!s.is_empty()).then_some(s)
            } else {
                None
            }
        };
        let exe = read_str(w!("ExecutablePath")).map(|p| expand_known_folder(&p));
        let tip = read_str(w!("InitialTooltip")).unwrap_or_default();
        let _ = unsafe { RegCloseKey(sub) };
        if let Some(exe) = exe
            && Path::new(&exe).exists()
        {
            out.push((tip, exe));
        }
    }
    let _ = unsafe { RegCloseKey(root) };
    out
}

fn match_exe(label: &str, reg: &[(String, String)], hints: &[(String, String)]) -> Option<String> {
    let lower = label.to_lowercase();
    // 1. Exact or prefix match against Windows 11 NotifyIconSettings tooltips
    if let Some((_, exe)) = reg.iter().find(|(tip, _)| {
        !tip.is_empty()
            && (tip.eq_ignore_ascii_case(label)
                || lower.starts_with(&tip.to_lowercase())
                || tip.to_lowercase().starts_with(&lower))
    }) {
        return Some(exe.clone());
    }
    // 2. Match against Dock known apps/pins (name or exe stem)
    if let Some((_, exe)) = hints.iter().find(|(name, exe)| {
        let nl = name.to_lowercase();
        let stem = Path::new(exe)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        (!nl.is_empty() && (lower.contains(&nl) || nl.contains(&lower)))
            || (stem.len() >= 3 && lower.contains(&stem))
    }) {
        return Some(exe.clone());
    }
    // 3. Match exe stem or parent folder from registry entries
    if let Some((_, exe)) = reg.iter().find(|(_, exe)| {
        let stem = Path::new(exe)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        let parent = Path::new(exe)
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        (stem.len() >= 3 && lower.contains(&stem))
            || (parent.len() >= 3 && lower.contains(&parent))
    }) {
        return Some(exe.clone());
    }
    None
}

fn with_automation<T>(f: impl FnOnce(&IUIAutomation) -> Option<T>) -> Option<T> {
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = (|| {
        let automation: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok()?;
        if let Ok(timed) = automation.cast::<IUIAutomation2>() {
            let _ = unsafe { timed.SetConnectionTimeout(200) };
            let _ = unsafe { timed.SetTransactionTimeout(200) };
        }
        f(&automation)
    })();
    if initialized {
        unsafe { CoUninitialize() };
    }
    result
}

fn tray_roots() -> Vec<HWND> {
    let mut roots = Vec::new();
    for class in [
        w!("Shell_TrayWnd"),
        w!("TopLevelWindowForOverflowXamlIsland"),
        w!("NotifyIconOverflowWindow"),
    ] {
        if let Ok(hwnd) = unsafe { FindWindowW(class, None) }
            && !hwnd.0.is_null()
        {
            roots.push(hwnd);
        }
    }
    roots
}

struct TrayBridge {
    bar: HWND,
    _mask: WindowMask,
}

impl TrayBridge {
    fn acquire(no_activate: bool) -> Option<Self> {
        let bar = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()?;
        if bar.0.is_null() || unsafe { IsWindowVisible(bar).as_bool() } {
            return None;
        }
        // Keep the hidden taskbar 100% transparent and click-through while
        // letting Windows 11's XAML island expose its tray UIA tree.
        let mask = WindowMask::begin(bar, no_activate)?;
        let flags = SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW;
        if unsafe { SetWindowPos(bar, None, 0, 0, 0, 0, flags) }.is_err() {
            return None;
        }
        Some(Self { bar, _mask: mask })
    }
}

impl Drop for TrayBridge {
    fn drop(&mut self) {
        // Hide before restoring opacity (when _mask drops) to avoid flashing.
        let flags = SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW;
        let _ = unsafe { SetWindowPos(self.bar, None, 0, 0, 0, 0, flags) };
    }
}

fn collect_tray_names(automation: &IUIAutomation, require_enabled: bool) -> Vec<String> {
    let Ok(condition) = (unsafe {
        automation.CreatePropertyCondition(
            UIA_AutomationIdPropertyId,
            &VARIANT::from("NotifyItemIcon"),
        )
    }) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut names = Vec::new();
    for hwnd in tray_roots() {
        let Ok(root) = (unsafe { automation.ElementFromHandle(hwnd) }) else {
            continue;
        };
        let Ok(elements) = (unsafe { root.FindAll(TreeScope_Descendants, &condition) }) else {
            continue;
        };
        let count = unsafe { elements.Length() }.unwrap_or(0);
        for index in 0..count {
            let Ok(item) = (unsafe { elements.GetElement(index) }) else {
                continue;
            };
            if require_enabled
                && unsafe { item.CurrentIsEnabled() }.is_ok_and(|enabled| !enabled.as_bool())
            {
                continue;
            }
            let Ok(name) = (unsafe { item.CurrentName() }) else {
                continue;
            };
            let label = name.to_string();
            let trimmed = label.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_lowercase()) {
                names.push(trimmed.to_string());
            }
        }
    }
    names
}

fn list_entries(hints: &[(String, String)], visible: &DockApps) -> Vec<TrayEntry> {
    let bridge = TrayBridge::acquire(true);
    let attempts = if bridge.is_some() { 5 } else { 1 };
    let names = with_automation(|automation| {
        for attempt in 0..attempts {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(35));
            }
            let names = collect_tray_names(automation, true);
            if !names.is_empty() {
                return Some(names);
            }
        }
        let fallback = collect_tray_names(automation, false);
        Some(fallback)
    })
    .unwrap_or_default();
    drop(bridge);

    let reg = registry_tray_paths();
    names
        .into_iter()
        .filter_map(|raw_name| {
            let display_name = clean_tooltip(&raw_name);
            if visible.contains(&display_name, &reg) {
                return None;
            }
            let exe_path = match_exe(&display_name, &reg, hints);
            Some(TrayEntry {
                raw_name,
                display_name,
                exe_path,
            })
        })
        .collect()
}

fn find_item(automation: &IUIAutomation, target: &str) -> Option<IUIAutomationElement> {
    let condition = unsafe {
        automation.CreatePropertyCondition(
            UIA_AutomationIdPropertyId,
            &VARIANT::from("NotifyItemIcon"),
        )
    }
    .ok()?;
    for hwnd in tray_roots() {
        let Ok(root) = (unsafe { automation.ElementFromHandle(hwnd) }) else {
            continue;
        };
        let Ok(elements) = (unsafe { root.FindAll(TreeScope_Descendants, &condition) }) else {
            continue;
        };
        let count = unsafe { elements.Length() }.unwrap_or(0);
        for index in 0..count {
            let Ok(item) = (unsafe { elements.GetElement(index) }) else {
                continue;
            };
            let Ok(name) = (unsafe { item.CurrentName() }) else {
                continue;
            };
            if name.to_string().trim().eq_ignore_ascii_case(target) {
                return Some(item);
            }
        }
    }
    None
}

fn find_item_retry(
    automation: &IUIAutomation,
    target: &str,
    bridged: bool,
) -> Option<IUIAutomationElement> {
    let attempts = if bridged { 4 } else { 1 };
    for attempt in 0..attempts {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(35));
        }
        if let Some(item) = find_item(automation, target) {
            return Some(item);
        }
    }
    None
}

pub fn invoke_icon(target: &str) -> bool {
    let bridge = TrayBridge::acquire(true);
    let bridged = bridge.is_some();
    let ok = with_automation(|automation| {
        let item = find_item_retry(automation, target, bridged)?;
        if let Ok(pattern) =
            unsafe { item.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) }
        {
            return Some(unsafe { pattern.Invoke() }.is_ok());
        }
        Some(false)
    })
    .unwrap_or(false);
    if bridged && ok {
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(bridge);
    ok
}

pub fn context_icon(target: &str) -> bool {
    let bridge = TrayBridge::acquire(false);
    let bridged = bridge.is_some();
    let ok = with_automation(|automation| {
        let item = find_item_retry(automation, target, bridged)?;
        if unsafe { item.SetFocus() }.is_ok() {
            std::thread::sleep(Duration::from_millis(30));
            let key = |up: bool| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(VK_APPS.0),
                        dwFlags: if up {
                            KEYEVENTF_KEYUP
                        } else {
                            KEYBD_EVENT_FLAGS(0)
                        },
                        ..Default::default()
                    },
                },
            };
            let seq = [key(false), key(true)];
            let sent = unsafe { SendInput(&seq, std::mem::size_of::<INPUT>() as i32) };
            return Some(sent == 2);
        }
        Some(false)
    })
    .unwrap_or(false);
    if bridged && ok {
        std::thread::sleep(Duration::from_millis(160));
    }
    drop(bridge);
    ok
}

fn native_overflow_visible() -> bool {
    for class in [
        w!("TopLevelWindowForOverflowXamlIsland"),
        w!("NotifyIconOverflowWindow"),
    ] {
        if let Ok(hwnd) = unsafe { FindWindowW(class, None) }
            && !hwnd.0.is_null()
            && unsafe { IsWindowVisible(hwnd).as_bool() }
        {
            return true;
        }
    }
    false
}

pub fn open_native_overflow() -> bool {
    let bridge = TrayBridge::acquire(false);
    let bridged = bridge.is_some();
    let attempts = if bridged { 4 } else { 1 };
    let invoked = with_automation(|automation| {
        let hwnd = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()?;
        let root = unsafe { automation.ElementFromHandle(hwnd) }.ok()?;
        for attempt in 0..attempts {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(35));
            }
            for id in ["SystemTrayIcon", "NotifyIconOverflowButton"] {
                let Ok(condition) = (unsafe {
                    automation
                        .CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(id))
                }) else {
                    continue;
                };
                let Ok(elements) = (unsafe { root.FindAll(TreeScope_Descendants, &condition) })
                else {
                    continue;
                };
                let count = unsafe { elements.Length() }.unwrap_or(0);
                for index in 0..count {
                    let Ok(item) = (unsafe { elements.GetElement(index) }) else {
                        continue;
                    };
                    let Ok(name) = (unsafe { item.CurrentName() }) else {
                        continue;
                    };
                    let label = name.to_string();
                    let is_chevron = id == "NotifyIconOverflowButton"
                        || label.contains("隐藏的图标")
                        || label.to_ascii_lowercase().contains("hidden icons");
                    if is_chevron
                        && let Ok(pattern) = unsafe {
                            item.GetCurrentPatternAs::<IUIAutomationInvokePattern>(
                                UIA_InvokePatternId,
                            )
                        }
                    {
                        return Some(unsafe { pattern.Invoke() }.is_ok());
                    }
                }
            }
        }
        Some(false)
    })
    .unwrap_or(false);
    let ok = invoked || shell_actions::windows_shortcut(b'B'.into());
    if bridged && ok {
        let wait_open = Instant::now();
        while wait_open.elapsed() < Duration::from_millis(800) && !native_overflow_visible() {
            std::thread::sleep(Duration::from_millis(40));
        }
        let hold = Instant::now();
        while hold.elapsed() < Duration::from_secs(30) && native_overflow_visible() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    drop(bridge);
    ok
}
