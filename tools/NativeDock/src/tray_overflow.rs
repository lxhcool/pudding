use crate::{
    desktop::WindowMask,
    popup::{self, Popup},
    shell::{self, Icon},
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

#[derive(Clone, Debug)]
pub struct TrayEntry {
    pub raw_name: String,
    pub display_name: String,
    pub exe_path: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Icon(usize),
    Native,
}

pub enum Action {
    LeftClick(String),
    RightClick(String),
    OpenNative,
}

pub struct Panel {
    popup: Popup,
    entries: Vec<TrayEntry>,
    icons: HashMap<usize, Icon>,
    title_font: IDWriteTextFormat,
    hint_font: IDWriteTextFormat,
    badge_font: IDWriteTextFormat,
    native_font: IDWriteTextFormat,
    hovered: Option<Hit>,
    pressed: Option<Hit>,
    cells: Vec<([f32; 4], Hit)>,
}

const COLS: usize = 4;
const CELL_W: f32 = 48.;
const CELL_H: f32 = 46.;
const GAP: f32 = 6.;
const PAD_X: f32 = 11.;
const HEADER_H: f32 = 34.;
const FOOTER_H: f32 = 32.;
const PANEL_W: f32 = PAD_X * 2. + COLS as f32 * CELL_W + (COLS - 1) as f32 * GAP;

impl Panel {
    pub fn open(
        instance: windows::Win32::Foundation::HINSTANCE,
        anchor: POINT,
        work: RECT,
        scale: f32,
        light: bool,
        tint: [u8; 4],
        hints: &[(String, String)],
    ) -> Result<Self> {
        let entries = list_entries(hints);
        let rows = entries.len().max(1).div_ceil(COLS).min(5);
        let grid_h = if entries.is_empty() {
            48.
        } else {
            rows as f32 * CELL_H + (rows - 1) as f32 * GAP
        };
        let height = HEADER_H + grid_h + 10. + FOOTER_H;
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
        let hint_font = popup::font(11.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        let badge_font = popup::font(13., scale, DWRITE_FONT_WEIGHT_MEDIUM)?;
        let native_font = popup::font(11., scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        unsafe {
            badge_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            native_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        }
        let mut icons = HashMap::new();
        for (i, entry) in entries.iter().enumerate() {
            if let Some(path) = &entry.exe_path
                && let Some(icon) = shell::file_icon(path)
            {
                icons.insert(i, icon);
            }
        }
        let mut panel = Self {
            popup,
            entries,
            icons,
            title_font,
            hint_font,
            badge_font,
            native_font,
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

    fn hit(&self, point: POINT) -> Option<Hit> {
        let (x, y) = self.popup.local(point)?;
        self.cells
            .iter()
            .find(|(b, _)| x >= b[0] && x < b[2] && y >= b[1] && y < b[3])
            .map(|(_, h)| *h)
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
        match hit? {
            Hit::Native => Some(Action::OpenNative),
            Hit::Icon(i) => {
                let name = self.entries.get(i)?.raw_name.clone();
                if right_click {
                    Some(Action::RightClick(name))
                } else {
                    Some(Action::LeftClick(name))
                }
            }
        }
    }

    pub fn paint(&mut self) -> Result<()> {
        self.cells.clear();
        self.popup.surface()?;
        let p = &self.popup;
        let ink = p.ink();
        let muted = p.muted();
        let shade = if p.light { 0 } else { 255 };

        p.text("系统托盘", [PAD_X + 2., 10., PANEL_W - 64., 28.], ink, &self.title_font);

        // Top-right "原生 ↗" button
        let native_rect = [PANEL_W - 58., 9., PANEL_W - PAD_X, 28.];
        let native_bg = if self.pressed == Some(Hit::Native) {
            [shade, shade, shade, if p.light { 30 } else { 38 }]
        } else if self.hovered == Some(Hit::Native) {
            [shade, shade, shade, if p.light { 18 } else { 26 }]
        } else {
            [shade, shade, shade, if p.light { 8 } else { 12 }]
        };
        p.tile(native_rect, 6., native_bg);
        p.text("原生 ↗", native_rect, muted, &self.native_font);
        self.cells.push((native_rect, Hit::Native));

        let mut icon_pass = Vec::new();
        if self.entries.is_empty() {
            p.text(
                "暂无可读取的托盘图标",
                [PAD_X, HEADER_H + 8., PANEL_W - PAD_X, HEADER_H + 38.],
                muted,
                &self.hint_font,
            );
        } else {
            for (index, entry) in self.entries.iter().take(COLS * 5).enumerate() {
                let col = index % COLS;
                let row = index / COLS;
                let x = PAD_X + col as f32 * (CELL_W + GAP);
                let y = HEADER_H + row as f32 * (CELL_H + GAP);
                let rect = [x, y, x + CELL_W, y + CELL_H];
                let hit = Hit::Icon(index);
                let bg = if self.pressed == Some(hit) {
                    [shade, shade, shade, if p.light { 34 } else { 42 }]
                } else if self.hovered == Some(hit) {
                    [shade, shade, shade, if p.light { 20 } else { 28 }]
                } else {
                    [shade, shade, shade, if p.light { 8 } else { 11 }]
                };
                p.tile(rect, 9., bg);
                if let Some(icon) = self.icons.get(&index) {
                    icon_pass.push((icon.0, x + (CELL_W - 22.) * 0.5, y + (CELL_H - 22.) * 0.5));
                } else {
                    let initial = entry
                        .display_name
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_else(|| "•".into());
                    let badge = [x + 12., y + 11., x + 36., y + 35.];
                    p.tile(badge, 12., [shade, shade, shade, if p.light { 16 } else { 22 }]);
                    p.text(&initial, badge, ink, &self.badge_font);
                }
                self.cells.push((rect, hit));
            }
        }

        // Bottom divider + live hovered item name or hint
        let footer_y = p.height - FOOTER_H;
        p.tile(
            [PAD_X, footer_y, PANEL_W - PAD_X, footer_y + 1.],
            0.,
            [shade, shade, shade, if p.light { 18 } else { 24 }],
        );
        let footer_text = match self.hovered {
            Some(Hit::Icon(i)) => self
                .entries
                .get(i)
                .map(|e| e.display_name.as_str())
                .unwrap_or("左键打开 · 右键菜单"),
            Some(Hit::Native) => "展开 Windows 原生托盘",
            None => "左键打开 · 右键唤起菜单",
        };
        p.text(
            footer_text,
            [PAD_X + 2., footer_y + 2., PANEL_W - PAD_X - 2., p.height - 2.],
            if matches!(self.hovered, Some(Hit::Icon(_))) {
                ink
            } else {
                muted
            },
            &self.hint_font,
        );

        p.canvas.finish()?;
        for (hicon, x, y) in icon_pass {
            p.canvas.icon(
                hicon,
                p.pixel(x).round() as i32,
                p.pixel(y).round() as i32,
                p.pixel(22.).round() as i32,
            );
        }
        self.popup.show()
    }
}

fn clean_tooltip(raw: &str) -> String {
    let first_line = raw
        .split(['\r', '\n'])
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("");
    first_line.trim_end_matches('#').trim().to_string()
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

pub fn list_entries(hints: &[(String, String)]) -> Vec<TrayEntry> {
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
        .map(|raw_name| {
            let display_name = clean_tooltip(&raw_name);
            let exe_path = match_exe(&display_name, &reg, hints);
            TrayEntry {
                raw_name,
                display_name,
                exe_path,
            }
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
