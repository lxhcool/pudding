use crate::{desktop::Window, shell};
use std::os::windows::ffi::OsStrExt;
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, GetLastError,
            HANDLE, HINSTANCE, HWND, LPARAM, POINT, WAIT_OBJECT_0, WPARAM,
        },
        System::{
            Registry::*,
            Threading::{
                CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, ResetEvent, SetEvent,
                WaitForSingleObject,
            },
        },
        UI::{
            Shell::{
                ABE_BOTTOM, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA, NIF_ICON,
                NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_NOSOUND, NIIF_RESPECT_QUIET_TIME,
                NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, SHAppBarMessage,
                NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{Error, PCWSTR, Result, w},
};

const WINDOW: PCWSTR = w!("Pudding Rust Runtime");
const INSTANCE: PCWSTR = w!("Local\\PuddingRust.App");
const QUIT_EVENT: PCWSTR = w!("Local\\PuddingRust.Quit");
pub const TRAY: u32 = WM_APP + 201;
pub(crate) const TRAY_TOOLTIP: &str = "Pudding · 桌面美化";
const STARTUP_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const STARTUP_VALUE: PCWSTR = w!("PuddingDock");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Home,
    Dock,
    Lighting,
    Widgets,
    Updates,
}

impl Feature {
    pub fn code(self) -> usize {
        match self {
            Self::Home => 0,
            Self::Dock => 1,
            Self::Lighting => 2,
            Self::Widgets => 3,
            Self::Updates => 4,
        }
    }

    pub fn from_code(code: usize) -> Option<Self> {
        match code {
            0 => Some(Self::Home),
            1 => Some(Self::Dock),
            2 => Some(Self::Lighting),
            3 => Some(Self::Widgets),
            4 => Some(Self::Updates),
            _ => None,
        }
    }
}

pub struct Instance {
    handle: HANDLE,
    quit_event: Option<HANDLE>,
    legacy: Vec<HANDLE>,
}

impl Instance {
    pub fn quit_requested(&self) -> bool {
        self.quit_event
            .is_some_and(|event| unsafe { WaitForSingleObject(event, 0) } == WAIT_OBJECT_0)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.handle) };
        if let Some(event) = self.quit_event.take() {
            let _ = unsafe { CloseHandle(event) };
        }
        for handle in self.legacy.drain(..) {
            let _ = unsafe { CloseHandle(handle) };
        }
    }
}

pub fn activate_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("Pudding.Rust.Activate")) }
}

