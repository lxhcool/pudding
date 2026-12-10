use crate::{desktop::WindowMask, shell, shell_actions};
use std::{
    collections::HashSet,
    fs::File,
    os::windows::io::AsRawHandle,
    os::windows::process::CommandExt,
    path::Path,
    process::{Child, Command},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, WAIT_FAILED,
            WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        Storage::FileSystem::{FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx},
        System::{Com::CoCreateGuid, RemoteDesktop::ProcessIdToSessionId, Threading::*},
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            Input::KeyboardAndMouse::{
                MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
                VK_F10,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{Error, PCWSTR, Result, w},
};

const RESTORE: PCWSTR = w!("Local\\PuddingRust.Taskbar.Restore");
const LEGACY_RESTORE: PCWSTR = w!("Local\\Pudding.Taskbar.Restore");
const START_MENU: PCWSTR = w!("Local\\PuddingRust.Taskbar.StartMenu");
const QUICK_LINK: PCWSTR = w!("Local\\PuddingRust.Taskbar.QuickLink");
const READY: &str = "Local\\PuddingRust.Taskbar.Ready.";
static TASKBAR_SHOWN: AtomicBool = AtomicBool::new(false);

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub struct Guard {
    child: Child,
    restore: Handle,
    start_menu: Handle,
    quick_link: Handle,
    ready: bool,
}

impl Guard {
    pub fn hide() -> Result<Self> {
        let id = unsafe { CoCreateGuid() }?.to_u128();
        let name = format!("{READY}{id:032x}");
        let ready_name: Vec<_> = name.encode_utf16().chain([0]).collect();
        let restore = {
            let mut created = None;
            for _ in 0..10 {
                let handle = Handle(unsafe { CreateEventW(None, true, false, RESTORE)? });
                if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
                    created = Some(handle);
                    break;
                }
                let _ = unsafe { SetEvent(handle.0) };
                drop(handle);
                thread::sleep(Duration::from_millis(60));
            }
            created.ok_or_else(|| {
                Error::new(
                    windows::Win32::Foundation::E_FAIL,
                    "旧的任务栏守护进程仍在退出，请稍后再试",
                )
            })?
        };
        let ready =
            Handle(unsafe { CreateEventW(None, true, false, PCWSTR(ready_name.as_ptr()))? });
        let start_menu = Handle(unsafe { CreateEventW(None, false, false, START_MENU)? });
        let quick_link = Handle(unsafe { CreateEventW(None, false, false, QUICK_LINK)? });
        let child = Command::new(std::env::current_exe().map_err(Error::from)?)
            .creation_flags(CREATE_NO_WINDOW.0)
            .args(["--taskbar-guard", &std::process::id().to_string(), &name])
            .spawn()
            .map_err(Error::from)?;
        let mut guard = Self {
            child,
            restore,
            start_menu,
            quick_link,
            ready: false,
        };
        for _ in 0..30 {
            if let Some(status) = guard.child.try_wait().map_err(Error::from)? {
                return Err(Error::new(
                    windows::Win32::Foundation::E_FAIL,
                    match status.code() {
                        Some(16) => "Windows 拒绝修改任务栏窗口（访问被拒绝）".to_string(),
                        Some(8) => "Windows 任务栏恢复快捷键不可用".to_string(),
                        code => format!(
                            "Windows 任务栏恢复进程未就绪（{}）",
                            code.unwrap_or_default()
                        ),
                    },
                ));
            }
            if unsafe { WaitForSingleObject(ready.0, 60) } == WAIT_OBJECT_0 {
                guard.ready = true;
                return Ok(guard);
            }
        }
        Err(Error::new(
            windows::Win32::Foundation::E_FAIL,
            "Windows 任务栏恢复快捷键不可用",
        ))
    }

    pub fn poll(&mut self) -> bool {
        if let Ok(Some(status)) = self.child.try_wait() {
            if self.ready && !status.success() && !visible() {
                show_bars();
            }
            self.ready = false;
            false
        } else {
            true
        }
    }

    #[allow(dead_code)]
    pub fn open_quick_link(&self) -> bool {
        unsafe { SetEvent(self.quick_link.0) }.is_ok()
    }

    pub fn open_start(&self) -> bool {
        unsafe { SetEvent(self.start_menu.0) }.is_ok()
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(self.restore.0) };
        let until = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < until {
            if let Ok(Some(status)) = self.child.try_wait() {
                if self.ready && !status.success() && !visible() {
                    show_bars();
                }
                return;
            }
            thread::sleep(Duration::from_millis(30));
        }
    }
}

