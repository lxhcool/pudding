mod process_launch;
pub(crate) mod pin_catalog;
pub(crate) mod resident;

use crate::{appearance::App, desktop};
use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    mem::size_of,
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_SUCCESS, HWND, LPARAM, PROPERTYKEY, RECT, SIZE},
        Globalization::{CSTR_GREATER_THAN, CSTR_LESS_THAN, CompareStringEx, NORM_IGNORECASE},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
            Gdi::{BITMAP, CreateBitmap, DeleteObject, GetObjectW},
        },
        Storage::{
            FileSystem::FILE_FLAGS_AND_ATTRIBUTES, Packaging::Appx::GetApplicationUserModelId,
        },
        System::{
            Com::{
                CLSCTX_LOCAL_SERVER, CoAllowSetForegroundWindow, CoCreateInstance, CoTaskMemFree,
                IDispatch, IServiceProvider,
                StructuredStorage::{PropVariantClear, PropVariantToString},
            },
            Diagnostics::ToolHelp::*,
            RemoteDesktop::ProcessIdToSessionId,
            Threading::*,
            Variant::VARIANT,
            WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
        },
        UI::{
            Input::KeyboardAndMouse::IsWindowEnabled,
            Shell::{
                PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
                *,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, BSTR, GUID, HSTRING, Interface, PCWSTR, PWSTR, w},
};

const APP_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 5,
};
const LINK_TARGET: PROPERTYKEY = PROPERTYKEY {
    fmtid: PSGUID_LINK,
    pid: 2,
};
pub const SETTINGS_ID: &str = "pudding:settings";
pub const RECYCLE_ID: &str = "pudding:recycle-bin";
pub const OVERFLOW_ID: &str = "pudding:overflow";
const RECYCLE_LAUNCH: &str = "shell:RecycleBinFolder";

fn shell_item_string(item: &IShellItem2, key: &PROPERTYKEY) -> Option<String> {
    unsafe {
        let ptr = item.GetString(key).ok()?;
        let value = ptr.to_string().ok();
        CoTaskMemFree(Some(ptr.0.cast()));
        value
    }
}

pub fn installed_apps(mut include: impl FnMut(&App, Option<&IShellItem2>) -> bool) -> Vec<App> {
    unsafe {
        let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(
            w!("shell:AppsFolder"),
            None::<&windows::Win32::System::Com::IBindCtx>,
        ) else {
            return Vec::new();
        };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(
            None::<&windows::Win32::System::Com::IBindCtx>,
            &BHID_EnumItems,
        ) else {
            return Vec::new();
        };
        let mut used = HashSet::new();
        let mut apps = Vec::new();
        loop {
            let mut rows = [None];
            let mut count = 0;
            if items.Next(&mut rows, Some(&mut count)).is_err() || count == 0 {
                break;
            }
            let Some(row) = rows[0].take() else {
                break;
            };
            let get_name = |kind| {
                let text = row.GetDisplayName(kind).ok()?;
                let value = text.to_string().ok();
                CoTaskMemFree(Some(text.0.cast()));
                value
            };
            let (Some(name), Some(parsing)) = (
                get_name(SIGDN_NORMALDISPLAY),
                get_name(SIGDN_DESKTOPABSOLUTEPARSING),
            ) else {
                continue;
            };
            let store = row.cast::<IShellItem2>().ok();
            let property = |key| shell_item_string(store.as_ref()?, key);
            let prefix = "shell:AppsFolder\\";
            let id = property(&APP_ID)
                .filter(|text| !text.trim().is_empty())
                .or_else(|| parsing.rsplit_once('\\').map(|(_, id)| id.to_string()));
            let Some(id) = id else {
                continue;
            };
            if name.trim().is_empty() || id.trim().is_empty() || !used.insert(id.to_lowercase()) {
                continue;
            }
            let image_path = property(&LINK_TARGET).filter(|path| Path::new(path).is_absolute());
            let app = App {
                launch_item: format!("{prefix}{id}"),
                id,
                name,
                image_path,
                background: false,
                in_tray: false,
            };
            if include(&app, store.as_ref()) {
                apps.push(app);
            }
        }
        let mut named: Vec<_> = apps
            .into_iter()
            .map(|app| (app.name.encode_utf16().collect::<Vec<_>>(), app))
            .collect();
        named.sort_by(|(first, _), (second, _)| {
            match CompareStringEx(
                PCWSTR::null(),
                NORM_IGNORECASE,
                first,
                second,
                None,
                None,
                None,
            ) {
                CSTR_LESS_THAN => std::cmp::Ordering::Less,
                CSTR_GREATER_THAN => std::cmp::Ordering::Greater,
                _ => std::cmp::Ordering::Equal,
            }
        });
        apps = named.into_iter().map(|(_, app)| app).collect();
        apps
    }
}

pub fn pudding_icon(size: i32) -> windows::core::Result<Icon> {
    unsafe {
        CreateIconFromResourceEx(
            include_bytes!("../../../assets/Pudding.png"),
            true,
            0x0003_0000,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
        .map(Icon)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Process {
    image: Option<String>,
    app_id: Option<String>,
}

fn process(pid: u32) -> Process {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return Process::default();
        };
        let mut path = [0u16; 2048];
        let mut length = path.len() as u32;
        let image = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )
        .ok()
        .map(|()| String::from_utf16_lossy(&path[..length as usize]));
        let mut id = [0u16; 512];
        length = id.len() as u32;
        let app_id = (GetApplicationUserModelId(handle, &mut length, Some(PWSTR(id.as_mut_ptr())))
            == ERROR_SUCCESS)
            .then(|| string(&id));
        let _ = CloseHandle(handle);
        Process { image, app_id }
    }
}

pub fn process_image(pid: u32) -> Option<String> {
    process(pid).image
}

#[derive(Clone, Debug, PartialEq)]
pub struct OpenWindow {
    pub handle: HWND,
    pub owner: u32,
    app_process: u32,
    pub title: String,
    pub app_id: Option<String>,
    pub image: Option<String>,
    host_image: Option<String>,
}

// HWND is a borrowed system identifier. No pointer is dereferenced or owned here.
unsafe impl Send for OpenWindow {}

impl OpenWindow {
    fn application_image(&self) -> Option<&str> {
        self.host_image.as_deref().or(self.image.as_deref())
    }

    pub fn valid(&self) -> bool {
        owner(self.handle) == self.owner
    }

    pub fn visible(&self) -> bool {
        self.valid() && unsafe { IsWindowVisible(self.handle).as_bool() }
    }

    pub fn app_process(&self) -> u32 {
        self.app_process
    }
}

fn app_id(hwnd: HWND) -> Option<String> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        let mut variant = store.GetValue(&APP_ID).ok()?;
        let mut buffer = [0u16; 512];
        let converted = PropVariantToString(&variant, &mut buffer);
        let _ = PropVariantClear(&mut variant);
        converted.ok()?;
        let value = string(&buffer);
        (!value.is_empty()).then_some(value)
    }
}

