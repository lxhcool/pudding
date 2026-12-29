mod netease;

use crate::{
    desktop,
    shell::{self, Tile},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    path::Path,
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback,
    },
    Storage::Streams::DataReader,
    Win32::{
        Foundation::{CloseHandle, HWND},
        System::{
            Threading::{
                CREATE_NO_WINDOW, CreateProcessW, PROCESS_INFORMATION, STARTF_USESHOWWINDOW,
                STARTUPINFOW,
            },
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
        UI::{
            Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled},
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, PWSTR},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Previous,
    Toggle,
    Next,
}

#[derive(Clone, Default, PartialEq)]
pub struct Track {
    pub elapsed_ms:u64,
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub playing: Option<bool>,
    pub cover: Arc<[u8]>,
}

#[derive(Clone)]
pub enum Player {
    NetEase(u32),
    System { id: Arc<str>, session: Session },
}

impl Player {
    pub fn same_source(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::NetEase(a), Self::NetEase(b)) => a == b,
            (Self::System { id: a, .. }, Self::System { id: b, .. }) => a.eq_ignore_ascii_case(b),
            _ => false,
        }
    }

    pub fn matches_tile(&self, tile: &Tile) -> bool {
        match self {
            Self::NetEase(pid) => {
                tile.windows.iter().any(|window| window.owner == *pid)
                    || tile.app.image_path.as_deref().is_some_and(is_netease)
            }
            Self::System { id, .. } => {
                id.eq_ignore_ascii_case(&tile.app.id)
                    || tile
                        .app
                        .launch_item
                        .strip_prefix("shell:AppsFolder\\")
                        .is_some_and(|app_id| id.eq_ignore_ascii_case(app_id))
                    || self.matches_image(tile.app.image_path.as_deref())
                    || tile
                        .windows
                        .iter()
                        .any(|window| self.matches_window(window))
            }
        }
    }

    pub fn matches_window(&self, window: &shell::OpenWindow) -> bool {
        match self {
            Self::NetEase(pid) => window.owner == *pid,
            Self::System { id, .. } => {
                window
                    .app_id
                    .as_deref()
                    .is_some_and(|app_id| id.eq_ignore_ascii_case(app_id))
                    || self.matches_image(window.image.as_deref())
            }
        }
    }

    fn matches_image(&self, image: Option<&str>) -> bool {
        let Self::System { id, .. } = self else {
            return false;
        };
        image.is_some_and(|image| {
            id.eq_ignore_ascii_case(image)
                || Path::new(image)
                    .file_name()
                    .and_then(|file| file.to_str())
                    .is_some_and(|file| {
                        id.eq_ignore_ascii_case(file)
                            || (id.eq_ignore_ascii_case("Tencent.QQMusic")
                                && file.eq_ignore_ascii_case("QQMusic.exe"))
                    })
                || Path::new(image)
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .is_some_and(|stem| id.eq_ignore_ascii_case(stem))
        })
    }

    pub fn id(&self) -> &str {
        match self {
            Self::NetEase(_) => "网易云音乐",
            Self::System { id, .. } => id,
        }
    }
}

pub struct Reading {
    pub player: Player,
    pub track: Option<Track>,
}

enum Request {
    Read {
        native_pid: u32,
        source: String,
    },
    Control {
        player: Player,
        window: isize,
        command: Command,
        playing: bool,
    },
}

pub enum Reply {
    Read(Option<Reading>, Vec<String>, String, Option<Track>),
    Completed(Player, bool),
}

pub struct Controller {
    controls: SyncSender<Request>,
    metadata: SyncSender<Request>,
    replies: Receiver<Reply>,
    pending: usize,
    reading: bool,
}