pub fn visible() -> bool {
    unsafe {
        primary()
            .is_some_and(|window| {
                if !IsWindowVisible(window).as_bool() {
                    return false;
                }
                let mut alpha = 255;
                let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
                GetLayeredWindowAttributes(window, None, Some(&mut alpha), Some(&mut flags))
                    .is_err()
                    || !flags.contains(LWA_ALPHA)
                    || alpha != 0
            })
    }
}

pub fn restore_any() -> bool {
    for name in [RESTORE, LEGACY_RESTORE] {
        if let Ok(event) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, name) } {
            let event = Handle(event);
            return unsafe { SetEvent(event.0) }.is_ok();
        }
    }
    show_bars();
    visible()
}

fn show_bars() {
    for (window, _) in taskbars() {
        let _ = set_visibility(window, true);
    }
}

pub fn guard(parent: u32, ready: &str) -> u8 {
    let Some(tail) = ready.strip_prefix(READY) else {
        return 2;
    };
    if tail.len() != 32 || !tail.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return 2;
    }
    let own = std::env::current_exe().ok();
    if own
        .as_ref()
        .zip(shell::process_image(parent).as_ref())
        .is_none_or(|(own, image)| !same_executable(own, Path::new(image)))
    {
        return 3;
    }
    let dock_owner = parent;
    let mut session = 0;
    let mut own_session = 0;
    unsafe {
        if ProcessIdToSessionId(parent, &mut session).is_err()
            || ProcessIdToSessionId(std::process::id(), &mut own_session).is_err()
            || session != own_session
        {
            return 4;
        }
        let Ok(parent) = OpenProcess(PROCESS_SYNCHRONIZE, false, parent) else {
            return 5;
        };
        let parent = Handle(parent);
        let name: Vec<_> = ready.encode_utf16().chain([0]).collect();
        let Ok(ready) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) else {
            return 6;
        };
        let ready = Handle(ready);
        let Ok(restore) = OpenEventW(EVENT_ALL_ACCESS, false, RESTORE) else {
            return 7;
        };
        let restore = Handle(restore);
        let Ok(start_menu) = OpenEventW(EVENT_ALL_ACCESS, false, START_MENU) else {
            return 17;
        };
        let start_menu = Handle(start_menu);
        let Ok(quick_link) = OpenEventW(EVENT_ALL_ACCESS, false, QUICK_LINK) else {
            return 17;
        };
        let quick_link = Handle(quick_link);
        let mut message = MSG::default();
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        let hotkey_registered = RegisterHotKey(
            None,
            1,
            MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
            u32::from(VK_F10.0),
        )
        .is_ok();
        let _hook = TaskbarHook::new();
        let mut bars = Hidden::default();
        if WaitForSingleObject(restore.0, 0) != WAIT_TIMEOUT {
            if hotkey_registered {
                let _ = UnregisterHotKey(None, 1);
            }
            return 12;
        }
        if WaitForSingleObject(parent.0, 0) != WAIT_TIMEOUT {
            if hotkey_registered {
                let _ = UnregisterHotKey(None, 1);
            }
            return 13;
        }
        if let Err(code) = bars.hide() {
            if hotkey_registered {
                let _ = UnregisterHotKey(None, 1);
            }
            return code;
        }
        for _ in 0..12 {
            if !visible() {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        if visible() {
            if hotkey_registered {
                let _ = UnregisterHotKey(None, 1);
            }
            return 10;
        }
        let _ = SetEvent(ready.0);
        let handles = [restore.0, parent.0, start_menu.0, quick_link.0];
        let mut native_start = None;
        let mut success = true;
        loop {
            let timeout = if native_start.is_some() { 80 } else { 1400 };
            let event = MsgWaitForMultipleObjectsEx(
                Some(&handles),
                timeout,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            if event == WAIT_FAILED {
                success = false;
                break;
            }
            if event.0 < 2 {
                break;
            }
            if event.0 == 2 || event.0 == 3 {
                let dock = [
                    w!("Pudding Dock Glass"),
                    w!("Pudding Rust Dock Comparison Glass"),
                ]
                .into_iter()
                .filter_map(|name| FindWindowW(None, name).ok())
                .find(|w| shell::window_owner(*w) == dock_owner);

                if native_start.is_none() {
                    native_start = NativeStart::show();
                }
                if event.0 == 3 {
                    if let Some(start) = &mut native_start {
                        if start
                            .quick
                            .as_ref()
                            .is_some_and(crate::quick_link::OpenMenu::visible)
                        {
                            let _ = shell_actions::windows_shortcut(b'X'.into());
                        } else {
                            drop(start.placement.take());
                            drop(start.quick.take());
                            start.quick =
                                dock.and_then(|dock| crate::quick_link::open(start.bar, dock));
                        }
                    } else {
                        let _ = shell_actions::windows_shortcut(b'X'.into());
                    }
                    continue;
                }
                if let Some(start) = native_start.as_mut().filter(|_| !shell::start_foreground()) {
                    drop(start.quick.take());
                    drop(start.placement.take());
                    start.opened = Instant::now();
                    start.inactive_since = None;
                    start.placement = crate::start_placement::open(dock);
                    start.seen = shell::start_foreground();
                } else if !shell_actions::toggle_start() {
                    let _ = shell::start_menu();
                }
                continue;
            }
            let mut quit = false;
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT
                    || (message.message == WM_HOTKEY && message.wParam.0 == 1)
                {
                    quit = true;
                    break;
                }
            }
            if quit {
                break;
            }
            if native_start.as_mut().is_some_and(NativeStart::finished) {
                native_start = None;
            }
            if native_start.is_none()
                && (event == WAIT_TIMEOUT || TASKBAR_SHOWN.swap(false, Ordering::Relaxed))
                && WaitForSingleObject(restore.0, 0) == WAIT_TIMEOUT
                && WaitForSingleObject(parent.0, 0) == WAIT_TIMEOUT
            {
                let _ = bars.hide();
            }
        }
        drop(native_start);
        let _ = UnregisterHotKey(None, 1);
        if bars.restore() && success { 0 } else { 11 }
    }
}