pub fn instance(
    feature: Feature,
    quit: bool,
    background: bool,
    fixture: bool,
) -> Result<Option<Instance>> {
    let handle = unsafe { CreateMutexW(None, false, INSTANCE)? };
    let existing = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let mut instance = Instance {
        handle,
        quit_event: None,
        legacy: Vec::new(),
    };
    if !existing {
        if !quit {
            if let Ok(event) = unsafe { CreateEventW(None, true, false, QUIT_EVENT) } {
                let _ = unsafe { ResetEvent(event) };
                instance.quit_event = Some(event);
            }
        }
        if !quit && !fixture {
            for name in [w!("Local\\Pudding.App"), w!("Local\\Pudding.Dock")] {
                let handle = unsafe { CreateMutexW(None, false, name)? };
                let active = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
                instance.legacy.push(handle);
                if active {
                    return Err(Error::new(
                        windows::Win32::Foundation::E_FAIL,
                        "请先退出正在运行的旧版 Pudding，再打开这个版本。",
                    ));
                }
            }
        }
        return Ok((!quit).then_some(instance));
    }
    if background && !quit {
        return Ok(None);
    }
    if quit {
        if let Ok(event) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, QUIT_EVENT) } {
            let _ = unsafe { SetEvent(event) };
            let _ = unsafe { CloseHandle(event) };
        }
    }
    for _ in 0..40 {
        if let Ok(window) = unsafe { FindWindowW(PCWSTR::null(), WINDOW) } {
            unsafe {
                let _ = AllowSetForegroundWindow(shell::window_owner(window));
                let _ = PostMessageW(
                    Some(window),
                    activate_message(),
                    WPARAM(if quit { usize::MAX } else { feature.code() }),
                    LPARAM(0),
                );
            }
            return Ok(None);
        }
        if quit {
            return Ok(None);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Err(Error::new(
        windows::Win32::Foundation::E_FAIL,
        "Pudding 正在启动，请稍后再打开。",
    ))
}

pub struct AppBar {
    hwnd: HWND,
    pub message: u32,
    registered: bool,
    last: Option<(windows::Win32::Foundation::RECT, i32)>,
    position: Option<windows::Win32::Foundation::RECT>,
}

impl AppBar {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            message: unsafe { RegisterWindowMessageW(w!("Pudding.Rust.AppBar")) },
            registered: false,
            last: None,
            position: None,
        }
    }

    fn data(&self) -> APPBARDATA {
        APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: self.hwnd,
            uCallbackMessage: self.message,
            ..Default::default()
        }
    }

    pub fn reserve(
        &mut self,
        screen: windows::Win32::Foundation::RECT,
        height: i32,
    ) -> Option<windows::Win32::Foundation::RECT> {
        if !self.registered {
            self.registered =
                self.message != 0 && unsafe { SHAppBarMessage(ABM_NEW, &mut self.data()) } != 0;
        }
        if !self.registered {
            return None;
        }
        let request = (screen, height);
        if self.last == Some(request) {
            return self.position;
        }
        let mut state = self.data();
        state.uEdge = ABE_BOTTOM;
        state.rc = screen;
        state.rc.top = state.rc.bottom - height;
        unsafe {
            SHAppBarMessage(ABM_QUERYPOS, &mut state);
        }
        state.rc.top = reservation_top(screen.bottom, state.rc.bottom, height);
        self.last = Some(request);
        if self.position != Some(state.rc) {
            unsafe {
                SHAppBarMessage(ABM_SETPOS, &mut state);
            }
            self.position = Some(state.rc);
        }
        self.position
    }

    pub fn top(&self) -> Option<i32> {
        self.position.map(|rc| rc.top)
    }

    pub fn invalidate(&mut self) {
        self.last = None;
        self.position = None;
    }
    pub fn shell_restarted(&mut self) {
        self.registered = false;
        self.last = None;
        self.position = None;
    }
}

fn reservation_top(screen_bottom: i32, available_bottom: i32, height: i32) -> i32 {
    // Explorer can keep its work-area reservation after the taskbar window is hidden.
    // Count it toward the Dock when the Dock is anchored to the screen edge.
    (screen_bottom - height).min(available_bottom)
}

#[cfg(test)]
mod appbar_tests {
    use super::reservation_top;

    #[test]
    fn hidden_taskbar_counts_toward_the_dock_reservation() {
        assert_eq!(reservation_top(2160, 2088, 110), 2050);
        assert_eq!(reservation_top(2160, 2160, 110), 2050);
        assert_eq!(reservation_top(2160, 2000, 110), 2000);
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        if self.registered {
            unsafe {
                SHAppBarMessage(ABM_REMOVE, &mut self.data());
            }
        }
    }
}

pub struct Tray {
    window: Window,
    icon: shell::Icon,
    registered: bool,
    taskbar_created: u32,
    next_retry: std::time::Instant,
}

impl Tray {
    pub fn new(instance: HINSTANCE) -> Result<Self> {
        let mut tray = Self {
            window: Window::new(instance, WINDOW, WINDOW_EX_STYLE(0))?,
            icon: shell::pudding_icon(32)?,
            registered: false,
            taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            next_retry: std::time::Instant::now(),
        };
        let _ = unsafe {
            ChangeWindowMessageFilterEx(tray.window.0, activate_message(), MSGFLT_ALLOW, None)
        };
        tray.register();
        Ok(tray)
    }