impl Controller {
    pub fn start() -> Self {
        let (controls, commands) = mpsc::sync_channel(4);
        let (metadata, reads) = mpsc::sync_channel(1);
        let (output, replies) = mpsc::sync_channel(4);
        for input in [commands, reads] {
            let output = output.clone();
            thread::spawn(move || {
                if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
                    worker(&input, &output);
                    unsafe { RoUninitialize() };
                }
            });
        }
        Self {
            controls,
            metadata,
            replies,
            pending: 0,
            reading: false,
        }
    }

    pub fn read(&mut self, native_pid: u32, source: &str) {
        if !self.reading {
            self.reading = self.metadata.try_send(Request::Read { native_pid, source: source.into() }).is_ok();
        }
    }

    pub fn pending(&self) -> bool {
        self.pending != 0
    }

    pub fn dispatch(
        &mut self,
        player: &Player,
        window: Option<HWND>,
        command: Command,
        playing: bool,
    ) -> bool {
        let queued = self
            .controls
            .try_send(Request::Control {
                player: player.clone(),
                window: window.map_or(0, |window| window.0 as isize),
                command,
                playing,
            })
            .is_ok();
        self.pending += usize::from(queued);
        queued
    }

    pub fn receive(&mut self) -> Option<Reply> {
        match self.replies.try_recv() {
            Ok(reply) => {
                match &reply {
                    Reply::Completed(..) => self.pending = self.pending.saturating_sub(1),
                    Reply::Read(..) => self.reading = false,
                }
                Some(reply)
            }
            Err(TryRecvError::Disconnected) => {
                self.pending = 0;
                self.reading = false;
                None
            }
            Err(TryRecvError::Empty) => None,
        }
    }
}

