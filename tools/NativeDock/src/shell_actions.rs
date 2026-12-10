use crate::shell::{self, OpenWindow};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_SUCCESS, FILETIME, GlobalFree, HANDLE, HWND, LPARAM, WAIT_OBJECT_0,
            WPARAM,
        },
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Diagnostics::ToolHelp::*,
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Power::SetSuspendState,
            RemoteDesktop::ProcessIdToSessionId,
            RestartManager::*,
            Threading::*,
        },
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, PCWSTR, PWSTR, Result, w},
};

pub fn close(window: &OpenWindow) -> bool {
    window.valid()
        && unsafe { PostMessageW(Some(window.handle), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
}

pub fn clipboard(owner: HWND, value: &str) -> Result<()> {
    let text: Vec<_> = value.encode_utf16().chain([0]).collect();
    let size = std::mem::size_of_val(text.as_slice());
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, size)?;
        let result = (|| {
            let pointer = GlobalLock(hmem);
            if pointer.is_null() {
                return Err(Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(text.as_ptr().cast::<u8>(), pointer.cast(), size);
            let _ = GlobalUnlock(hmem);
            OpenClipboard(Some(owner))?;
            let result = EmptyClipboard()
                .and_then(|()| SetClipboardData(13, Some(HANDLE(hmem.0))).map(|_| ()));
            let _ = CloseClipboard();
            result
        })();
        if result.is_err() {
            let _ = GlobalFree(Some(hmem));
        }
        result
    }
}

pub fn properties(owner: HWND, path: &str) -> Result<()> {
    let path: Vec<_> = path.encode_utf16().chain([0]).collect();
    let mut launch = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST,
        hwnd: owner,
        lpVerb: w!("properties"),
        lpFile: PCWSTR(path.as_ptr()),
        nShow: SW_SHOW.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut launch) }
}

pub fn empty_bin(owner: HWND) -> Result<()> {
    unsafe {
        SHEmptyRecycleBinW(
            Some(owner),
            PCWSTR::null(),
            SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        )
    }
}

pub fn wallpaper(exe: &str, command: &str) -> Result<()> {
    let Some(folder) = Path::new(exe).parent().and_then(Path::to_str) else {
        return Err(Error::from_thread());
    };
    // An existing player opens its browser when launched again. The UI helper
    // expects the player to supply its startup context.
    let args = if command == "open" { String::new() } else { format!("-control {command}") };
    shell::launch(exe, &args, folder, "", SW_SHOWNORMAL.0)
}

pub fn windows_shortcut(key: u16) -> bool {
    keystroke(&[VK_LWIN.0, key])
}

pub fn toggle_start() -> bool {
    keystroke(&[VK_LWIN.0])
}

pub fn sleep() -> bool {
    unsafe { SetSuspendState(false, false, false) }
}

pub fn task_manager() -> bool {
    let pressed = [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
        .into_iter()
        .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0);
    !pressed && keystroke(&[VK_LCONTROL.0, VK_LSHIFT.0, VK_ESCAPE.0])
}

fn keystroke(keys: &[u16]) -> bool {
    let input = |key, up| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(key),
                dwFlags: (if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                }) | if key == VK_LWIN.0 || key == VK_RWIN.0 {
                    KEYEVENTF_EXTENDEDKEY
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                ..Default::default()
            },
        },
    };
    let sequence: Vec<_> = keys
        .iter()
        .map(|&key| input(key, false))
        .chain(keys.iter().rev().map(|&key| input(key, true)))
        .collect();
    unsafe { SendInput(&sequence, size_of::<INPUT>() as i32) == sequence.len() as u32 }
}