struct NativeStart {
    bar: HWND,
    _mask: WindowMask,
    placement: Option<crate::start_placement::Placement>,
    quick: Option<crate::quick_link::OpenMenu>,
    opened: Instant,
    seen: bool,
    inactive_since: Option<Instant>,
}

impl NativeStart {
    fn show() -> Option<Self> {
        let bar = primary()?;
        // Start uses the taskbar for its animation and layout. Keep the tray
        // available to Windows while preventing it from painting or taking input.
        let mask = WindowMask::begin(bar, false)?;
        if !set_visibility(bar, true) {
            return None;
        }
        Some(Self {
            bar,
            _mask: mask,
            placement: None,
            quick: None,
            opened: Instant::now(),
            seen: false,
            inactive_since: None,
        })
    }

    fn finished(&mut self) -> bool {
        if let Some(menu) = &self.quick {
            if menu.visible() {
                return false;
            }
            self.quick = None;
            return !shell::start_foreground();
        }
        if shell::start_foreground() {
            self.seen = true;
            self.inactive_since = None;
            false
        } else if self.seen {
            // Windows animates the panel out after returning foreground focus.
            self.inactive_since
                .get_or_insert_with(Instant::now)
                .elapsed()
                >= Duration::from_millis(220)
        } else {
            self.opened.elapsed() >= Duration::from_millis(1800)
        }
    }
}

impl Drop for NativeStart {
    fn drop(&mut self) {
        // Hide before restoring opacity to avoid flashing the taskbar.
        let _ = set_visibility(self.bar, false);
    }
}

struct TaskbarHook(HWINEVENTHOOK);

impl TaskbarHook {
    fn new() -> Self {
        unsafe extern "system" fn on_show(
            _: HWINEVENTHOOK,
            _: u32,
            window: HWND,
            object: i32,
            child: i32,
            _: u32,
            _: u32,
        ) {
            if object == 0 && child == 0 && is_taskbar(window) {
                TASKBAR_SHOWN.store(true, Ordering::Relaxed);
            }
        }
        Self(unsafe {
            SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_SHOW,
                None,
                Some(on_show),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        })
    }
}

impl Drop for TaskbarHook {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { UnhookWinEvent(self.0) };
        }
    }
}

fn same_executable(left: &Path, right: &Path) -> bool {
    if left
        .to_string_lossy()
        .eq_ignore_ascii_case(&right.to_string_lossy())
    {
        return true;
    }
    // A packaged user's LocalAppData path and its backing volume can name the
    // same file differently. Match the actual file before trusting the parent.
    file_id(left).zip(file_id(right)).is_some_and(|(a, b)| {
        a.VolumeSerialNumber == b.VolumeSerialNumber && a.FileId.Identifier == b.FileId.Identifier
    })
}