fn worker(input: &Receiver<Request>, output: &SyncSender<Reply>) {
    let mut manager = None;
    let mut netease = netease::Reader::default();
    let mut last_cover = (String::new(), String::new(), String::new(), Arc::default());
    let mut widget_cover = Default::default();
    let mut presentation: Option<PresentationLease> = None;
    loop {
        if presentation
            .as_ref()
            .is_some_and(|lease| Instant::now() >= lease.until)
        {
            presentation = None;
        }
        let request = if let Some(lease) = &mut presentation {
            lease
                .messages
                .retain(|message| Instant::now() < message.expires);
            lease.window.preserve();
            match input.recv_timeout(Duration::from_millis(15)) {
                Ok(request) => request,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else if let Ok(request) = input.recv() {
            request
        } else {
            break;
        };
        let reply = match request {
            Request::Read { native_pid, source } => {
                let manager = media_manager(&mut manager);
                let mut reading = read_player(manager, native_pid, &mut netease, &mut last_cover);
                // The widget can follow a different session without redirecting Dock controls.
                let mut players = Vec::new();
                let mut selected = None;
                if let Some(sessions) = manager.and_then(|m| m.GetSessions().ok()) {
                    for session in sessions {
                        let Ok(id) = session.SourceAppUserModelId() else { continue };
                        let id = id.to_string_lossy();
                        if id.is_empty() || id.len() > 512 { continue; }
                        if id == source && let Some(playing) = playback(&session)
                            && (selected.is_none() || playing) {
                            selected = Some((session, playing));
                        }
                        if players.len() < 32 && !players.contains(&id) { players.push(id); }
                    }
                }
                let mut track = if source.is_empty() {
                    widget_cover = Default::default();
                    None
                } else if let Some(active) = reading.as_ref().filter(|r| r.player.id() == source) {
                    active.track.clone()
                } else if source == "网易云音乐" {
                    read_player(None, native_pid, &mut netease, &mut widget_cover).and_then(|r| r.track)
                } else {
                    selected.map(|(s, playing)| read_track(&s, &source, playing, &mut widget_cover))
                };
                // CloudMusic may expose only its window caption while in the tray.
                // Keep a different active system player in automatic mode.
                if native_pid != 0 && (source == "网易云音乐" || (source.is_empty() &&
                    reading.as_ref().is_none_or(|r|matches!(r.player, Player::NetEase(_))))) {
                    let current = if source.is_empty() {reading.as_ref().and_then(|r| r.track.as_ref())} else {track.as_ref()};
                    if current.is_none_or(|t| t.title.trim().is_empty()) &&
                        let Some((hwnd,pid)) = crate::desktop::player() && pid == native_pid {
                        let caption = String::from_utf16_lossy(&crate::desktop::window_title(hwnd));
                        track = caption_track(&caption,current.and_then(|t|t.playing));
                    }
                }
                if native_pid != 0 {
                    if let Some(r) = reading.as_mut()
                        && matches!(r.player, Player::NetEase(_))
                        && r.track.as_ref().is_none_or(|t| t.title.trim().is_empty())
                        && let Some((hwnd, pid)) = crate::desktop::player()
                        && pid == native_pid
                    {
                        let caption = String::from_utf16_lossy(&crate::desktop::window_title(hwnd));
                        if let Some(cap) =
                            caption_track(&caption, r.track.as_ref().and_then(|t| t.playing))
                        {
                            r.track = Some(cap);
                        }
                    }
                    if let Some(r) = reading.as_mut()
                        && (matches!(r.player, Player::NetEase(_)) || is_netease_source(r.player.id(), None))
                        && let Some(t) = r.track.as_mut()
                    {
                        netease.fill_cover(t);
                    }
                    if let Some(t) = track.as_mut()
                        && (source.is_empty() || source == "网易云音乐" || is_netease_source(&source, None))
                    {
                        netease.fill_cover(t);
                    }
                }
                Reply::Read(reading, players, source, track)
            }
            Request::Control {
                player,
                window,
                command,
                playing,
            } => {
                let sent = match &player {
                    Player::System { session, .. } => command_session(session, command, playing),
                    Player::NetEase(pid) => {
                        let hwnd = HWND(window as *mut _);
                        let image = shell::process_image(*pid);
                        media_manager(&mut manager)
                            .and_then(|manager| netease_session(manager, image.as_deref()))
                            .is_some_and(|session| command_session(&session, command, playing))
                            || (shell::window_owner(hwnd) == *pid
                                && (unsafe { GetForegroundWindow() == hwnd }
                                    && accessible::invoke(hwnd, command)
                                    || image.as_deref().is_some_and(|img| {
                                        fallback(
                                            hwnd,
                                            *pid,
                                            img,
                                            command,
                                            playing,
                                            &mut netease,
                                            &mut presentation,
                                        )
                                    })))
                    }
                };
                Reply::Completed(player, sent)
            }
        };
        if output.send(reply).is_err() {
            break;
        }
    }
}

pub(crate) fn is_netease(image: &str) -> bool {
    Path::new(image)
        .file_name()
        .and_then(|leaf| leaf.to_str())
        .is_some_and(|leaf| leaf.eq_ignore_ascii_case("cloudmusic.exe"))
}

fn media_manager(manager: &mut Option<Manager>) -> Option<&Manager> {
    if manager.is_none() {
        *manager = Manager::RequestAsync()
            .and_then(|operation| operation.join())
            .ok();
    }
    manager.as_ref()
}

fn is_netease_source(id: &str, image: Option<&str>) -> bool {
    id.eq_ignore_ascii_case("NetEase.CloudMusic")
        || id.eq_ignore_ascii_case("cloudmusic")
        || is_netease(id)
        || image.is_some_and(|image| id.eq_ignore_ascii_case(image))
}

fn netease_session(manager: &Manager, image: Option<&str>) -> Option<Session> {
    let mut sessions = manager.GetSessions().ok()?.into_iter().filter(|session| {
        session
            .SourceAppUserModelId()
            .is_ok_and(|id| is_netease_source(&id.to_string_lossy(), image))
    });
    let first = sessions.next()?;
    sessions.next().is_none().then_some(first)
}

fn current_session(manager: &Manager) -> Option<(Session, bool)> {
    let current = manager.GetCurrentSession().ok().and_then(|session| {
        let playing = playback(&session)?;
        Some((session, playing))
    });
    if current.as_ref().is_some_and(|(_, playing)| *playing) {
        return current;
    }
    let mut paused = current;
    if let Ok(sessions) = manager.GetSessions() {
        for session in sessions {
            match playback(&session) {
                Some(true) => return Some((session, true)),
                Some(false) if paused.is_none() => paused = Some((session, false)),
                _ => {}
            }
        }
    }
    paused
}

fn read_player(
    manager: Option<&Manager>,
    native_pid: u32,
    netease: &mut netease::Reader,
    last_cover: &mut (String, String, String, Arc<[u8]>),
) -> Option<Reading> {
    let system = manager
        .and_then(current_session)
        .and_then(|(session, playing)| {
            let id = session.SourceAppUserModelId().ok()?.to_string_lossy();
            Some((id, session, playing))
        });
    if native_pid != 0 {
        let image = shell::process_image(native_pid);
        let system_is_netease = system
            .as_ref()
            .is_some_and(|(id, _, _)| is_netease_source(id, image.as_deref()));
        if system_is_netease || system.as_ref().is_none_or(|(_, _, playing)| !playing) {
            let native = image
                .as_deref()
                .and_then(|image| netease.track(native_pid, image));
            let netease_audible = !system_is_netease
                && native.as_ref().and_then(|track| track.playing) != Some(true)
                && crate::audio::is_process_playing(native_pid, is_netease);
            if system_is_netease
                || system.is_none()
                || native.as_ref().and_then(|track| track.playing) == Some(true)
                || netease_audible
            {
                let track = native
                    .map(|mut track| {
                        if netease_audible {
                            track.playing = Some(true);
                        } else if system_is_netease {
                            track.playing = track
                                .playing
                                .or_else(|| system.as_ref().map(|(_, _, playing)| *playing));
                        }
                        track
                    })
                    .or_else(|| {
                        if let Some((id, session, playing)) =
                            system.as_ref().filter(|_| system_is_netease)
                        {
                            return Some(read_track(session, id, *playing, last_cover));
                        }
                        netease_audible.then(|| Track {
                            playing: Some(true),
                            ..Default::default()
                        })
                    });
                return Some(Reading {
                    player: Player::NetEase(native_pid),
                    track,
                });
            }
        }
    }
    let (id, session, playing) = system?;
    let track = read_track(&session, &id, playing, last_cover);
    Some(Reading {
        player: Player::System {
            id: id.into(),
            session,
        },
        track: Some(track),
    })
}

fn caption_track(caption: &str, playing: Option<bool>) -> Option<Track> {
    let (title,artist) = caption.rsplit_once(" - ")?;
    if title.trim().is_empty() || artist.trim().is_empty() { return None; }
    Some(Track {title:title.trim().to_owned(), artist:artist.trim().to_owned(),playing,..Default::default()})
}

#[cfg(test)]
#[test]
fn native_caption_without_a_media_session() {
    let t=caption_track("Song - Live - Artist",Some(true)).unwrap();
    assert_eq!((t.title.as_str(),t.artist.as_str()),("Song - Live","Artist"));
    assert!(caption_track("网易云音乐",None).is_none());
}

fn playback(session: &Session) -> Option<bool> {
    match session.GetPlaybackInfo().ok()?.PlaybackStatus().ok()? {
        Playback::Playing => Some(true),
        Playback::Paused => Some(false),
        _ => None,
    }
}

fn read_track(
    session: &Session,
    id: &str,
    playing: bool,
    last_cover: &mut (String, String, String, Arc<[u8]>),
) -> Track {
    let mut track = Track {
        playing: Some(playing),
        ..Default::default()
    };
    let Ok(properties) = session
        .TryGetMediaPropertiesAsync()
        .and_then(|operation| operation.join())
    else {
        return track;
    };
    track.title = properties
        .Title()
        .map_or_else(|_| String::new(), |title| title.to_string_lossy());
    track.artist = properties
        .Artist()
        .map_or_else(|_| String::new(), |artist| artist.to_string_lossy());
    if last_cover.0 != id
        || last_cover.1 != track.title
        || last_cover.2 != track.artist
        || last_cover.3.is_empty()
    {
        let cover = read_cover(&properties).unwrap_or_default();
        *last_cover = (
            id.into(),
            track.title.clone(),
            track.artist.clone(),
            cover.into(),
        );
    }
    track.cover = last_cover.3.clone();
    track
}

fn read_cover(
    properties: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<Vec<u8>> {
    let stream = properties
        .Thumbnail()
        .ok()?
        .OpenReadAsync()
        .ok()?
        .join()
        .ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
    let read = reader.LoadAsync(size as u32).ok()?.join().ok()?;
    let mut bytes = vec![0; read as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    let _ = reader.Close();
    Some(bytes)
}

fn command_session(session: &Session, command: Command, playing: bool) -> bool {
    let Ok(info) = session.GetPlaybackInfo() else {
        return false;
    };
    let Ok(controls) = info.Controls() else {
        return false;
    };
    let operation = match command {
        Command::Previous if controls.IsPreviousEnabled().unwrap_or(false) => {
            session.TrySkipPreviousAsync()
        }
        Command::Next if controls.IsNextEnabled().unwrap_or(false) => session.TrySkipNextAsync(),
        Command::Toggle if playing && controls.IsPauseEnabled().unwrap_or(false) => {
            session.TryPauseAsync()
        }
        Command::Toggle if !playing && controls.IsPlayEnabled().unwrap_or(false) => {
            session.TryPlayAsync()
        }
        Command::Toggle if controls.IsPlayPauseToggleEnabled().unwrap_or(false) => {
            session.TryTogglePlayPauseAsync()
        }
        _ => return false,
    };
    operation.and_then(|op| op.join()).unwrap_or(false)
}

struct Presentation {
    window: HWND,
    foreground: HWND,
    above: HWND,
    pid: u32,
    visible: bool,
    minimized: bool,
    temporarily_hidden: bool,
    mask: Option<desktop::WindowMask>,
    disabled: bool,
}

struct PresentationLease {
    window: Presentation,
    until: Instant,
    messages: Vec<netease::PostedCommand>,
}

impl Presentation {
    fn begin(window: HWND, pid: u32) -> Option<Self> {
        if shell::window_owner(window) != pid {
            return None;
        }
        let mut state = Self {
            window,
            pid,
            foreground: unsafe { GetForegroundWindow() },
            above: unsafe { GetWindow(window, GW_HWNDPREV) }.unwrap_or_default(),
            visible: unsafe { IsWindowVisible(window).as_bool() },
            minimized: unsafe { IsIconic(window).as_bool() },
            temporarily_hidden: false,
            mask: None,
            disabled: false,
        };
        if state.foreground == window && state.visible && !state.minimized {
            return Some(state);
        }
        state.mask = Some(desktop::WindowMask::begin(window, true)?);
        // Programmatic activation can ignore WS_EX_NOACTIVATE. Temporarily disable the
        // surface while the existing player handles its command-line notification.
        if unsafe { IsWindowEnabled(window).as_bool() } {
            let _ = unsafe { EnableWindow(window, false) };
            state.disabled = !unsafe { IsWindowEnabled(window).as_bool() };
            if !state.disabled {
                return None;
            }
        }
        Some(state)
    }

    fn hide_minimized(&mut self) -> bool {
        if !self.minimized || !self.visible {
            return true;
        }
        self.temporarily_hidden = true;
        let _ = unsafe { ShowWindowAsync(self.window, SW_HIDE) };
        for _ in 0..40 {
            if !unsafe { IsWindowVisible(self.window).as_bool() } {
                return true;
            }
            thread::sleep(Duration::from_millis(5));
        }
        false
    }

    fn owns_focus(&self) -> bool {
        shell::window_owner(unsafe { GetForegroundWindow() }) == self.pid
    }

    fn preserve(&self) {
        if self.mask.is_none() || shell::window_owner(self.window) != self.pid {
            return;
        }
        unsafe {
            if !self.visible || self.temporarily_hidden {
                if IsWindowVisible(self.window).as_bool() {
                    let _ = ShowWindowAsync(self.window, SW_HIDE);
                }
            } else if self.minimized && !IsIconic(self.window).as_bool() {
                let _ = ShowWindowAsync(self.window, SW_SHOWMINNOACTIVE);
            }
            if self.owns_focus()
                && shell::window_owner(self.foreground) != self.pid
                && IsWindowVisible(self.foreground).as_bool()
            {
                let _ = SetForegroundWindow(self.foreground);
            }
        }
    }
}

impl Drop for Presentation {
    fn drop(&mut self) {
        if self.mask.is_none() {
            return;
        }
        if shell::window_owner(self.window) != self.pid {
            return;
        }
        if self.temporarily_hidden {
            self.preserve();
            self.temporarily_hidden = false;
            let _ = unsafe { ShowWindowAsync(self.window, SW_SHOWMINNOACTIVE) };
        }
        let mut settled = 0;
        for _ in 0..20 {
            if shell::window_owner(self.window) != self.pid {
                return;
            }
            self.preserve();
            let valid = unsafe {
                IsWindowVisible(self.window).as_bool() == self.visible
                    && (!self.visible || IsIconic(self.window).as_bool() == self.minimized)
            };
            settled = if valid && !self.owns_focus() {
                settled + 1
            } else {
                0
            };
            if settled >= 2 {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        if shell::window_owner(self.window) != self.pid {
            return;
        }
        unsafe {
            let above = if IsWindowVisible(self.above).as_bool() {
                self.above
            } else {
                self.foreground
            };
            if self.visible
                && !self.minimized
                && above != self.window
                && IsWindowVisible(above).as_bool()
            {
                let _ = SetWindowPos(
                    self.window,
                    Some(above),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
            if self.disabled {
                let _ = EnableWindow(self.window, true);
            }
        }
    }
}

fn fallback(
    window: HWND,
    pid: u32,
    exe: &str,
    command: Command,
    playing: bool,
    netease: &mut netease::Reader,
    lease: &mut Option<PresentationLease>,
) -> bool {
    let before = netease.sample(pid, exe);
    let direct = netease.supports_direct_commands();
    if lease
        .as_ref()
        .is_none_or(|lease| lease.window.window != window || lease.window.pid != pid)
    {
        *lease = None;
        let Some(mut presentation) = Presentation::begin(window, pid) else {
            return false;
        };
        if !direct && !presentation.hide_minimized() {
            return false;
        }
        *lease = Some(PresentationLease {
            window: presentation,
            until: Instant::now(),
            messages: Vec::new(),
        });
    }
    let guard = lease.as_mut().unwrap();
    let operation = match command {
        Command::Previous => "previous",
        Command::Next => "next",
        Command::Toggle if playing => "pause",
        Command::Toggle => "resume",
    };
    let url = format!(
        "orpheus://{}",
        STANDARD.encode(format!(r#"{{"cmd":"{operation}"}}"#))
    );
    if direct && let Some(message) = netease::dispatch_direct(pid, &url) {
        guard.messages.push(message);
        guard.until = Instant::now() + Duration::from_millis(1700);
        return true;
    }
    if !guard.window.hide_minimized() {
        return false;
    }
    let title = desktop::window_title(window);
    if !dispatch_hidden(exe, &format!("--webcmd={url}")) {
        return false;
    }
    let start = Instant::now();
    guard.until = start + Duration::from_millis(2400);
    let mut deadline = start + Duration::from_millis(1400);
    let mut verified = false;
    let mut checkpoint = before.map(|(id, position)| (id, position, start));
    while Instant::now() < deadline {
        guard.window.preserve();
        let now = Instant::now();
        let current = netease.sample(pid, exe);
        let changed = match (before, current, command) {
            (Some((id, _)), Some((actual, _)), Command::Next) => id != actual,
            (Some((id, time)), Some((actual, position)), Command::Previous) => {
                id != actual || position + 0.25 < time
            }
            (_, Some((id, position)), Command::Toggle) => match checkpoint {
                Some((saved_id, saved_position, since)) if saved_id == id => {
                    let moving = (position - saved_position).abs() >= 0.06;
                    if moving {
                        checkpoint = Some((id, position, now));
                    }
                    if playing {
                        !moving && now.duration_since(since) >= Duration::from_millis(230)
                    } else {
                        moving
                    }
                }
                _ => {
                    checkpoint = Some((id, position, now));
                    false
                }
            },
            (None, _, Command::Next | Command::Previous) => desktop::window_title(window) != title,
            _ => false,
        };
        if changed && !verified {
            verified = true;
            let settled =
                (now + Duration::from_millis(140)).max(start + Duration::from_millis(340));
            deadline = deadline.min(settled);
        }
        thread::sleep(Duration::from_millis(15));
    }
    verified || before.is_none()
}

fn dispatch_hidden(exe: &str, arguments: &str) -> bool {
    let utf16 = |value: &OsStr| value.encode_wide().chain([0]).collect::<Vec<u16>>();
    let executable = utf16(OsStr::new(exe));
    let Some(directory) = Path::new(exe).parent() else {
        return false;
    };
    let directory = utf16(directory.as_os_str());
    let mut command = utf16(OsStr::new(&format!("\"{exe}\" {arguments}")));
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: SW_HIDE.0 as u16,
        ..Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    // Explorer's launch path can pass foreground permission to the command instance.
    unsafe {
        if CreateProcessW(
            PCWSTR(executable.as_ptr()),
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NO_WINDOW,
            None,
            PCWSTR(directory.as_ptr()),
            &startup,
            &mut process,
        )
        .is_err()
        {
            return false;
        }
        let _ = CloseHandle(process.hThread);
        let _ = CloseHandle(process.hProcess);
    }
    true
}

// Chromium's exposed footer uses MSAA buttons. The fallback above is for views
// that do not expose the footer, including some minimized and tray states.
mod accessible {
    use super::Command;
    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM},
            System::Variant::VARIANT,
            UI::{Accessibility::*, WindowsAndMessaging::*},
        },
        core::{BOOL, Interface},
    };

    pub fn invoke(parent: HWND, command: Command) -> bool {
        let mut renderers = Vec::<HWND>::new();
        unsafe extern "system" fn visit(window: HWND, arg: LPARAM) -> BOOL {
            let mut buffer = [0u16; 64];
            let len = unsafe { GetClassNameW(window, &mut buffer) }.max(0) as usize;
            if buffer[..len]
                .iter()
                .copied()
                .eq("Chrome_RenderWidgetHostHWND".encode_utf16())
            {
                unsafe { &mut *(arg.0 as *mut Vec<HWND>) }.push(window);
            }
            true.into()
        }
        let _ = unsafe {
            EnumChildWindows(
                Some(parent),
                Some(visit),
                LPARAM((&mut renderers as *mut Vec<HWND>) as isize),
            )
        };
        for renderer in renderers {
            let mut raw = std::ptr::null_mut();
            if unsafe {
                AccessibleObjectFromWindow(
                    renderer,
                    OBJID_CLIENT.0 as u32,
                    &IAccessible::IID,
                    &mut raw,
                )
            }
            .is_err()
                || raw.is_null()
            {
                continue;
            }
            let root = unsafe { IAccessible::from_raw(raw) };
            if let Some(target) = find_footer(&root, command, 0, &mut 1200) {
                return unsafe { target.accDoDefaultAction(&VARIANT::from(0i32)) }.is_ok();
            }
        }
        false
    }

    fn children(node: &IAccessible) -> Vec<IAccessible> {
        let count = unsafe { node.accChildCount() }.unwrap_or(0).clamp(0, 256);
        let mut children = Vec::new();
        for index in 1..=count {
            if let Ok(child) = unsafe { node.get_accChild(&VARIANT::from(index)) }
                && let Ok(child) = child.cast::<IAccessible>()
            {
                children.push(child);
            }
        }
        children
    }

    fn name(node: &IAccessible) -> String {
        unsafe { node.get_accName(&VARIANT::from(0i32)) }
            .ok()
            .map_or(String::new(), |name| name.to_string())
    }

    fn find_footer(
        node: &IAccessible,
        command: Command,
        depth: usize,
        budget: &mut usize,
    ) -> Option<IAccessible> {
        if depth >= 24 || *budget == 0 {
            return None;
        }
        *budget -= 1;
        let list = children(node);
        for buttons in list.windows(3) {
            let previous = name(&buttons[0]);
            let toggle = name(&buttons[1]);
            let next = name(&buttons[2]);
            if previous.starts_with("上一首")
                && (toggle.starts_with("播放") || toggle.starts_with("暂停"))
                && next.starts_with("下一首")
            {
                return Some(
                    buttons[match command {
                        Command::Previous => 0,
                        Command::Toggle => 1,
                        Command::Next => 2,
                    }]
                    .clone(),
                );
            }
        }
        list.iter()
            .find_map(|child| find_footer(child, command, depth + 1, budget))
    }
}
