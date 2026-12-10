use std::{
    slice,
    sync::{
        Arc, Mutex, Once,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        System::{DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW},
        UI::{
            Shell::{
                NIF_GUID, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_STATE, NIF_TIP, NIM_ADD, NIM_DELETE,
                NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NIS_HIDDEN, NOTIFYICON_VERSION_4,
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const SIGNATURE: u32 = 0x3475_3423;
const NOTIFY_ICON: usize = 1;
const GET_ICON_RECT: usize = 3;
const RECEIVER_TIMER: usize = 1;

static START: Once = Once::new();
static STATE: Mutex<State> = Mutex::new(State {
    icons: Vec::new(),
    interaction: None,
});
static REVISION: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct State {
    icons: Vec<Registration>,
    interaction: Option<(Target, RECT, Instant)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Target {
    window: usize,
    owner: u32,
    uid: u32,
    guid: Option<[u8; 16]>,
}

impl Target {
    fn hwnd(self) -> HWND {
        HWND(self.window as _)
    }

    fn live(self) -> bool {
        self.owner != 0 && crate::shell::window_owner(self.hwnd()) == self.owner
    }

    pub fn owner(self) -> u32 {
        self.owner
    }

    fn matches(self, window: u32, uid: u32, guid: Option<[u8; 16]>) -> bool {
        (guid.is_some() && self.guid == guid) || (self.window == window as usize && self.uid == uid)
    }

    pub fn click(self, right: bool, point: POINT, bounds: RECT) -> bool {
        let (callback, version) = {
            let mut state = STATE.lock().unwrap();
            let Some(icon) = state
                .icons
                .iter()
                .find(|icon| icon.target == self && !icon.hidden)
            else {
                return false;
            };
            if icon.callback < WM_USER || !self.live() {
                return false;
            }
            let params = (icon.callback, icon.version);
            state.interaction = Some((self, bounds, Instant::now() + Duration::from_secs(2)));
            params
        };
        let _ = unsafe { AllowSetForegroundWindow(self.owner) };
        let (down, up, modern) = if right {
            (WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU)
        } else {
            (WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT)
        };
        let notify = |message| {
            let (wparam, lparam) = callback_params(self.uid, version, message, point);
            unsafe { SendNotifyMessageW(self.hwnd(), callback, wparam, lparam) }.is_ok()
        };
        notify(down) && notify(up) && (version < 3 || notify(modern))
    }
}

fn pack(low: i32, high: i32) -> u32 {
    u32::from(low as u16) | (u32::from(high as u16) << 16)
}

fn callback_params(uid: u32, version: u32, event: u32, point: POINT) -> (WPARAM, LPARAM) {
    if version >= NOTIFYICON_VERSION_4 {
        (
            WPARAM(pack(point.x, point.y) as usize),
            LPARAM(pack(event as i32, uid as i32) as isize),
        )
    } else {
        (WPARAM(uid as usize), LPARAM(event as isize))
    }
}

// The notification window and the Dock UI consume copies of the registered icon
// on separate threads. CopyIcon gives us ownership independent of the sender.
struct Artwork(usize);

impl Drop for Artwork {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(HICON(self.0 as _)) };
    }
}

#[derive(Clone)]
pub struct Registration {
    pub target: Target,
    pub tooltip: String,
    callback: u32,
    version: u32,
    artwork: Option<Arc<Artwork>>,
    hidden: bool,
}

impl Registration {
    pub fn owner(&self) -> u32 {
        self.target.owner
    }

    pub fn interactive(&self) -> bool {
        self.callback >= WM_USER
    }

    pub fn icon(&self) -> Option<crate::shell::Icon> {
        let image = self.artwork.as_ref()?;
        unsafe { CopyIcon(HICON(image.0 as _)) }
            .ok()
            .map(crate::shell::Icon)
    }
}

pub fn snapshot() -> (u64, Vec<Registration>) {
    let mut state = STATE.lock().unwrap();
    prune(&mut state);
    (
        revision(),
        state
            .icons
            .iter()
            .filter(|icon| !icon.hidden)
            .cloned()
            .collect(),
    )
}

pub fn revision() -> u64 {
    REVISION.load(Ordering::Relaxed)
}

fn changed() {
    REVISION.fetch_add(1, Ordering::Relaxed);
}

fn prune(state: &mut State) {
    let count = state.icons.len();
    state.icons.retain(|icon| icon.target.live());
    if count != state.icons.len() {
        changed();
    }
}

fn get_u32(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn get_guid(data: &[u8], offset: usize) -> Option<[u8; 16]> {
    let guid = data.get(offset..offset + 16)?.try_into().ok()?;
    (guid != [0; 16]).then_some(guid)
}

// Shell32 transports a fixed-width NOTIFYICONDATAW. Its handles are 32-bit
// even when the two windows are 64-bit. Validate both lengths before reading.
struct Notification<'a> {
    operation: u32,
    window: u32,
    uid: u32,
    guid: Option<[u8; 16]>,
    flags: u32,
    fields: &'a [u8],
}

impl<'a> Notification<'a> {
    fn decode(message: &'a [u8]) -> Option<Self> {
        if get_u32(message, 0)? != SIGNATURE {
            return None;
        }
        let operation = get_u32(message, 4)?;
        let body = message.get(8..)?;
        let size = get_u32(body, 0)? as usize;
        let fields = body.get(..size)?;
        let flags = get_u32(fields, 12)?;
        Some(Self {
            operation,
            window: get_u32(fields, 4)?,
            uid: get_u32(fields, 8)?,
            guid: (flags & NIF_GUID.0 != 0)
                .then(|| get_guid(fields, 936))
                .flatten(),
            flags,
            fields,
        })
    }

    fn number(&self, offset: usize) -> u32 {
        get_u32(self.fields, offset).unwrap_or(0)
    }

    fn tooltip(&self) -> String {
        let end = self.fields.len().min(280);
        let chars: Vec<_> = self
            .fields
            .get(24..end)
            .unwrap_or_default()
            .chunks_exact(2)
            .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
            .take_while(|&ch| ch != 0)
            .collect();
        String::from_utf16_lossy(&chars)
    }
}

fn accept(state: &mut State, message: Notification<'_>, duplicate: bool) {
    let find = |icon: &Registration| {
        icon.target
            .matches(message.window, message.uid, message.guid)
    };
    if message.operation == NIM_DELETE.0 {
        if let Some(index) = state.icons.iter().position(find)
            && !state.icons.remove(index).hidden
        {
            changed();
        }
        return;
    }
    if message.operation == NIM_SETVERSION.0 {
        if let Some(icon) = state.icons.iter_mut().find(|icon| find(icon)) {
            icon.version = message.number(800);
        }
        return;
    }
    if message.operation != NIM_ADD.0 && message.operation != NIM_MODIFY.0 {
        return;
    }
    let window = message.window as usize;
    let owner = crate::shell::window_owner(HWND(window as _));
    if owner == 0 {
        return;
    }
    let target = Target {
        window,
        owner,
        uid: message.uid,
        guid: message.guid,
    };
    let index = state
        .icons
        .iter()
        .position(find)
        .unwrap_or(state.icons.len());
    let previous = state
        .icons
        .get(index)
        .map(|icon| (icon.target, icon.hidden));
    let entry = || Registration {
        target,
        tooltip: String::new(),
        callback: 0,
        version: 0,
        artwork: None,
        hidden: false,
    };
    if previous.is_none() {
        state.icons.push(entry());
    }
    let icon = &mut state.icons[index];
    if icon.target.owner != target.owner || icon.target.window != target.window {
        *icon = entry();
    }
    if message.operation == NIM_ADD.0 && !duplicate {
        icon.version = 0;
    }
    if message.guid.is_some() {
        icon.target.guid = message.guid;
    }
    if message.flags & NIF_TIP.0 != 0 {
        icon.tooltip = message.tooltip();
    }
    if message.flags & NIF_MESSAGE.0 != 0 {
        icon.callback = message.number(16);
    }
    if message.flags & NIF_ICON.0 != 0 {
        let image = HICON(message.number(20) as usize as _);
        if let Ok(copy) = unsafe { CopyIcon(image) } {
            icon.artwork = Some(Arc::new(Artwork(copy.0 as usize)));
        }
    }
    if message.flags & NIF_STATE.0 != 0 && message.number(284) & NIS_HIDDEN.0 != 0 {
        icon.hidden = message.number(280) & NIS_HIDDEN.0 != 0;
    }
    if previous != Some((icon.target, icon.hidden)) {
        changed();
    }
}

fn interaction_rect(message: &[u8]) -> Option<LRESULT> {
    // Only supply our icon bounds during an interaction with that icon.
    let (target, bounds, until) = STATE.lock().unwrap().interaction?;
    if get_u32(message, 0)? != SIGNATURE {
        return None;
    }
    let window = get_u32(message, 16)?;
    let uid = get_u32(message, 20)?;
    if Instant::now() > until || !target.matches(window, uid, get_guid(message, 24)) {
        return None;
    }
    let packed = match get_u32(message, 4)? {
        1 => pack(bounds.left, bounds.top),
        2 => pack(bounds.right, bounds.bottom),
        _ => return None,
    };
    Some(LRESULT(packed as isize))
}

unsafe extern "system" fn receive(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_TIMER if wparam.0 == RECEIVER_TIMER => {
            if unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok() != Some(hwnd) {
                prioritize(hwnd);
            }
            prune(&mut STATE.lock().unwrap());
            LRESULT(0)
        }
        WM_COPYDATA => {
            let Some(copy) = (unsafe { (lparam.0 as *const COPYDATASTRUCT).as_ref() }) else {
                return LRESULT(0);
            };
            if copy.lpData.is_null() || copy.cbData > 4096 {
                return LRESULT(0);
            }
            let bytes =
                unsafe { slice::from_raw_parts(copy.lpData.cast::<u8>(), copy.cbData as usize) };
            if copy.dwData == GET_ICON_RECT
                && let Some(rect) = interaction_rect(bytes)
            {
                return rect;
            }
            let Some(shell) = crate::taskbar::primary() else {
                return LRESULT(0);
            };
            let mut result = forward(shell, wparam, lparam);
            if copy.dwData == NOTIFY_ICON
                && let Some(notification) = Notification::decode(bytes)
            {
                // Explorer rejects a repeated add. Update the existing registration so
                // the application can finish its usual handshake, including NIM_SETVERSION.
                let duplicate = result == 0
                    && notification.operation == NIM_ADD.0
                    && notification.flags & NIF_INFO.0 == 0;
                if duplicate {
                    let mut update = bytes.to_vec();
                    update[4..8].copy_from_slice(&NIM_MODIFY.0.to_le_bytes());
                    let packet = COPYDATASTRUCT {
                        lpData: update.as_mut_ptr().cast(),
                        ..*copy
                    };
                    result = forward(
                        shell,
                        wparam,
                        LPARAM(&packet as *const COPYDATASTRUCT as isize),
                    );
                }
                if result != 0 || notification.operation == NIM_DELETE.0 {
                    accept(&mut STATE.lock().unwrap(), notification, duplicate);
                }
            }
            LRESULT(result as isize)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn forward(shell: HWND, source: WPARAM, data: LPARAM) -> usize {
    // Preserve Explorer's tray and appbar data without showing or focusing it.
    let mut result = 0;
    let sent = unsafe {
        SendMessageTimeoutW(
            shell,
            WM_COPYDATA,
            source,
            data,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            150,
            Some(&mut result),
        )
    };
    if sent.0 == 0 { 0 } else { result }
}

fn prioritize(window: HWND) {
    let _ = unsafe {
        SetWindowPos(
            window,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )
    };
}

fn request_registrations() {
    unsafe extern "system" fn request(window: HWND, message: LPARAM) -> windows::core::BOOL {
        let owner = crate::shell::window_owner(window);
        let explorer = crate::shell::window_owner(unsafe { GetShellWindow() });
        if owner != 0 && owner != explorer && owner != std::process::id() {
            let _ = unsafe { PostMessageW(Some(window), message.0 as u32, WPARAM(0), LPARAM(0)) };
        }
        true.into()
    }
    let message = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    if message != 0 {
        let _ = unsafe { EnumWindows(Some(request), LPARAM(message as isize)) };
        let mut previous = None;
        while let Ok(window) = unsafe { FindWindowExW(Some(HWND_MESSAGE), previous, None, None) } {
            let _ = unsafe { request(window, LPARAM(message as isize)) };
            previous = Some(window);
        }
    }
}

pub fn start() {
    START.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("tray-notifications".into())
            .spawn(|| unsafe {
                let Ok(module) = GetModuleHandleW(None) else {
                    return;
                };
                let instance = HINSTANCE(module.0);
                let class = w!("Shell_TrayWnd");
                if RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(receive),
                    hInstance: instance,
                    lpszClassName: class,
                    ..Default::default()
                }) == 0
                {
                    return;
                }
                let Ok(window) = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                    class,
                    w!("Pudding Notification Area Receiver"),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(instance),
                    None,
                ) else {
                    return;
                };
                let _ = ChangeWindowMessageFilterEx(window, WM_COPYDATA, MSGFLT_ALLOW, None);
                prioritize(window);
                SetTimer(Some(window), RECEIVER_TIMER, 250, None);
                let mut explorer = crate::taskbar::primary();
                if explorer.is_some() {
                    request_registrations();
                }
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    DispatchMessageW(&msg);
                    if msg.message == WM_TIMER && msg.hwnd == window {
                        let current = crate::taskbar::primary();
                        if current != explorer {
                            explorer = current;
                            if explorer.is_some() {
                                request_registrations();
                            }
                        }
                    }
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_requires_a_valid_size_and_signature() {
        let mut message = [0; 964];
        message[..4].copy_from_slice(&SIGNATURE.to_le_bytes());
        message[8..12].copy_from_slice(&956u32.to_le_bytes());
        message[12..16].copy_from_slice(&42u32.to_le_bytes());
        message[20..24].copy_from_slice(&NIF_GUID.0.to_le_bytes());
        message[944..960].fill(7);
        let notification = Notification::decode(&message).unwrap();
        assert_eq!(notification.window, 42);
        assert_eq!(notification.guid, Some([7; 16]));
        assert!(Notification::decode(&message[..963]).is_none());
        message[0] = 0;
        assert!(Notification::decode(&message).is_none());
    }

    #[test]
    fn callbacks_preserve_the_icon_id_and_signed_screen_coordinates() {
        let point = POINT { x: -1240, y: 450 };
        let (wparam, lparam) = callback_params(45, 3, WM_RBUTTONUP, point);
        assert_eq!(wparam.0, 45);
        assert_eq!(lparam.0, WM_RBUTTONUP as isize);
        let (wparam, lparam) = callback_params(45, 4, WM_CONTEXTMENU, point);
        assert_eq!(wparam.0 as u16 as i16, -1240);
        assert_eq!((wparam.0 >> 16) as u16, 450);
        assert_eq!(lparam.0 as u16, WM_CONTEXTMENU as u16);
        assert_eq!(lparam.0 >> 16, 45);
    }
}