pub(crate) fn has_tray_exit_target(image: &str) -> bool {
    if !shell::can_exit_image(image) || is_protected_system_image(image) {
        return false;
    }
    let processes = matching_processes(&[image.to_owned()], &[]);
    let mut running = processes.iter().filter(|process| process.running()).peekable();
    running.peek().is_some() && running.all(|process| {
        let Ok(handle) = (unsafe { OpenProcess(PROCESS_TERMINATE, false, process.pid) }) else {
            return false;
        };
        let _ = unsafe { CloseHandle(handle) };
        true
    })
}

pub fn exit_application(windows: &[OpenWindow], mut images: Vec<String>) -> Receiver<bool> {
    for window in windows {
        let _ = close(window);
    }
    let owner_pids: Vec<u32> = windows
        .iter()
        .map(|window| window.owner)
        .filter(|&pid| pid != 0 && pid != std::process::id())
        .collect();
    for &pid in &owner_pids {
        if let Some(path) = shell::process_image(pid)
            && !is_protected_system_image(&path)
            && !images.iter().any(|existing| existing.eq_ignore_ascii_case(&path))
        {
            images.push(path);
        }
    }
    images.retain(|path| !is_protected_system_image(path));
    let (send, receive) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut processes = matching_processes(&images, &owner_pids);
        // Stage 1: give the app a chance to exit gracefully after WM_CLOSE.
        let until = Instant::now() + Duration::from_millis(450);
        while Instant::now() < until && processes.iter().any(Process::running) {
            thread::sleep(Duration::from_millis(50));
        }
        // Stage 2: ask Restart Manager to shut down all remaining root processes cleanly.
        if processes.iter().any(Process::running) {
            let alive: Vec<_> = processes
                .iter()
                .filter(|process| process.running())
                .collect();
            let roots: Vec<_> = alive
                .iter()
                .copied()
                .filter(|process| !alive.iter().any(|parent| parent.pid == process.parent))
                .collect();
            let targets = if roots.is_empty() { &alive } else { &roots };
            if !targets.is_empty() {
                request_exit(targets);
            }
            let rm_deadline = Instant::now() + Duration::from_millis(600);
            while Instant::now() < rm_deadline && processes.iter().any(Process::running) {
                thread::sleep(Duration::from_millis(50));
            }
        }
        // Stage 3: apps that intercept WM_CLOSE to minimize to system tray (e.g. WeChat,
        // CloudMusic, Clash, Steam) ignore graceful close; terminate remaining processes cleanly.
        if processes.iter().any(Process::running) {
            let pids: Vec<u32> = processes
                .iter()
                .filter(|process| process.running())
                .map(|process| process.pid)
                .collect();
            terminate_pids(&pids);
            let term_deadline = Instant::now() + Duration::from_millis(500);
            while Instant::now() < term_deadline && processes.iter().any(Process::running) {
                thread::sleep(Duration::from_millis(40));
            }
        }
        // Catch any sibling/child helper processes of the same executable that stayed alive.
        let leftovers = matching_processes(&images, &[]);
        if !leftovers.is_empty() {
            let pids: Vec<u32> = leftovers.iter().map(|process| process.pid).collect();
            terminate_pids(&pids);
            processes = leftovers;
            let deadline = Instant::now() + Duration::from_millis(450);
            while Instant::now() < deadline && processes.iter().any(Process::running) {
                thread::sleep(Duration::from_millis(40));
            }
        }
        let gone =
            !processes.iter().any(Process::running) && matching_processes(&images, &[]).is_empty();
        let _ = send.send(gone);
    });
    receive
}

fn is_protected_system_image(path: &str) -> bool {
    let Some(name) = Path::new(path).file_name().and_then(|part| part.to_str()) else {
        return false;
    };
    [
        "explorer.exe",
        "rundll32.exe",
        "dllhost.exe",
        "applicationframehost.exe",
        "sihost.exe",
        "dwm.exe",
        "csrss.exe",
        "winlogon.exe",
        "svchost.exe",
        "shellexperiencehost.exe",
        "startmenuexperiencehost.exe",
    ]
    .iter()
    .any(|protected| name.eq_ignore_ascii_case(protected))
}

