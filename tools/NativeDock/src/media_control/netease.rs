use super::Track;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    ptr,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    time::{Duration, Instant, SystemTime},
};
use windows::Win32::{
    Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE, LPARAM, SetLastError, WPARAM,
    },
    Networking::WinHttp::*,
    System::{
        Diagnostics::{
            Debug::ReadProcessMemory,
            ToolHelp::{
                CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW,
                TH32CS_SNAPMODULE,
            },
        },
        Memory::{
            CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile,
        },
        SystemInformation::GetTickCount64,
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ},
    },
    UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE, PostMessageW, WM_APP,
    },
};
use windows::core::{HSTRING, PCWSTR, w};

struct Layout {
    hash: &'static str,
    position: usize,
    duration: usize,
    song: usize,
}

const LAYOUTS: [Layout; 2] = [
    Layout {
        hash: "557d7706dedc8556a8bd279d4dfe2bc05b80ad729a8749caccd9e29916935493",
        position: 0x21a74d8,
        duration: 0x2214778,
        song: 0x2213a70,
    },
    Layout {
        hash: "f147c31d98608282ae15ac4d866c68f6f0214326646f533b56c99c437778cb35",
        position: 0x2196268,
        duration: 0x2203398,
        song: 0x2202690,
    },
];

const IPC_PLAYER_HASH: &str = "f147c31d98608282ae15ac4d866c68f6f0214326646f533b56c99c437778cb35";
const IPC_CAPACITY: u32 = 64 * 1024;

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Player {
    handle: Handle,
    base: usize,
    layout: &'static Layout,
}

impl Player {
    fn attach(pid: u32, executable: &Path) -> Option<Self> {
        let snapshot = Handle(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid) }.ok()?);
        let mut module = MODULEENTRY32W {
            dwSize: size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        unsafe { Module32FirstW(snapshot.0, &mut module) }.ok()?;
        loop {
            let length = module
                .szExePath
                .iter()
                .position(|&value| value == 0)
                .unwrap_or(module.szExePath.len());
            let path = PathBuf::from(String::from_utf16_lossy(&module.szExePath[..length]));
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case("cloudmusic.dll"))
                && path
                    .parent()
                    .zip(executable.parent())
                    .is_some_and(|(left, right)| {
                        left.to_string_lossy()
                            .eq_ignore_ascii_case(&right.to_string_lossy())
                    })
            {
                let mut file = File::open(path).ok()?;
                let mut hasher = Sha256::new();
                let mut buffer = [0u8; 32768];
                loop {
                    let count = file.read(&mut buffer).ok()?;
                    if count == 0 {
                        break;
                    }
                    hasher.update(&buffer[..count]);
                }
                let hash = format!("{:x}", hasher.finalize());
                let layout = LAYOUTS.iter().find(|layout| hash == layout.hash)?;
                if (module.modBaseSize as usize) < layout.duration + size_of::<f64>() {
                    return None;
                }
                let handle = unsafe {
                    OpenProcess(
                        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
                        false,
                        pid,
                    )
                }
                .ok()?;
                return Some(Self {
                    handle: Handle(handle),
                    layout,
                    base: module.modBaseAddr as usize,
                });
            }
            unsafe { Module32NextW(snapshot.0, &mut module) }.ok()?;
        }
    }

    fn bytes<const N: usize>(&self, address: usize) -> Option<[u8; N]> {
        if address <= 0x10000 {
            return None;
        }
        let mut value = [0; N];
        let mut read = 0;
        unsafe {
            ReadProcessMemory(
                self.handle.0,
                address as *const _,
                value.as_mut_ptr().cast(),
                N,
                Some(&mut read),
            )
        }
        .ok()?;
        (read == N).then_some(value)
    }

    fn id(&self) -> Option<u64> {
        let mut address = self.base.checked_add(self.layout.song)?;
        for offset in [0, 0x10, 0, 0x10, 0x68] {
            address = usize::from_ne_bytes(self.bytes(address.checked_add(offset)?)?);
        }
        let text: [u8; 16] = self.bytes(address)?;
        let digits = text.iter().take_while(|byte| byte.is_ascii_digit()).count();
        if !(1..16).contains(&digits) {
            return None;
        }
        std::str::from_utf8(&text[..digits]).ok()?.parse().ok()
    }

    fn sample(&self) -> Option<(u64, f64)> {
        let id = self.id()?;
        let position =
            f64::from_ne_bytes(self.bytes(self.base.checked_add(self.layout.position)?)?);
        let duration =
            f64::from_ne_bytes(self.bytes(self.base.checked_add(self.layout.duration)?)?);
        if id == 0
            || !position.is_finite()
            || !duration.is_finite()
            || duration <= 0.0
            || duration > 86400.0
            || position < 0.0
            || position > duration + 0.25
            || self.id()? != id
        {
            return None;
        }
        Some((id, position))
    }
}