    pub fn hwnd(&self) -> HWND {
        self.window.0
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window.0,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: self.icon.0,
            ..Default::default()
        };
        for (cell, code) in data
            .szTip
            .iter_mut()
            .zip(TRAY_TOOLTIP.encode_utf16())
        {
            *cell = code;
        }
        data
    }

    fn register(&mut self) {
        self.registered = unsafe { Shell_NotifyIconW(NIM_ADD, &self.data()).as_bool() };
        self.next_retry = std::time::Instant::now() + std::time::Duration::from_secs(2);
    }

    pub fn poll(&mut self, now: std::time::Instant) {
        if !self.registered && now >= self.next_retry {
            self.register();
        }
    }

    pub fn notify_update(&self, version: &str) -> bool {
        if !self.registered {
            return false;
        }
        let mut data = self.data();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
        let title = format!("Pudding v{version} 可更新");
        for (cell, ch) in data.szInfoTitle.iter_mut().zip(title.encode_utf16().take(63)) {
            *cell = ch;
        }
        for (cell, ch) in data.szInfo.iter_mut().zip("点击查看更新日志并选择是否下载。".encode_utf16()) {
            *cell = ch;
        }
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() }
    }

    pub fn shell_restarted(&mut self, message: u32) -> bool {
        if message != self.taskbar_created || message == 0 {
            return false;
        }
        self.register();
        true
    }

    pub fn context(&self, enabled: bool, point: POINT) -> u32 {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return 0;
            };
            let _ = AppendMenuW(menu, MF_STRING, 1, w!("打开 Pudding"));
            let _ = AppendMenuW(
                menu,
                if enabled { MF_CHECKED } else { MF_STRING },
                2,
                w!("启用 Dock"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, 4, w!("退出 Pudding"));
            let icon = NOTIFYICONIDENTIFIER {
                cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: self.hwnd(),
                uID: 1,
                ..Default::default()
            };
            let exclude = Shell_NotifyIconGetRect(&icon).ok()
                .filter(|r| (r.left..r.right).contains(&point.x) && (r.top..r.bottom).contains(&point.y))
                .map(|r| TPMPARAMS { cbSize: size_of::<TPMPARAMS>() as u32, rcExclude: r });
            let _ = SetForegroundWindow(self.hwnd());
            let choice = TrackPopupMenuEx(
                menu,
                TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0 | TPM_VERTICAL.0,
                point.x,
                point.y,
                self.hwnd(),
                exclude.as_ref().map(std::ptr::from_ref),
            )
            .0 as u32;
            let _ = PostMessageW(Some(self.hwnd()), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
            choice
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        if self.registered {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &self.data());
            }
        }
    }
}

pub fn startup_enabled() -> bool {
    let mut bytes = 0;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            STARTUP_KEY,
            STARTUP_VALUE,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut bytes),
        ) == ERROR_SUCCESS
            && bytes > 2
    }
}

pub fn startup(enabled: bool) -> bool {
    unsafe {
        let mut key = HKEY::default();
        if !enabled {
            return match RegOpenKeyExW(
                HKEY_CURRENT_USER,
                STARTUP_KEY,
                None,
                KEY_SET_VALUE,
                &mut key,
            ) {
                ERROR_SUCCESS => {
                    let result = RegDeleteValueW(key, STARTUP_VALUE);
                    let _ = RegCloseKey(key);
                    result == ERROR_SUCCESS || result == ERROR_FILE_NOT_FOUND
                }
                ERROR_FILE_NOT_FOUND => true,
                _ => false,
            };
        }
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        if !exe
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("Pudding.exe"))
        {
            return false;
        }
        let command: Vec<u16> = [34]
            .into_iter()
            .chain(exe.as_os_str().encode_wide())
            .chain("\" --background".encode_utf16())
            .chain([0])
            .collect();
        if command.len() > 260 {
            return false;
        }
        let result = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            STARTUP_KEY,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        );
        if result != ERROR_SUCCESS {
            return false;
        }
        let data = std::slice::from_raw_parts(command.as_ptr().cast(), command.len() * 2);
        let result = RegSetValueExW(key, STARTUP_VALUE, None, REG_SZ, Some(data));
        let _ = RegCloseKey(key);
        result == ERROR_SUCCESS
    }
}