fn file_id(path: &Path) -> Option<FILE_ID_INFO> {
    let file = File::open(path).ok()?;
    let mut id = FILE_ID_INFO::default();
    unsafe {
        GetFileInformationByHandleEx(
            HANDLE(file.as_raw_handle()),
            FileIdInfo,
            (&mut id as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    }
    .ok()?;
    Some(id)
}

#[derive(Default)]
struct Hidden {
    windows: HashSet<(isize, u32)>,
}

impl Hidden {
    fn hide(&mut self) -> std::result::Result<(), u8> {
        let bars = taskbars();
        if bars.is_empty() {
            return Err(14);
        }
        for &(window, owner) in &bars {
            let visible = unsafe { IsWindowVisible(window).as_bool() };
            if visible && !is_masked(window) {
                let flags =
                    SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW;
                let applied = unsafe { SetWindowPos(window, None, 0, 0, 0, 0, flags) };
                if let Err(error) = applied {
                    return Err(
                        if error.code() == windows::Win32::Foundation::E_ACCESSDENIED {
                            16
                        } else {
                            15
                        },
                    );
                }
                self.windows.insert((window.0 as isize, owner));
            }
        }
        Ok(())
    }
}

fn is_masked(window: HWND) -> bool {
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        if style & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0)
            != (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0)
        {
            return false;
        }
        let mut alpha = 255;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
        GetLayeredWindowAttributes(window, None, Some(&mut alpha), Some(&mut flags)).is_ok()
            && flags.contains(LWA_ALPHA)
            && alpha == 0
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        self.restore();
    }
}

impl Hidden {
    fn restore(&mut self) -> bool {
        for _ in 0..4 {
            for (window, owner) in taskbars() {
                if self.windows.contains(&(window.0 as isize, owner))
                    && !unsafe { IsWindowVisible(window).as_bool() }
                {
                    let _ = set_visibility(window, true);
                }
            }
            if taskbars().iter().all(|(window, owner)| {
                !self.windows.contains(&(window.0 as isize, *owner))
                    || unsafe { IsWindowVisible(*window).as_bool() }
            }) {
                self.windows.clear();
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        false
    }
}

fn set_visibility(window: HWND, show: bool) -> bool {
    let flags = SWP_NOSIZE
        | SWP_NOMOVE
        | SWP_NOZORDER
        | SWP_NOACTIVATE
        | if show { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
    unsafe {
        if IsWindowVisible(window).as_bool() != show
            && SetWindowPos(window, None, 0, 0, 0, 0, flags).is_err()
        {
            return false;
        }
        IsWindowVisible(window).as_bool() == show
    }
}

pub(crate) fn primary() -> Option<HWND> {
    let explorer = shell::window_owner(unsafe { GetShellWindow() });
    if explorer == 0 {
        return None;
    }
    let mut previous = None;
    while let Ok(window) = unsafe { FindWindowExW(None, previous, w!("Shell_TrayWnd"), None) } {
        if shell::window_owner(window) == explorer {
            return Some(window);
        }
        previous = Some(window);
    }
    None
}

fn taskbars() -> Vec<(HWND, u32)> {
    let explorer = shell::window_owner(unsafe { GetShellWindow() });
    if explorer == 0 {
        return Vec::new();
    }
    // EnumWindows can omit Explorer's taskbar while a shell flyout is active.
    let mut bars = Vec::new();
    for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut previous = None;
        while let Ok(window) = unsafe { FindWindowExW(None, previous, class, None) } {
            if shell::window_owner(window) == explorer {
                bars.push((window, explorer));
            }
            previous = Some(window);
        }
    }
    bars
}

fn is_taskbar(window: HWND) -> bool {
    if window.is_invalid() || shell::window_owner(window) != shell::window_owner(unsafe { GetShellWindow() }) {
        return false;
    }
    let mut class = [0u16; 40];
    let len = unsafe { GetClassNameW(window, &mut class) }.max(0) as usize;
    ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"]
        .into_iter()
        .any(|name| class[..len].iter().copied().eq(name.encode_utf16()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_actual_executable_across_windows_path_forms() {
        let running = std::env::current_exe().unwrap();
        assert!(same_executable(&running, &running.canonicalize().unwrap()));
        assert!(!same_executable(
            &running,
            &running.with_extension("nonexistent")
        ));
    }
}