fn owner(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

pub fn window_owner(hwnd: HWND) -> u32 {
    owner(hwnd)
}

fn string(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

fn same(a: Option<&str>, b: Option<&str>) -> bool {
    a.zip(b).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
}

fn dock_dialog(hwnd: HWND, class: &str, ex_style: u32, minimized: bool) -> bool {
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    if ex_style & (WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) != 0
        || style & WS_CAPTION.0 != WS_CAPTION.0
        || !(class == "#32770"
            || ex_style & WS_EX_DLGMODALFRAME.0 != 0
            || style & WS_SYSMENU.0 != 0)
    {
        return false;
    }
    let mut bounds = RECT::default();
    minimized
        || (unsafe { GetWindowRect(hwnd, &mut bounds) }.is_ok()
            && bounds.right - bounds.left >= 160
            && bounds.bottom - bounds.top >= 72)
}

fn snapshot(include_hidden: bool, recover_dialogs: bool) -> Vec<OpenWindow> {
    struct Search {
        windows: Vec<OpenWindow>,
        dialogs: Vec<(OpenWindow, Option<HWND>)>,
        processes: HashMap<u32, Process>,
        include_hidden: bool,
        recover_dialogs: bool,
        own: u32,
    }
    unsafe extern "system" fn visit(hwnd: HWND, arg: LPARAM) -> BOOL {
        let search = unsafe { &mut *(arg.0 as *mut Search) };
        let minimized = unsafe { IsIconic(hwnd).as_bool() };
        let visible = unsafe { IsWindowVisible(hwnd).as_bool() };
        if !search.include_hidden && !visible {
            return true.into();
        }
        let mut class = [0u16; 64];
        unsafe { GetClassNameW(hwnd, &mut class) };
        let class = string(&class);
        let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        let app_window = ex_style & WS_EX_APPWINDOW.0 != 0;
        // WeChat's tray callback has a caption and a large rectangle, but is never a user window.
        if matches!(
            class.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Dwm"
                | "Windows.UI.Core.CoreWindow"
        ) || class.ends_with("WxTrayIconMessageWindowClass")
            || (ex_style & WS_EX_NOACTIVATE.0 != 0 && !app_window)
        {
            return true.into();
        }
        let owned = unsafe { GetWindow(hwnd, GW_OWNER) }.ok();
        let omitted = ex_style & WS_EX_TOOLWINDOW.0 != 0 || (!app_window && owned.is_some());
        if omitted
            && !(search.recover_dialogs && visible && dock_dialog(hwnd, &class, ex_style, minimized))
        {
            return true.into();
        }
        if !minimized && ex_style & WS_EX_LAYERED.0 != 0 && !app_window {
            let mut bounds = RECT::default();
            // Some media players expose a one-pixel artwork surface with the main window's title.
            if unsafe { GetWindowRect(hwnd, &mut bounds) }.is_ok()
                && (bounds.right - bounds.left <= 1 || bounds.bottom - bounds.top <= 1)
            {
                return true.into();
            }
        }
        let pid = owner(hwnd);
        if pid == 0 || pid == search.own {
            return true.into();
        }
        let cloaked = cloaking_flags(hwnd);
        // Application cloaking can accompany minimization. Shell and inherited cloaking
        // still exclude windows on other virtual desktops and shell-hosted surfaces.
        if cloaked != 0 && !(minimized && cloaked == 1) {
            return true.into();
        }
        let title = String::from_utf16_lossy(&desktop::window_title(hwnd));
        if title.is_empty() || title == "DWM Notification Window" {
            return true.into();
        }
        let explicit = app_id(hwnd);
        let mut app_process = pid;
        if class == "ApplicationFrameWindow" {
            unsafe extern "system" fn child(hwnd: HWND, arg: LPARAM) -> BOOL {
                let (frame, result) = unsafe { &mut *(arg.0 as *mut (u32, u32)) };
                let pid = owner(hwnd);
                if pid != 0 && pid != *frame && process(pid).app_id.is_some() {
                    *result = pid;
                    return false.into();
                }
                true.into()
            }
            let mut packaged = (pid, 0);
            let _ = unsafe {
                EnumChildWindows(
                    Some(hwnd),
                    Some(child),
                    LPARAM((&mut packaged as *mut (u32, u32)) as isize),
                )
            };
            if packaged.1 != 0 {
                app_process = packaged.1;
            } else if explicit.is_none() {
                return true.into();
            }
        }
        let info = search
            .processes
            .entry(app_process)
            .or_insert_with(|| process(app_process));
        // QQ NT also titles its small, borderless notification surfaces "QQ".
        if !minimized && !app_window && class == "Chrome_WidgetWin_1"
            && info.image.as_deref().and_then(file_name).is_some_and(|name| name.eq_ignore_ascii_case("QQ.exe"))
            && unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 } & WS_CAPTION.0 == 0
        {
            let mut bounds = RECT::default();
            let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) }.max(96) as i32;
            if unsafe { GetWindowRect(hwnd, &mut bounds) }.is_ok()
                && (bounds.right - bounds.left) * 96 <= 96 * dpi
                && (bounds.bottom - bounds.top) * 96 <= 64 * dpi
            {
                return true.into();
            }
        }
        if class == "vguiPopupWindow"
            && matches!(title.as_str(), "无标题" | "無標題" | "Untitled")
            && info.image.as_deref().and_then(file_name).is_some_and(|n| n.eq_ignore_ascii_case("steam.exe"))
        {
            return true.into();
        }
        let host_image = info.image.as_deref().and_then(|path| {
            wegame_webhelper_host(path).or_else(|| steam_webhelper_host(path))
        });
        let window = OpenWindow {
            handle: hwnd,
            owner: pid,
            app_process,
            title,
            app_id: explicit.or_else(|| info.app_id.clone()),
            image: info.image.clone(),
            host_image,
        };
        if omitted {
            let root = owned.map(|_| unsafe { GetAncestor(hwnd, GA_ROOTOWNER) });
            search.dialogs.push((window, root));
        } else {
            search.windows.push(window);
        }
        true.into()
    }
    let mut search = Search {
        windows: Vec::new(),
        dialogs: Vec::new(),
        processes: HashMap::new(),
        include_hidden,
        recover_dialogs,
        own: std::process::id(),
    };
    let _ = unsafe { EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize)) };
    let mut replaced = HashSet::new();
    let mut recovered = Vec::new();
    for (dialog, root) in search.dialogs {
        if let Some(main) =
            root.and_then(|root| search.windows.iter().find(|window| window.handle == root))
        {
            if unsafe { IsWindowEnabled(main.handle).as_bool() } {
                continue;
            }
            if main.owner == dialog.owner {
                replaced.insert(main.handle.0 as usize);
            }
        } else if root.is_none()
            && search
                .windows
                .iter()
                .any(|window| window.owner == dialog.owner)
        {
            continue;
        }
        recovered.push(dialog);
    }
    search
        .windows
        .retain(|window| !replaced.contains(&(window.handle.0 as usize)));
    search.windows.extend(recovered);
    search.windows
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Indicator {
    #[default]
    Closed,
    Background,
    Minimized,
    Open,
    Active,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub app: App,
    pub windows: Vec<OpenWindow>,
    pub indicator: Indicator,
}

impl Tile {
    fn new(app: App) -> Self {
        Self {
            app,
            windows: Vec::new(),
            indicator: Indicator::Closed,
        }
    }
}