fn terminate_pids(pids: &[u32]) {
    for &pid in pids {
        if pid == 0 || pid == std::process::id() {
            continue;
        }
        if let Ok(handle) = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) } {
            let _ = unsafe { TerminateProcess(handle, 0) };
            let _ = unsafe { CloseHandle(handle) };
        }
    }
}

struct Process {
    pid: u32,
    parent: u32,
    handle: HANDLE,
    started: FILETIME,
}

impl Process {
    fn running(&self) -> bool {
        unsafe { WaitForSingleObject(self.handle, 0) != WAIT_OBJECT_0 }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

fn matching_processes(images: &[String], extra_pids: &[u32]) -> Vec<Process> {
    let mut current_session = 0;
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut current_session) }.is_err() {
        return Vec::new();
    }
    let filenames: Vec<_> = images
        .iter()
        .filter_map(|image| Path::new(image).file_name().and_then(|part| part.to_str()))
        .collect();
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut output = Vec::new();
    unsafe {
        let mut next = Process32FirstW(snapshot, &mut entry);
        while next.is_ok() {
            let pid = entry.th32ProcessID;
            let mut session = 0;
            let length = entry
                .szExeFile
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(entry.szExeFile.len());
            let image = String::from_utf16_lossy(&entry.szExeFile[..length]);
            let direct_pid = extra_pids.contains(&pid);
            let image_matches = filenames
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&image))
                && shell::process_image(pid).is_some_and(|path| {
                    images.iter().any(|image| image.eq_ignore_ascii_case(&path))
                });
            let safe_direct = direct_pid
                && shell::process_image(pid)
                    .is_none_or(|path| !is_protected_system_image(&path));
            if pid != std::process::id()
                && ProcessIdToSessionId(pid, &mut session).is_ok()
                && session == current_session
                && (image_matches || safe_direct)
                && let Ok(handle) = OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    false,
                    pid,
                )
            {
                let mut started = FILETIME::default();
                if GetProcessTimes(
                    handle,
                    &mut started,
                    &mut FILETIME::default(),
                    &mut FILETIME::default(),
                    &mut FILETIME::default(),
                )
                .is_ok()
                {
                    output.push(Process {
                        pid,
                        parent: entry.th32ParentProcessID,
                        handle,
                        started,
                    });
                } else {
                    let _ = CloseHandle(handle);
                }
            }
            next = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
    }
    output
}

fn request_exit(processes: &[&Process]) {
    let targets: Vec<RM_UNIQUE_PROCESS> = processes
        .iter()
        .map(|process| RM_UNIQUE_PROCESS {
            dwProcessId: process.pid,
            ProcessStartTime: process.started,
        })
        .collect();
    if targets.is_empty() {
        return;
    }
    let session = Arc::new(Mutex::new((false, None)));
    let shared = session.clone();
    let (send, receive) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut id = 0;
        let mut key = [0u16; 33];
        unsafe {
            if RmStartSession(&mut id, Some(0), PWSTR(key.as_mut_ptr())) != ERROR_SUCCESS {
                return;
            }
            {
                let mut state = shared.lock().unwrap();
                if state.0 {
                    let _ = RmEndSession(id);
                    return;
                }
                state.1 = Some(id);
            }
            if RmRegisterResources(id, None, Some(&targets), None) == ERROR_SUCCESS
                && !shared.lock().unwrap().0
            {
                let _ = RmShutdown(id, 0, None);
            }
            let mut state = shared.lock().unwrap();
            state.1 = None;
            let _ = RmEndSession(id);
            let _ = send.send(());
        }
    });
    if receive.recv_timeout(Duration::from_millis(900)).is_err() {
        let mut state = session.lock().unwrap();
        state.0 = true;
        if let Some(id) = state.1 {
            let _ = unsafe { RmCancelCurrentTask(id) };
        }
    }
}