#[derive(Default)]
pub struct Reader {
    pid: u32,
    player: Option<Player>,
    retry: Option<Instant>,
    previous: Option<(u64, f64, Instant)>,
    queue: Option<(SystemTime, Value)>,
    track: Option<Track>,
    artwork: Option<(u64, Receiver<Option<Arc<[u8]>>>)>,
    artwork_url: Option<String>,
    title_cover: Option<(String, String, Arc<[u8]>)>,
    title_pending: Option<(String, String, Receiver<Option<Arc<[u8]>>>)>,
    title_failed: Option<(String, String, Instant)>,
}

impl Reader {
    pub fn supports_direct_commands(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|player| player.layout.hash == IPC_PLAYER_HASH)
    }
    pub fn sample(&mut self, pid: u32, image: &str) -> Option<(u64, f64)> {
        if self.pid != pid {
            self.pid = pid;
            self.player = None;
            self.previous = None;
            self.track = None;
            self.artwork = None;
            self.artwork_url = None;
            self.retry = None;
        }
        if self.player.is_none() && self.retry.is_none_or(|retry| Instant::now() >= retry) {
            self.retry = Some(Instant::now() + Duration::from_secs(20));
            self.player = Player::attach(pid, Path::new(image));
        }
        self.player.as_ref()?.sample()
    }

    pub fn track(&mut self, pid: u32, image: &str) -> Option<Track> {
        let (id, position) = self.sample(pid, image)?;
        let playing = self
            .previous
            .filter(|(last_id, _, time)| {
                *last_id == id && time.elapsed() >= Duration::from_millis(200)
            })
            .map(|(_, last, _)| (position - last).abs() > 0.03);
        if playing.is_some() || self.previous.is_none_or(|(last_id, _, _)| last_id != id) {
            self.previous = Some((id, position, Instant::now()));
        }
        if let Some((song, pending)) = &self.artwork {
            let result = pending.try_recv();
            if !matches!(result, Err(TryRecvError::Empty)) {
                if let Ok(Some(bytes)) = result
                    && let Some(track) = self.track.as_mut().filter(|track| track.id == *song)
                {
                    track.cover = bytes;
                }
                self.artwork = None;
            }
        }
        if let Some(track) = self.track.as_mut().filter(|track| track.id == id) {
            track.playing = playing.or(track.playing);
            track.elapsed_ms=(position*1000.) as u64;
            let track = track.clone();
            self.fetch_artwork(id);
            return Some(track);
        }
        let queue = self.load_queue()?;
        let row = queue["list"]
            .as_array()?
            .iter()
            .map(|node| &node["track"])
            .find(|track| {
                track["id"]
                    .as_u64()
                    .or_else(|| track["id"].as_str()?.parse().ok())
                    == Some(id)
            })?;
        let title = row["name"].as_str()?.trim();
        if title.is_empty() {
            return None;
        }
        let artist = row["artists"]
            .as_array()
            .map(|names| {
                names
                    .iter()
                    .filter_map(|name| name["name"].as_str())
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .unwrap_or_default();
        let track = Track {
            elapsed_ms:(position*1000.) as u64,
            id,
            title: title.into(),
            artist,
            playing,
            cover: Arc::default(),
        };
        self.artwork_url = row["album"]["picUrl"].as_str().map(str::to_string);
        self.track = Some(track.clone());
        self.fetch_artwork(id);
        Some(track)
    }

    fn load_queue(&mut self) -> Option<&Value> {
        let path = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("NetEase/CloudMusic/webdata/file/playingList");
        let metadata = path.metadata().ok()?;
        let stamp = metadata.modified().ok()?;
        if self
            .queue
            .as_ref()
            .is_none_or(|(cached, _)| *cached != stamp)
        {
            if metadata.len() > 8 << 20 {
                return None;
            }
            let value = serde_json::from_reader(File::open(path).ok()?).ok()?;
            self.queue = Some((stamp, value));
        }
        self.queue.as_ref().map(|(_, queue)| queue)
    }

    pub fn fill_cover(&mut self, track: &mut Track) {
        if !track.cover.is_empty() || track.title.trim().is_empty() {
            return;
        }
        if let Some((t, a, pending)) = &self.title_pending {
            match pending.try_recv() {
                Ok(Some(bytes)) => {
                    self.title_cover = Some((t.clone(), a.clone(), bytes));
                    self.title_pending = None;
                }
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    self.title_failed = Some((t.clone(), a.clone(), Instant::now()));
                    self.title_pending = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((t, a, bytes)) = &self.title_cover
            && t == &track.title
            && a == &track.artist
        {
            track.cover = bytes.clone();
            return;
        }
        if let Some((t, a, _)) = &self.title_pending
            && t == &track.title
            && a == &track.artist
        {
            return;
        }
        if let Some((t, a, at)) = &self.title_failed
            && t == &track.title
            && a == &track.artist
            && at.elapsed() < Duration::from_secs(5)
        {
            return;
        }
        let want_title = track.title.trim();
        let want_artist = track.artist.trim();
        let url = self.load_queue().and_then(|queue| {
            let list = queue["list"].as_array()?;
            let mut fallback: Option<String> = None;
            for node in list {
                let row = &node["track"];
                let Some(name) = row["name"].as_str().map(str::trim) else {
                    continue;
                };
                if !name.eq_ignore_ascii_case(want_title) {
                    continue;
                }
                let Some(pic) = row["album"]["picUrl"].as_str().filter(|s| !s.is_empty()) else {
                    continue;
                };
                let artists = row["artists"]
                    .as_array()
                    .map(|names| {
                        names
                            .iter()
                            .filter_map(|n| n["name"].as_str())
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                    .unwrap_or_default();
                if want_artist.is_empty()
                    || artists.eq_ignore_ascii_case(want_artist)
                    || artists.contains(want_artist)
                    || want_artist.contains(&artists)
                {
                    return Some(pic.to_string());
                }
                if fallback.is_none() {
                    fallback = Some(pic.to_string());
                }
            }
            fallback
        });
        if let Some(url) = url {
            let (send, receive) = mpsc::sync_channel(1);
            self.title_pending = Some((track.title.clone(), track.artist.clone(), receive));
            std::thread::spawn(move || {
                let _ = send.send(cover(Some(&url)));
            });
        } else {
            self.title_failed = Some((track.title.clone(), track.artist.clone(), Instant::now()));
        }
    }

    fn fetch_artwork(&mut self, id: u64) {
        if self.artwork.is_none()
            && let Some(url) = self.artwork_url.take()
        {
            let (send, receive) = mpsc::sync_channel(1);
            self.artwork = Some((id, receive));
            std::thread::spawn(move || {
                let _ = send.send(cover(Some(&url)));
            });
        }
    }
}

// Bridge to the same player's single-instance command receiver. Send only the
// existing player commands, on builds whose IPC format has been verified.
pub struct PostedCommand {
    _mapping: Handle,
    pub expires: Instant,
}

pub fn dispatch_direct(pid: u32, command_url: &str) -> Option<PostedCommand> {
    let pid_name = HSTRING::from(pid.to_string());
    let Ok(window) = (unsafe {
        FindWindowExW(
            Some(HWND_MESSAGE),
            None,
            w!("orpheus_ipc_window"),
            &pid_name,
        )
    }) else {
        return None;
    };
    let mut owner = 0;
    if unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) } == 0 || owner != pid {
        return None;
    }
    let Ok(data) = serde_json::to_vec(&serde_json::json!({"data":command_url,"id":3})) else {
        return None;
    };
    if data.len() + 1 > IPC_CAPACITY as usize {
        return None;
    }
    let ticks = unsafe { GetTickCount64() } as u32;
    for attempt in 0..4 {
        let nonce = ticks.wrapping_add(attempt);
        let name = HSTRING::from(format!("orpheus_ipc_{pid}_{nonce}"));
        unsafe {
            SetLastError(ERROR_SUCCESS);
            let Ok(handle) = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                IPC_CAPACITY,
                &name,
            ) else {
                return None;
            };
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            let handle = Handle(handle);
            if exists {
                continue;
            }
            let view = MapViewOfFile(handle.0, FILE_MAP_WRITE, 0, 0, IPC_CAPACITY as usize);
            if view.Value.is_null() {
                return None;
            }
            ptr::copy_nonoverlapping(data.as_ptr(), view.Value.cast(), data.len());
            view.Value.cast::<u8>().add(data.len()).write(0);
            let _ = UnmapViewOfFile(view);
            PostMessageW(
                Some(window),
                WM_APP + 1,
                WPARAM(pid as usize),
                LPARAM(nonce as isize),
            )
            .ok()?;
            return Some(PostedCommand {
                _mapping: handle,
                expires: Instant::now() + Duration::from_millis(1100),
            });
        }
    }
    None
}

struct Http(*mut std::ffi::c_void);
impl Http {
    fn new(handle: *mut std::ffi::c_void) -> Option<Self> {
        (!handle.is_null()).then_some(Self(handle))
    }
}
impl Drop for Http {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn cover(url: Option<&str>) -> Option<Arc<[u8]>> {
    let (scheme, rest) = url?.split_once("://")?;
    let (host, path) = rest.split_once('/')?;
    if !matches!(scheme, "https" | "http")
        || !host.to_ascii_lowercase().ends_with(".music.126.net")
        || !host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-".contains(&byte))
    {
        return None;
    }
    let path = path.split(['?', '#']).next()?;
    if path.len() > 4096 || path.chars().any(char::is_control) {
        return None;
    }
    let host = HSTRING::from(host);
    let path = HSTRING::from(format!("/{path}?param=200y200"));
    let null = PCWSTR::null();
    unsafe {
        let session = Http::new(WinHttpOpen(
            w!("Pudding"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null,
            null,
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 2000, 2000, 2000, 2500).ok()?;
        let connection = Http::new(WinHttpConnect(session.0, &host, 443, 0))?;
        let request = Http::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &path,
            null,
            null,
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()),
        )
        .ok()?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, ptr::null_mut()).ok()?;
        let mut status = 0u32;
        let mut length = 4;
        let mut index = 0;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null,
            Some((&mut status as *mut u32).cast()),
            &mut length,
            &mut index,
        )
        .ok()?;
        if status != 200 {
            return None;
        }
        let mut buffer = [0; 8192];
        let mut data = Vec::new();
        loop {
            let mut received = 0;
            WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut received,
            )
            .ok()?;
            if received == 0 {
                return Some(data.into());
            }
            if data.len() + received as usize > 256 * 1024 {
                return None;
            }
            data.extend_from_slice(&buffer[..received as usize]);
        }
    }
}