pub fn missing_pins(pins: Vec<App>) -> Receiver<Vec<String>> {
    let (send, receive) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let com = unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.is_ok();
        let missing = pins
            .into_iter()
            .filter(|app| !pin_exists(app))
            .map(|app| app.id)
            .collect();
        if com {
            unsafe { RoUninitialize() };
        }
        let _ = send.send(missing);
    });
    receive
}

fn drive_ready(path: &str) -> bool {
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let root = format!("{}:\\", bytes[0] as char);
        return Path::new(&root).exists();
    }
    true
}

fn is_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn pin_exists(app: &App) -> bool {
    if app.id.starts_with(crate::tray_overflow::PIN_PREFIX) {
        // The live tray command can survive an executable move or upgrade.
        return true;
    }
    let launch = app.launch_item.trim();
    if launch.is_empty() {
        return true;
    }
    if let Some(aumid) = launch
        .strip_prefix("shell:AppsFolder\\")
        .or_else(|| launch.strip_prefix("shell:appsfolder\\"))
    {
        if is_drive_path(aumid) {
            return !drive_ready(aumid) || Path::new(aumid).exists();
        }
        if let Some(image) = app.image_path.as_deref().filter(|p| !p.trim().is_empty()) {
            if !drive_ready(image) || Path::new(image).exists() {
                return true;
            }
        }
        let wide: Vec<u16> = launch.encode_utf16().chain([0]).collect();
        return unsafe {
            SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None)
        }
        .is_ok();
    }
    if is_drive_path(launch) {
        return !drive_ready(launch) || Path::new(launch).exists();
    }
    // Bare system command names (e.g. explorer.exe, notepad.exe, calc.exe) or URI schemes.
    true
}

pub fn tiles(pins: &[App], wallpaper_enabled: bool) -> Vec<Tile> {
    let windows = snapshot(false, true);
    let foreground = unsafe { GetForegroundWindow() };
    let mut tiles = vec![Tile::new(App::new(SETTINGS_ID, "Pudding · Dock 设置", ""))];
    tiles[0].indicator = Indicator::Background;
    tiles.extend(
        pins.iter()
            .filter(|app| !app.background)
            .cloned()
            .map(Tile::new),
    );
    let running_start = tiles.len();
    let mut background: Vec<_> = pins
        .iter()
        .filter(|app| app.background)
        .cloned()
        .map(Tile::new)
        .collect();
    let executable_pins: HashMap<_, _> = pins
        .iter()
        .filter_map(|app| {
            let launch = pin_launch_image(app)?;
            Some((app.id.as_str(), executable_images([launch])))
        })
        .collect();
    let processes = background_processes(pins, wallpaper_enabled);
    let mut wallpaper_pin = None;
    if let Some(wallpaper) = &processes.wallpaper {
        let mut app = App::new(wallpaper, "Wallpaper Engine", wallpaper);
        app.image_path = Some(wallpaper.clone());
        app.background = true;
        if let Some(pin) = pins.iter().find(|pin| resident::same_pin(pin, &app)) {
            wallpaper_pin = Some(pin.id.as_str());
        } else {
            background.push(Tile::new(app));
        }
    }
    let mut names: HashMap<String, String> = HashMap::new();
    for win in windows {
        if win.title == "Pudding"
            && win
                .image
                .as_deref()
                .and_then(file_name)
                .is_some_and(|name| name.eq_ignore_ascii_case("Pudding.exe"))
        {
            tiles[0].windows.push(win);
            continue;
        }
        if let Some(tile) = background
            .iter_mut()
            .chain(tiles.iter_mut())
            .find(|tile| matches_window(&tile.app, &win))
        {
            tile.windows.push(win);
            continue;
        }
        let mut package_matches = tiles[..running_start]
            .iter_mut()
            .filter(|tile| same_package(&tile.app, &win));
        if let Some(tile) = package_matches.next()
            && package_matches.next().is_none()
        {
            tile.windows.push(win);
            continue;
        }
        if let Some(image) = win.application_image().filter(|_| !executable_pins.is_empty()) {
            let image = image.to_lowercase();
            let mut matches = background
                .iter_mut()
                .chain(tiles[..running_start].iter_mut())
                .filter(|tile| {
                    executable_pins
                        .get(tile.app.id.as_str())
                        .is_some_and(|images| images.contains(&image))
                });
            if let Some(tile) = matches.next()
                && matches.next().is_none()
            {
                tile.windows.push(win);
                continue;
            }
        }
        if let Some(image) = win.application_image() {
            // A resident process and its visible UI can be separate executables.
            // Prefer an exact window or pin match above and require a unique owner here.
            let mut owners = background.iter_mut().chain(tiles.iter_mut()).filter(|tile| {
                let Some(path) = resident::image(&tile.app) else { return false };
                let running = resident::is_resident(&tile.app)
                    || !tile.windows.is_empty()
                    || processes.paths.contains(&path.to_lowercase());
                running && resident::same_install(path, image) && tile.windows.iter().all(|existing| {
                    existing.app_id.as_ref().zip(win.app_id.as_ref())
                        .is_none_or(|(a, b)| a.eq_ignore_ascii_case(b))
                })
            });
            if let Some(tile) = owners.next() && owners.next().is_none() {
                tile.windows.push(win);
                continue;
            }
        }
        let id = win
            .app_id
            .clone()
            .or_else(|| win.application_image().map(str::to_owned))
            .unwrap_or_else(|| format!("window:{}", win.owner));
        let name = names
            .entry(id.clone())
            .or_insert_with(|| display_name(&win))
            .to_owned();
        let launch_item = win
            .app_id
            .as_ref()
            .map(|id| format!("shell:AppsFolder\\{id}"))
            .or_else(|| win.application_image().map(str::to_owned))
            .unwrap_or_default();
        let mut tile = Tile::new(App {
            id,
            name,
            launch_item,
            image_path: win.application_image().map(str::to_owned),
            background: false,
            in_tray: false,
        });
        tile.windows.push(win);
        tiles.push(tile);
    }
    tiles[running_start..].sort_by_cached_key(|tile| tile.app.name.to_lowercase());
    tiles.extend(background);
    tiles.push(Tile::new(App::new(RECYCLE_ID, "回收站", RECYCLE_LAUNCH)));
    for tile in &mut tiles {
        tile.indicator = if tile.windows.iter().any(|window| {
            window.handle == foreground && !unsafe { IsIconic(window.handle).as_bool() }
        }) {
            Indicator::Active
        } else if !tile.windows.is_empty() {
            if tile
                .windows
                .iter()
                .all(|window| unsafe { IsIconic(window.handle).as_bool() })
            {
                Indicator::Minimized
            } else {
                Indicator::Open
            }
        } else if tile.app.id == SETTINGS_ID || Some(tile.app.id.as_str()) == wallpaper_pin
            || resident::image(&tile.app).is_some_and(|path| processes.paths.contains(&path.to_lowercase()))
        {
            Indicator::Background
        } else {
            Indicator::Closed
        };
    }
    tiles
}

fn display_name(win: &OpenWindow) -> String {
    match win
        .application_image()
        .and_then(file_name)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("explorer.exe") => "文件资源管理器".into(),
        Some("league of legends.exe") => "League of Legends".into(),
        Some("taskmgr.exe") => "任务管理器".into(),
        Some("wegame.exe") => "WeGame".into(),
        _ => win
            .image
            .as_deref()
            .and_then(|path| Path::new(path).file_stem())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| win.title.clone()),
    }
}

fn file_name(path: &str) -> Option<&str> {
    Path::new(path).file_name()?.to_str()
}

// WeGame's client window belongs to its bundled WebHelper, including when minimized.
fn wegame_webhelper_host(image: &str) -> Option<String> {
    let helper = Path::new(image);
    if !helper.file_name()?.eq_ignore_ascii_case("browser.exe") {
        return None;
    }
    let folder = helper.parent()?;
    if !folder.file_name()?.eq_ignore_ascii_case("QBBlinkTrial") {
        return None;
    }
    let client = folder.parent()?.join("wegame.exe");
    client.is_file().then(|| client.to_string_lossy().into_owned())
}

fn steam_webhelper_host(image: &str) -> Option<String> {
    let helper = Path::new(image);
    if !helper.file_name()?.eq_ignore_ascii_case("steamwebhelper.exe") {
        return None;
    }
    let arch = helper.parent()?;
    let cef = arch.parent()?;
    let bin = cef.parent()?;
    if !arch.file_name()?.to_str()?.to_ascii_lowercase().starts_with("cef.win")
        || !cef.file_name()?.eq_ignore_ascii_case("cef")
        || !bin.file_name()?.eq_ignore_ascii_case("bin")
    {
        return None;
    }
    let client = bin.parent()?.join("steam.exe");
    client.is_file().then(|| client.to_string_lossy().into_owned())
}

fn matches_window(app: &App, window: &OpenWindow) -> bool {
    same(Some(&app.id), window.app_id.as_deref())
        || same(app.image_path.as_deref(), window.image.as_deref())
        || same(app.image_path.as_deref(), window.host_image.as_deref())
        || same(Some(&app.id), window.host_image.as_deref())
        || (app.id == "Microsoft.Windows.Explorer"
            && window
                .image
                .as_deref()
                .and_then(file_name)
                .is_some_and(|name| name.eq_ignore_ascii_case("explorer.exe")))
}

fn same_package(app: &App, window: &OpenWindow) -> bool {
    let Some((family, "App")) = app.id.split_once('!') else {
        return false;
    };
    if !display_name(window).eq_ignore_ascii_case(&app.name) {
        return false;
    }
    if let Some((actual, _)) = window.app_id.as_deref().and_then(|id| id.split_once('!')) {
        return actual.eq_ignore_ascii_case(family);
    }
    let Some((name, publisher)) = family.rsplit_once('_') else {
        return false;
    };
    let tail = format!("__{publisher}");
    window.image.as_deref().is_some_and(|image| {
        Path::new(image).components().any(|part| {
            let part = part.as_os_str().to_string_lossy();
            part.strip_prefix(name)
                .is_some_and(|suffix| suffix.starts_with('_') && suffix.ends_with(&tail))
        })
    })
}

fn executable_launch_path(item: &str) -> &str {
    item.strip_prefix("shell:AppsFolder\\")
        .filter(|id| Path::new(id).is_absolute())
        .unwrap_or(item)
}

fn absolute_executable(path: &str) -> bool {
    let path = Path::new(path);
    path.is_absolute()
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
}

fn executable_images<'a>(paths: impl IntoIterator<Item = &'a str>) -> HashSet<String> {
    paths
        .into_iter()
        .filter(|path| absolute_executable(path))
        .flat_map(|path| {
            [
                path.to_lowercase(),
                process_launch::physical_path(path).to_lowercase(),
            ]
        })
        .collect()
}

fn pin_launch_image(app: &App) -> Option<&str> {
    if app
        .image_path
        .as_deref()
        .is_some_and(|path| !path.trim().is_empty())
    {
        return None;
    }
    let launch = executable_launch_path(app.launch_item.trim());
    if absolute_executable(launch) {
        return Some(launch);
    }
    // An older pin can store the full path as its ID and a bare executable as its launch item.
    // A shortcut, shell folder, or URL may have an identity independent of its executable.
    (absolute_executable(&app.id)
        && file_name(&app.id).is_some_and(|name| name.eq_ignore_ascii_case(launch)))
    .then_some(app.id.as_str())
}

pub fn app_is_running(app: &App) -> bool {
    let item = app.launch_item.trim();
    let apps_folder = item.strip_prefix("shell:AppsFolder\\");
    let path = executable_launch_path(item);
    let shortcut = process_launch::Target::shortcut(path);
    let registered_image = apps_folder
        .filter(|id| app.image_path.is_none() && !Path::new(id).is_absolute() && !id.contains('!'))
        .and_then(|_| {
            let item = windows::core::HSTRING::from(item);
            let registered = unsafe {
                SHCreateItemFromParsingName::<_, _, IShellItem2>(
                    &item,
                    None::<&windows::Win32::System::Com::IBindCtx>,
                )
            }
            .ok()?;
            shell_item_string(&registered, &LINK_TARGET)
        });
    let images = executable_images(
        [
            Some(path),
            Some(app.id.as_str()),
            app.image_path.as_deref(),
            registered_image.as_deref(),
            shortcut.as_ref().map(process_launch::Target::image),
        ]
        .into_iter()
        .flatten(),
    );
    let app_ids: Vec<_> = std::iter::once(app.id.as_str())
        .chain(apps_folder.filter(|id| !Path::new(id).is_absolute()))
        .collect();
    let explorer = app.id.eq_ignore_ascii_case("Microsoft.Windows.Explorer")
        || path.eq_ignore_ascii_case("explorer.exe")
        || std::env::var("SystemRoot")
            .is_ok_and(|root| images.contains(&format!("{root}\\explorer.exe").to_lowercase()));
    if !explorer && app_process_is_running(&images, &app_ids) {
        return true;
    }
    // Explorer's shell process runs even when every File Explorer window is closed.
    snapshot(!explorer, false).iter().any(|window| {
        window.valid()
            && (matches_window(app, window)
                || same_package(app, window)
                || window.app_id.as_ref().is_some_and(|id| {
                    app_ids
                        .iter()
                        .any(|candidate| candidate.eq_ignore_ascii_case(id))
                })
                || window
                    .image
                    .as_ref()
                    .is_some_and(|image| images.contains(&image.to_lowercase()))
                || (explorer
                    && window
                        .image
                        .as_deref()
                        .and_then(file_name)
                        .is_some_and(|name| name.eq_ignore_ascii_case("explorer.exe"))))
    })
}

fn app_process_is_running(images: &HashSet<String>, app_ids: &[&str]) -> bool {
    let packaged = app_ids
        .iter()
        .any(|id| id.contains('!') && !Path::new(id).is_absolute());
    if images.is_empty() && !packaged {
        return false;
    }
    let names: HashSet<_> = images.iter().filter_map(|image| file_name(image)).collect();
    let mut session = 0;
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) }.is_err() {
        return false;
    }
    let mut running = false;
    unsafe {
        let Ok(handle) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut next = Process32FirstW(handle, &mut entry);
        while next.is_ok() {
            let pid = entry.th32ProcessID;
            let mut process_session = 0;
            if (packaged || names.contains(string(&entry.szExeFile).to_lowercase().as_str()))
                && ProcessIdToSessionId(pid, &mut process_session).is_ok()
                && process_session == session
            {
                let process = process(pid);
                running = process
                    .image
                    .is_some_and(|image| images.contains(&image.to_lowercase()))
                    || process.app_id.is_some_and(|id| {
                        app_ids
                            .iter()
                            .any(|candidate| candidate.eq_ignore_ascii_case(&id))
                    });
                if running {
                    break;
                }
            }
            next = Process32NextW(handle, &mut entry);
        }
        let _ = CloseHandle(handle);
    }
    running
}

#[derive(Default)]
struct Background {
    paths: HashSet<String>,
    wallpaper: Option<String>,
}

fn background_processes(pins: &[App], wallpaper_enabled: bool) -> Background {
    let names: HashSet<_> = pins
        .iter()
        .filter_map(|app| resident::image(app).and_then(file_name))
        .map(str::to_ascii_lowercase)
        .collect();
    let mut result = Background::default();
    unsafe {
        let Ok(handle) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return result;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(handle, &mut entry).is_ok() {
            loop {
                let name = string(&entry.szExeFile).to_ascii_lowercase();
                let wallpaper = wallpaper_enabled
                    && matches!(name.as_str(), "wallpaper32.exe" | "wallpaper64.exe");
                if (wallpaper || names.contains(&name))
                    && let Some(path) = process(entry.th32ProcessID).image
                {
                    if wallpaper {
                        result.wallpaper = Some(path.clone());
                    }
                    result.paths.insert(path.to_lowercase());
                }
                if Process32NextW(handle, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(handle);
    }
    result
}

fn background_apps(registered: &[App]) -> Vec<App> {
    let mut session = 0;
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) }.is_err() {
        return Vec::new();
    }
    let root = std::env::var("SystemRoot")
        .unwrap_or_else(|_| "C:\\Windows".into())
        .to_lowercase();
    let visible: HashSet<_> = snapshot(false, false)
        .into_iter()
        .filter_map(|window| window.image)
        .map(|name| name.to_lowercase())
        .collect();
    let (tray, mut running) = crate::tray_overflow::catalog_executables();
    running.retain(|key, _| !visible.contains(key));
    let candidates: HashSet<_> = registered
        .iter()
        .filter_map(resident::image)
        .filter_map(file_name)
        .map(str::to_lowercase)
        .collect();
    unsafe {
        let Ok(handle) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pin_catalog::background_entries(registered, &running);
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut next = Process32FirstW(handle, &mut entry);
        while next.is_ok() {
            let mut pid_session = 0;
            if entry.th32ProcessID != std::process::id()
                && candidates.contains(&string(&entry.szExeFile).to_lowercase())
                && ProcessIdToSessionId(entry.th32ProcessID, &mut pid_session).is_ok()
                && pid_session == session
                && let Some(path) = process_image(entry.th32ProcessID)
            {
                let lower = path.to_lowercase();
                if !visible.contains(&lower) && (!lower.starts_with(&root) || tray.contains(&lower)) {
                    running.entry(lower).or_insert(path);
                }
            }
            next = Process32NextW(handle, &mut entry);
        }
        let _ = CloseHandle(handle);
    }
    pin_catalog::background_entries(registered, &running)
}

pub struct Icon(pub HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { DestroyIcon(self.0) };
        }
    }
}

pub fn icon(tile: &Tile) -> Icon {
    if tile.app.id == RECYCLE_ID {
        return recycle_icon();
    }
    let registered = tile.app.launch_item.starts_with("shell:AppsFolder\\");
    let packaged = registered
        && tile
            .app
            .id
            .split_once('!')
            .is_some_and(|(family, _)| family.contains('_'));
    if registered
        && let Ok(item) = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem2>(
            &HSTRING::from(&tile.app.launch_item), None::<&windows::Win32::System::Com::IBindCtx>) }
        && let Some(source) = if packaged { pin_catalog::package_logo(&item) } else { pin_catalog::best_shortcut(&item) }
        && let Some(icon) = launcher_icon(&source, &tile.app.launch_item, tile.app.image_path.as_deref())
    {
        return icon;
    }
    if packaged && let Some(icon) = file_icon(&tile.app.launch_item) {
        return icon;
    }
    if registered
        && let Some(icon) = tile
            .windows
            .iter()
            .filter_map(OpenWindow::application_image)
            .find_map(file_icon)
    {
        return icon;
    }
    for source in [
        Some(tile.app.launch_item.as_str()),
        tile.app.image_path.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.is_empty() && !s.starts_with(crate::tray_overflow::PIN_PREFIX))
    {
        if let Some(icon) = file_icon(source) {
            return icon;
        }
    }
    Icon(tile.windows.first().map_or(HICON::default(), |window| {
        desktop::window_icon(window.handle)
    }))
}

pub fn file_icon(source: &str) -> Option<Icon> {
    let source: Vec<u16> = source.encode_utf16().chain([0]).collect();
    let path = PCWSTR(source.as_ptr());
    if let Some(icon) = item_icon(path) {
        return Some(icon);
    }
    let mut info = SHFILEINFOW::default();
    let icon_flags = SHGFI_ICON | SHGFI_LARGEICON;
    unsafe {
        let mut item = std::ptr::null_mut();
        let used = if SHParseDisplayName(PCWSTR(source.as_ptr()), None, &mut item, 0, None).is_ok()
        {
            let used = SHGetFileInfoW(
                PCWSTR(item.cast()),
                FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut info),
                size_of::<SHFILEINFOW>() as u32,
                icon_flags | SHGFI_PIDL,
            );
            CoTaskMemFree(Some(item.cast()));
            used
        } else {
            SHGetFileInfoW(
                PCWSTR(source.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut info),
                size_of::<SHFILEINFOW>() as u32,
                icon_flags,
            )
        };
        (used != 0 && !info.hIcon.is_invalid()).then_some(Icon(info.hIcon))
    }
}

pub fn launcher_icon(source: &str, launch: &str, image: Option<&str>) -> Option<Icon> {
    let visible = |icon: &Icon| crate::graphics::has_icon_artwork(icon.0);
    let ext = Path::new(source).extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("png") {
        return std::fs::read(source).ok()
            .filter(|data| data.starts_with(b"\x89PNG\r\n\x1a\n"))
            .and_then(|data| unsafe { CreateIconFromResourceEx(&data, true, 0x30000, 64, 64, LR_DEFAULTCOLOR) }.ok())
            .map(Icon).filter(visible).or_else(|| file_icon(launch).filter(visible));
    }
    if ext.eq_ignore_ascii_case("url") {
        use windows::Win32::System::WindowsProgramming::{GetPrivateProfileIntW, GetPrivateProfileStringW};
        let filename = HSTRING::from(source);
        let mut value = vec![0; 32768];
        let size = unsafe { GetPrivateProfileStringW(w!("InternetShortcut"), w!("IconFile"), None,
            Some(&mut value), &filename) } as usize;
        let location = String::from_utf16_lossy(&value[..size]);
        let index = unsafe { GetPrivateProfileIntW(w!("InternetShortcut"), w!("IconIndex"), 0, &filename) };
        if let Some(icon) = resource_icon(&location, index as i32).filter(visible) {
            return Some(icon);
        }
        return image.and_then(file_icon).filter(visible);
    }
    if ext.eq_ignore_ascii_case("lnk") {
        let mut info = SHFILEINFOW::default();
        let found = unsafe { SHGetFileInfoW(&HSTRING::from(source), FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info), size_of::<SHFILEINFOW>() as u32, SHGFI_ICONLOCATION) };
        let location = string(&info.szDisplayName);
        if found != 0 && let Some(icon) = resource_icon(&location, info.iIcon).filter(visible) {
            return Some(icon);
        }
    }
    file_icon(source).filter(visible)
        .or_else(|| image.filter(|p| *p != source).and_then(file_icon).filter(visible))
        .or_else(|| (launch != source).then(|| file_icon(launch)).flatten().filter(visible))
}

fn resource_icon(location: &str, index: i32) -> Option<Icon> {
    let path = Path::new(location);
    if !path.is_absolute() || !path.is_file() { return None }
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ico")) {
        let handle = unsafe { LoadImageW(None, &HSTRING::from(location), IMAGE_ICON, 64, 64, LR_LOADFROMFILE) }.ok()?;
        Some(Icon(HICON(handle.0)))
    } else {
        shortcut_icon(location, index)
    }
}

pub fn shortcut_icon(source: &str, index: i32) -> Option<Icon> {
    let source: Vec<_> = source.encode_utf16().chain([0]).collect();
    let mut icon = HICON::default();
    let count = unsafe { ExtractIconExW(PCWSTR(source.as_ptr()), index, None, Some(&mut icon), 1) };
    (count == 1 && !icon.is_invalid()).then_some(Icon(icon))
}

pub fn can_exit(tile: &Tile) -> bool {
    !exit_images(tile).is_empty()
}

pub(crate) fn can_exit_image(image: &str) -> bool {
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let system_prefix = format!("{}\\", system_root.trim_end_matches('\\').to_lowercase());
    let lower = image.to_lowercase();
    Path::new(image).is_absolute()
        && lower.ends_with(".exe")
        && !lower.starts_with(&system_prefix)
        && !lower.ends_with("\\msedgewebview2.exe")
}

pub fn exit_images(tile: &Tile) -> Vec<String> {
    let mut unique = HashSet::new();
    tile.windows
        .iter()
        .filter_map(|window| window.image.as_ref())
        .chain(
            tile.app
                .image_path
                .iter()
                .filter(|_| tile.indicator == Indicator::Background),
        )
        .filter(|image| can_exit_image(image) && unique.insert(image.to_lowercase()))
        .cloned()
        .collect()
}

fn item_icon(path: PCWSTR) -> Option<Icon> {
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(path, None).ok()?;
        let bitmap = factory
            .GetImage(
                SIZE { cx: 96, cy: 96 },
                SIIGBF(SIIGBF_ICONONLY.0 | SIIGBF_BIGGERSIZEOK.0),
            )
            .ok()?;
        let mut description = BITMAP::default();
        let size = GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&mut description as *mut BITMAP).cast()),
        );
        let result = if size == 0 {
            None
        } else {
            let mask = CreateBitmap(description.bmWidth, description.bmHeight, 1, 1, None);
            let icon = CreateIconIndirect(&ICONINFO {
                fIcon: true.into(),
                hbmMask: mask,
                hbmColor: bitmap,
                ..Default::default()
            })
            .ok()
            .map(Icon);
            let _ = DeleteObject(mask.into());
            icon
        };
        let _ = DeleteObject(bitmap.into());
        result
    }
}

pub fn recycle_count() -> u64 {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }
        .ok()
        .map_or(0, |()| info.i64NumItems.max(0) as u64)
}

pub fn recycle_icon() -> Icon {
    let mut info = SHSTOCKICONINFO {
        cbSize: size_of::<SHSTOCKICONINFO>() as u32,
        ..Default::default()
    };
    let kind = if recycle_count() == 0 {
        SIID_RECYCLER
    } else {
        SIID_RECYCLERFULL
    };
    Icon(
        unsafe { SHGetStockIconInfo(kind, SHGSI_ICON | SHGSI_LARGEICON, &mut info) }
            .map_or(HICON::default(), |()| info.hIcon),
    )
}

pub fn start_menu() -> bool {
    let shell = unsafe { GetShellWindow() };
    !shell.is_invalid()
        && unsafe {
            PostMessageW(
                Some(shell),
                WM_SYSCOMMAND,
                windows::Win32::Foundation::WPARAM(0xf130),
                LPARAM(0),
            )
        }
        .is_ok()
}

pub fn start_foreground() -> bool {
    is_start_window(unsafe { GetForegroundWindow() })
}

fn is_start_window(hwnd: HWND) -> bool {
    process_image(owner(hwnd)).is_some_and(|image| {
        Path::new(&image)
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                name.eq_ignore_ascii_case("StartMenuExperienceHost.exe")
                    || name.eq_ignore_ascii_case("SearchHost.exe")
            })
    })
}

pub fn is_desktop_surface(hwnd: HWND) -> bool {
    let mut class = [0u16; 64];
    unsafe { GetClassNameW(hwnd, &mut class) };
    let class = string(&class);
    matches!(
        class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    ) || (class == "Windows.UI.Core.CoreWindow" && is_start_window(hwnd))
}

fn cloaking_flags(hwnd: HWND) -> u32 {
    let mut flags = 0u32;
    let _ = unsafe {
        DwmGetWindowAttribute(
            hwnd, DWMWA_CLOAKED, (&mut flags as *mut u32).cast(), size_of::<u32>() as u32,
        )
    };
    flags
}

pub fn has_maximized_window() -> bool {
    unsafe extern "system" fn visit(hwnd: HWND, context: LPARAM) -> BOOL {
        unsafe {
            if !IsZoomed(hwnd).as_bool()
                || IsIconic(hwnd).as_bool()
                || !IsWindowVisible(hwnd).as_bool()
            {
                return true.into();
            }
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if style & (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) != 0
                || cloaking_flags(hwnd) != 0
                || is_desktop_surface(hwnd)
            {
                return true.into();
            }
            *(context.0 as *mut bool) = true;
        }
        false.into()
    }
    let mut found = false;
    let _ = unsafe { EnumWindows(Some(visit), LPARAM((&mut found as *mut bool) as isize)) };
    found
}

pub fn chat_tray_labels(app: &App) -> Option<&'static [&'static str]> {
    let exe = app.image_path.as_deref().and_then(file_name)
        .or_else(|| file_name(&app.launch_item))?;
    if exe.eq_ignore_ascii_case("QQ.exe") {
        Some(&["QQ"])
    } else if exe.eq_ignore_ascii_case("Weixin.exe") || exe.eq_ignore_ascii_case("WeChat.exe") {
        Some(&["微信", "WeChat", "Weixin"])
    } else {
        None
    }
}

pub fn activate_running(tile: &Tile, toggle: bool) -> bool {
    let foreground = unsafe { GetForegroundWindow() };
    let mut windows = tile.windows.iter().filter(|window| window.visible());
    if let Some(active) = windows.clone().find(|window| {
        window.handle == foreground && !unsafe { IsIconic(window.handle).as_bool() }
    }) {
        if toggle {
            let _ = unsafe { ShowWindowAsync(active.handle, SW_MINIMIZE) };
        }
        return true;
    }
    windows.next().is_some_and(|window| desktop::activate(window.handle))
}

#[derive(Default)]
pub struct AppLaunch {
    pid: Option<u32>,
    image: Option<String>,
}

impl AppLaunch {
    pub fn matches_window(&self, app: &App, window: &OpenWindow) -> bool {
        matches_window(app, window)
            || self.pid == Some(window.app_process)
            || same(self.image.as_deref(), window.image.as_deref())
    }
}

fn confirm_reopened_window(app: &App) -> windows::core::Result<AppLaunch> {
    // Tray invocation and Steam's open command acknowledge dispatch before their UI is ready.
    for delay in [0, 80, 160, 320, 640, 800] {
        thread::sleep(std::time::Duration::from_millis(delay));
        if snapshot(false, true).iter().any(|w| matches_window(app, w)
            && w.visible() && !unsafe { IsIconic(w.handle).as_bool() })
        {
            return Ok(AppLaunch::default());
        }
    }
    Err(windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "应用尚未显示窗口"))
}

fn reveal_main_window(window: &OpenWindow) -> bool {
    if !window.valid() || !unsafe { ShowWindowAsync(window.handle, SW_SHOW) }.as_bool() {
        return false;
    }
    for delay in [0, 20, 50, 100] {
        thread::sleep(std::time::Duration::from_millis(delay));
        if window.visible() && desktop::activate(window.handle) {
            return true;
        }
    }
    false
}

fn reopen_steam(app: &App, client: &str) -> windows::core::Result<AppLaunch> {
    let library = snapshot(true, false).into_iter().find(|w| {
        let mut class = [0u16; 32];
        w.title == "Steam" && same(w.host_image.as_deref(), Some(client)) && w.valid()
            && unsafe { GetClassNameW(w.handle, &mut class) } > 0 && string(&class) == "SDL_app"
    });
    if let Some(library) = library
        && !library.visible()
        && reveal_main_window(&library)
    {
        return Ok(AppLaunch::default());
    }
    if !crate::tray_overflow::invoke_registered_app(app) {
        let mut command = std::process::Command::new(client);
        if let Some(dir) = Path::new(client).parent() {
            command.current_dir(dir);
        }
        let child = command.arg("steam://open/main").spawn()?;
        let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    }
    confirm_reopened_window(app)
}

pub fn open_app(app: &App, reopen_background: bool) -> windows::core::Result<AppLaunch> {
    if app.id.starts_with(crate::tray_overflow::PIN_PREFIX) {
        match crate::tray_overflow::invoke_pinned(app) {
            Some(true) => return Ok(AppLaunch::default()),
            None if absolute_executable(&app.launch_item) && !app_is_running(app) => return launch_app(app),
            _ => return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_FAIL, "托盘应用当前不可用",
            )),
        }
    }
    if !reopen_background {
        return launch_app(app);
    }
    let windows = snapshot(false, true);
    let existing = windows.iter().find(|w| matches_window(app, w) && w.visible());
    if existing.is_some_and(|window| desktop::activate(window.handle)) {
        return Ok(AppLaunch::default());
    }
    if let Some(client) = resident::image(app)
        .filter(|path| file_name(path).is_some_and(|name| name.eq_ignore_ascii_case("steam.exe")))
    {
        return reopen_steam(app, client);
    }
    if let Some(player) = app.image_path.as_deref().filter(|path|
        file_name(path).is_some_and(|n| n.eq_ignore_ascii_case("wallpaper64.exe") || n.eq_ignore_ascii_case("wallpaper32.exe")))
    {
        crate::shell_actions::wallpaper(player, "open")?;
        return Ok(AppLaunch::default());
    }
    if let Some(labels) = chat_tray_labels(app) {
        if crate::tray_overflow::invoke_chat(labels) {
            return confirm_reopened_window(app);
        }
        if let Some(window) = snapshot(false, true).iter().find(|window| matches_window(app, window) && window.visible())
            && desktop::activate(window.handle)
        {
            return Ok(AppLaunch::default());
        }
        // A QQ process can own several large, hidden windows and a second launch
        // can open a separate login. Only the app's tray action can choose here.
        if app_is_running(app) {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_FAIL,
                "未找到应用的托盘入口",
            ));
        }
        return launch_app(app);
    }
    if crate::tray_overflow::invoke_registered_app(app) {
        return Ok(AppLaunch::default());
    }
    if existing.is_some_and(OpenWindow::visible) {
        return Err(windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "窗口未能切换到前台"));
    }
    // Some clients have no tray command. Require one unowned application window
    // with a normal frame; helpers may share its process and caption.
    let hidden = snapshot(true, false);
    let mut candidates = hidden.iter().filter(|w| {
        if !matches_window(app, w) || !w.valid() || w.visible() {
            return false;
        }
        let ex = unsafe { GetWindowLongPtrW(w.handle, GWL_EXSTYLE) } as u32;
        let style = unsafe { GetWindowLongPtrW(w.handle, GWL_STYLE) } as u32;
        let frame = WS_CAPTION.0 | WS_SYSMENU.0;
        let app_frame = (ex & WS_EX_APPWINDOW.0 != 0 && style & frame == frame)
            || style & WS_OVERLAPPEDWINDOW.0 == WS_OVERLAPPEDWINDOW.0;
        app_frame && ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0
            && unsafe { GetWindow(w.handle, GW_OWNER) }.is_err()
    });
    if let Some(window) = candidates.next() && candidates.next().is_none() {
        return reveal_main_window(window).then(AppLaunch::default).ok_or_else(|| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "窗口未能切换到前台")
        });
    }
    launch_app(app)
}

#[derive(Default)]
pub struct Launches(HashMap<String, Receiver<Option<AppLaunch>>>);

impl Launches {
    pub fn submit(&mut self, key: String, open: impl FnOnce() -> bool + Send + 'static) -> bool {
        self.submit_app(key, move || open().then(AppLaunch::default))
    }

    pub fn submit_app(
        &mut self,
        key: String,
        open: impl FnOnce() -> Option<AppLaunch> + Send + 'static,
    ) -> bool {
        let Entry::Vacant(slot) = self.0.entry(key) else {
            return true;
        };
        let (send, receive) = mpsc::sync_channel(1);
        let worker = thread::Builder::new().name("Pudding shell launch".into());
        if worker
            .spawn(move || {
                let started = if unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.is_ok() {
                    let started = open();
                    unsafe { RoUninitialize() };
                    started
                } else {
                    None
                };
                let _ = send.send(started);
            })
            .is_err()
        {
            return false;
        }
        slot.insert(receive);
        true
    }

    pub fn take_results(&mut self) -> Vec<(String, Option<AppLaunch>)> {
        let mut results = Vec::new();
        self.0.retain(|key, running| match running.try_recv() {
            Err(TryRecvError::Empty) => true,
            result => {
                results.push((key.clone(), result.unwrap_or_default()));
                false
            }
        });
        results
    }
}

pub fn launch(
    item: &str,
    args: &str,
    directory: &str,
    verb: &str,
    show: i32,
) -> windows::core::Result<()> {
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let desktop = windows.FindWindowSW(
            &VARIANT::from(0i32),
            &VARIANT::default(),
            SWC_DESKTOP,
            &mut 0,
            SWFO_NEEDDISPATCH,
        )?;
        let services: IServiceProvider = desktop.cast()?;
        let browser: IShellBrowser = services.QueryService(&SID_STopLevelBrowser)?;
        let dispatch: IDispatch = browser
            .QueryActiveShellView()?
            .GetItemObject(SVGIO_BACKGROUND)?;
        let folder: IShellFolderViewDual = dispatch.cast()?;
        let application: IShellDispatch2 = folder.Application()?.cast()?;
        application.ShellExecute(
            &BSTR::from(item),
            &VARIANT::from(args),
            &VARIANT::from(directory),
            &VARIANT::from(verb),
            &VARIANT::from(show),
        )
    }
}

fn launch_app(app: &App) -> windows::core::Result<AppLaunch> {
    // Older pins put absolute executable paths inside the AppsFolder namespace.
    let item = app.launch_item.as_str();
    let id = item.strip_prefix("shell:AppsFolder\\");
    if let Some(packaged) = id.filter(|id| !Path::new(id).is_absolute() && id.contains('!')) {
        let id = windows::core::HSTRING::from(packaged);
        if let Ok(manager) = unsafe {
            CoCreateInstance::<_, IApplicationActivationManager>(
                &ApplicationActivationManager,
                None,
                CLSCTX_LOCAL_SERVER,
            )
        } {
            unsafe {
                let _ = CoAllowSetForegroundWindow(&manager, None);
                if let Ok(pid) = manager.ActivateApplication(&id, PCWSTR::null(), AO_NONE) {
                    return Ok(AppLaunch {
                        pid: (pid != 0).then_some(pid),
                        image: None,
                    });
                }
            }
        }
    }
    let path = id.filter(|id| Path::new(id).is_absolute()).unwrap_or(item);
    let target = process_launch::Target::executable(path)
        .or_else(|| process_launch::Target::shortcut(path))
        .or_else(|| {
            id.is_some()
                .then_some(app.image_path.as_deref())
                .flatten()
                .and_then(process_launch::Target::executable)
        });
    let receipt = AppLaunch {
        pid: target.as_ref().and_then(process_launch::Target::try_start),
        image: target.as_ref().map(|target| target.image().to_owned()),
    };
    if receipt.pid.is_none() {
        launch(path, "", "", "open", SW_SHOWNORMAL.0)?;
    }
    Ok(receipt)
}

#[cfg(test)]
mod launch_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn catalog_artwork_uses_the_logo_and_the_url_shortcuts_declared_icon() {
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.unwrap();
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets").canonicalize().unwrap();
        let shortcut = std::env::temp_dir().join(format!("pudding-art-{}.url", unsafe {
            windows::Win32::System::Com::CoCreateGuid().unwrap().to_u128()
        }));
        let ini = format!("[InternetShortcut]\r\nURL=steam://rungameid/1\r\nIconFile={}\r\n", assets.join("Pudding.ico").display());
        let contents: Vec<_> = "\u{feff}".encode_utf16().chain(ini.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        std::fs::write(&shortcut, contents).unwrap();
        let game = launcher_icon(shortcut.to_str().unwrap(), "", None);
        let packaged = launcher_icon(assets.join("Pudding.png").to_str().unwrap(), "", None);
        std::fs::remove_file(shortcut).unwrap();
        unsafe { RoUninitialize() };
        assert!(game.is_some() && packaged.is_some());
    }

    #[test]
    fn steam_ui_groups_with_its_client_but_games_remain_independent() {
        let root = std::env::temp_dir().join(format!("pudding-steam-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let client = root.join("steam.exe");
        std::fs::write(&client, []).unwrap();
        let helper = root.join(r"bin\cef\cef.win64\steamwebhelper.exe");
        assert_eq!(steam_webhelper_host(helper.to_str().unwrap()).as_deref(), client.to_str());
        let game = root.join(r"steamapps\common\game\steamwebhelper.exe");
        assert_eq!(steam_webhelper_host(game.to_str().unwrap()), None);
        std::fs::remove_file(client).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn wegame_webhelper_uses_the_client_in_its_own_installation() {
        let root = std::env::temp_dir().join(format!("pudding-wegame-test-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let client = root.join("wegame.exe");
        let helper = root.join(r"qbblinktrial\browser.exe");
        assert_eq!(wegame_webhelper_host(helper.to_str().unwrap()), None);
        std::fs::write(&client, []).unwrap();
        assert_eq!(wegame_webhelper_host(helper.to_str().unwrap()).as_deref(), client.to_str());
        assert_eq!(wegame_webhelper_host(root.join(r"game\browser.exe").to_str().unwrap()), None);
        assert_eq!(wegame_webhelper_host(root.join(r"QBBlinkTrial\game.exe").to_str().unwrap()), None);
        std::fs::remove_file(client).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn a_pin_without_image_path_uses_only_its_exact_executable() {
        let path = r"C:\Pudding Fixtures\Preview QA.exe";
        for pin in [
            App::new("fixture", "Preview QA", path),
            App::new(
                "fixture",
                "Preview QA",
                &format!(r"shell:AppsFolder\{path}"),
            ),
            App::new(path, "Preview QA", "Preview QA.exe"),
        ] {
            let images = executable_images(pin_launch_image(&pin));
            assert!(images.contains(r"c:\pudding fixtures\preview qa.exe"));
            assert!(!images.contains(r"d:\other app\preview qa.exe"));
            assert!(!images.contains("preview qa.exe"));
        }
        for launch in [
            r"C:\Pudding Fixtures\Profile.lnk",
            r"C:\Pudding Fixtures\Website.url",
            "https://example.com/preview",
            "shell:RecycleBinFolder",
            r"shell:AppsFolder\Example.App_0000000000000!App",
        ] {
            let pin = App::new(path, "Preview QA", launch);
            assert!(pin_launch_image(&pin).is_none());
        }
    }

    #[test]
    fn a_waiting_launch_does_not_delay_an_unrelated_launch() {
        let (release, wait) = mpsc::channel();
        let (entered, slow) = mpsc::channel();
        let mut launches = Launches::default();
        assert!(launches.submit("slow".into(), move || {
            entered.send(()).unwrap();
            wait.recv().is_ok()
        }));
        slow.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(launches.submit("slow".into(), || panic!("duplicate launch")));
        assert!(launches.submit_app("fast".into(), || Some(AppLaunch {
            pid: Some(42),
            image: None,
        })));
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some((key, receipt)) = launches.take_results().pop() {
                assert_eq!(key, "fast");
                assert_eq!(receipt.and_then(|receipt| receipt.pid), Some(42));
                break;
            }
            assert!(Instant::now() < deadline, "unrelated launch did not finish");
            thread::sleep(Duration::from_millis(5));
        }
        release.send(()).unwrap();
    }
}
