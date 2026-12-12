use crate::{
    popup::{self, Popup},
    shell,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    UI::Notifications::{
        KnownNotificationBindings,
        Management::{UserNotificationListener, UserNotificationListenerAccessStatus as Access},
        NotificationKinds, UserNotification,
    },
    Win32::{
        Foundation::{FILETIME, HINSTANCE, HWND, POINT, RECT, SYSTEMTIME},
        Globalization::*,
        Graphics::DirectWrite::*,
        System::{
            SystemInformation::GetLocalTime,
            Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime},
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
        UI::{
            Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{Result, s, w},
};

const CHINESE: [&str; 11] = [
    "〇", "一", "二", "三", "四", "五", "六", "七", "八", "九", "十",
];
const MONTHS: [&str; 12] = [
    "正", "二", "三", "四", "五", "六", "七", "八", "九", "十", "十一", "腊",
];
const NOTICE_LIST_TOP: f32 = 48.;
const NOTICE_LIST_LEFT: f32 = 14.5;
const NOTICE_CARD_GAP: f32 = 6.;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Tools,
    Calendar,
    Notices,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Tool(crate::workspace::Tool),
    Module(crate::workspace::Module),
    BackMonth,
    ForwardMonth,
    Today,
    Notices,
    Tools,
    Consent,
    Remove(usize),
}

pub enum Change {
    Tool(crate::workspace::Tool),
    Module(crate::workspace::Module),
    Tools,
    Notices,
}

pub(crate) mod tools;
pub struct Panel {
    content:tools::Content,
    symbols:Option<tools::Symbols>,
    popup: Popup,
    anchor: POINT,
    work: RECT,
    kind: Kind,
    today: SYSTEMTIME,
    month: (u16, u16),
    fonts: [IDWriteTextFormat; 7],
    snapshot: NoticeStatus,
    task: Option<Receiver<NoticeStatus>>,
    next_read: Instant,
    scroll: f32,
    cards: Vec<NoticeCard>,
    cards_height: f32,
    notice_view: f32,
    rows: Vec<([f32; 4], Hit)>,
    hovered: Option<Hit>,
    pressed: Option<Hit>,
    scroll_drag: Option<f32>,
    scroll_hover: bool,
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct NoticeStatus {
    access: Option<Access>,
    rows: Arc<[Notice]>,
    loaded: bool,
}

pub(crate) const SEEN_FILE: &str = "dock-notices-seen.json";

#[derive(Clone, Copy, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub(crate) struct NoticeKey {
    id: u32,
    created: i64,
}

impl NoticeStatus {
    fn matching<'a, 'b>(
        &'a self,
        tile: &'b shell::Tile,
        match_name: bool,
    ) -> impl Iterator<Item = &'a Notice> + use<'a, 'b> {
        let launch_id = tile.app.launch_item.strip_prefix("shell:AppsFolder\\");
        self.rows.iter().filter(move |notice| {
            notice.app_id.as_deref().is_some_and(|id| {
                id.eq_ignore_ascii_case(&tile.app.id)
                    || launch_id.is_some_and(|launch_id| launch_id.eq_ignore_ascii_case(id))
                    || tile.windows.iter().any(|window| {
                        window
                            .app_id
                            .as_deref()
                            .is_some_and(|window_id| window_id.eq_ignore_ascii_case(id))
                    })
                    || (id.eq_ignore_ascii_case("Tencent.QQMusic")
                        && crate::unread_badge::tile_matches(tile, &["qqmusic"]))
            }) || (match_name && notice.app.trim().eq_ignore_ascii_case(tile.app.name.trim()))
        })
    }

    pub fn for_tile<'a>(
        &'a self,
        tile: &shell::Tile,
        match_name: bool,
        seen: &HashSet<NoticeKey>,
    ) -> (usize, Option<&'a str>) {
        let mut matching = self
            .matching(tile, match_name)
            .filter(|notice| !seen.contains(&notice.key()));
        let Some(latest) = matching.next() else {
            return (0, None);
        };
        let title = latest.preview_title.as_deref().or_else(|| {
            (!(is_wechat_label(&latest.app) && is_wechat_label(&latest.title)))
                .then_some(latest.title.as_str())
        });
        (1 + matching.count(), title)
    }

    pub(crate) fn acknowledge(
        &self,
        tile: &shell::Tile,
        before: i64,
        seen: &mut HashSet<NoticeKey>,
    ) -> bool {
        let count = seen.len();
        seen.extend(
            self.matching(tile, crate::unread_badge::is_messenger(tile))
                .filter(|notice| notice.created <= before)
                .map(Notice::key),
        );
        seen.len() != count
    }

    pub(crate) fn prune_seen(&self, seen: &mut HashSet<NoticeKey>) -> bool {
        if !self.loaded
            || self.access != Some(Access::Allowed)
            || self.rows.is_empty()
            || seen.is_empty()
        {
            return false;
        }
        let count = seen.len();
        seen.retain(|key| self.rows.iter().any(|notice| notice.key() == *key));
        seen.len() != count
    }
}

#[derive(Clone, PartialEq)]
struct Notice {
    id: u32,
    created: i64,
    app: String,
    app_id: Option<String>,
    title: String,
    body: String,
    preview_title: Option<String>,
}

impl Notice {
    fn key(&self) -> NoticeKey {
        NoticeKey {
            id: self.id,
            created: self.created,
        }
    }
}

struct NoticeCard {
    title: IDWriteTextLayout,
    body: Option<IDWriteTextLayout>,
    title_height: f32,
    height: f32,
}

impl Panel {
    pub fn open(
        kind: Kind,
        instance: HINSTANCE,
        anchor: POINT,
        work: RECT,
        scale: f32,
        tint: [u8; 4],
        snapshot: NoticeStatus,
        content:tools::Content,
    ) -> Result<Self> {
        let today = unsafe { GetLocalTime() };
        let (width, height, title) = match kind {
            Kind::Tools => (328., content.height(), w!("Pudding Quick Tools")),
            Kind::Calendar => (328., 371., w!("Pudding Rust Calendar")),
            Kind::Notices => (328., 96., w!("Pudding Rust Notifications")),
        };
        let scale = scale.min(((work.right - work.left) as f32 - 16. * scale) / width);
        let scale=if kind==Kind::Tools{scale.min(((anchor.y-work.top-8) as f32/height).max(0.25))}else{scale};
        let mut popup = Popup::new(instance, title, width, height, scale, Some(tint))?;
        popup.place_above(anchor, work, true);
        let center = |size, weight| -> Result<IDWriteTextFormat> {
            let format = popup::font(size, scale, weight)?;
            unsafe {
                format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            }
            Ok(format)
        };
        let mut panel = Self {
            symbols:if kind==Kind::Tools {Some(tools::Symbols::new(&popup)?)}else{None},content,
            popup,
            anchor,
            work,
            kind,
            today,
            month: (today.wYear, today.wMonth),
            fonts: [
                popup::font(16., scale, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                popup::font(12., scale, DWRITE_FONT_WEIGHT_NORMAL)?,
                center(11., DWRITE_FONT_WEIGHT_NORMAL)?,
                center(12., DWRITE_FONT_WEIGHT_NORMAL)?,
                center(12., DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                center(19., DWRITE_FONT_WEIGHT_NORMAL)?,
                popup::font(13., scale, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
            ],
            snapshot,
            task: None,
            next_read: Instant::now(),
            scroll: 0.,
            cards: Vec::new(),
            cards_height: 0.,
            notice_view: 0.,
            rows: Vec::new(),
            hovered: None,
            pressed: None,
            scroll_drag: None,
            scroll_hover: false,
        };
        if kind == Kind::Notices {
            panel.resize_notices()?;
            panel.read();
        }
        panel.paint()?;
        Ok(panel)
    }

    pub fn hwnd(&self) -> HWND {
        self.popup.hwnd()
    }
    pub fn contains(&self, point: POINT) -> bool {
        self.popup.local(point).is_some()
    }
    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub(crate) fn notice_snapshot(&self) -> Option<NoticeStatus> {
        (self.kind == Kind::Notices && self.snapshot.loaded).then(|| self.snapshot.clone())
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

    pub fn poll(&mut self, now: Instant) -> Result<()> {
        self.popup.tick(now)?;
        if self.kind==Kind::Tools{return Ok(())}
        if self.kind == Kind::Calendar {
            let today = unsafe { GetLocalTime() };
            if (self.today.wYear, self.today.wMonth, self.today.wDay)
                != (today.wYear, today.wMonth, today.wDay)
            {
                if self.month == (self.today.wYear, self.today.wMonth) {
                    self.month = (today.wYear, today.wMonth);
                }
                self.today = today;
                self.paint()?;
            }
        } else {
            if let Some(task) = &self.task {
                match task.try_recv() {
                    Ok(state) => {
                        self.task = None;
                        if self.snapshot != state {
                            self.snapshot = state;
                            self.resize_notices()?;
                            self.paint()?;
                        }
                    }
                    Err(TryRecvError::Disconnected) => self.task = None,
                    Err(TryRecvError::Empty) => {}
                }
            }
            if now >= self.next_read && self.task.is_none() {
                self.read();
            }
        }
        Ok(())
    }

    fn resize_notices(&mut self) -> Result<()> {
        self.cards.clear();
        self.cards_height = 0.;
        let p = &self.popup;
        if !self.snapshot.rows.is_empty() {
            let factory: IDWriteFactory =
                unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
            let format = |size, weight| -> Result<IDWriteTextFormat> {
                let text = popup::font(size, p.scale, weight)?;
                unsafe {
                    text.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
                    text.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
                }
                Ok(text)
            };
            let title = format(13., DWRITE_FONT_WEIGHT_MEDIUM)?;
            let body = format(12., DWRITE_FONT_WEIGHT_NORMAL)?;
            let layout =
                |text: &str, format: &IDWriteTextFormat| -> Result<(IDWriteTextLayout, f32)> {
                    let text: Vec<u16> = text.encode_utf16().collect();
                    let layout = unsafe {
                        factory.CreateTextLayout(
                            &text,
                            format,
                            p.pixel(p.width - 92.),
                            p.pixel(4096.),
                        )?
                    };
                    let mut metrics = DWRITE_TEXT_METRICS::default();
                    unsafe { layout.GetMetrics(&mut metrics)? };
                    Ok((layout, metrics.height / p.scale))
                };
            for notice in self.snapshot.rows.iter() {
                let (title, title_height) = layout(&notice.title, &title)?;
                let (body, body_height) = if notice.body.is_empty() {
                    (None, 0.)
                } else {
                    let (body, height) = layout(&notice.body, &body)?;
                    (Some(body), height + 3.)
                };
                let height = 40. + title_height + body_height;
                self.cards.push(NoticeCard {
                    title,
                    body,
                    title_height,
                    height,
                });
                self.cards_height += height + NOTICE_CARD_GAP;
            }
        }
        let screen_max = ((self.anchor.y - self.work.top) as f32 / p.scale - 62.).clamp(0., 390.);
        self.notice_view = self.cards_height.min(screen_max);
        self.scroll = self
            .scroll
            .min((self.cards_height - self.notice_view).max(0.));
        let height = if self.snapshot.rows.is_empty() {
            if matches!(
                self.snapshot.access,
                Some(Access::Unspecified | Access::Denied)
            ) {
                122.
            } else {
                96.
            }
        } else {
            NOTICE_LIST_TOP + self.notice_view + 14.
        };
        if (height - self.popup.height).abs() < 0.1 {
            return Ok(());
        }
        self.popup.resize(height)?;
        self.popup.place_above(self.anchor, self.work, true);
        Ok(())
    }

    fn read(&mut self) {
        self.next_read = Instant::now() + Duration::from_secs(3);
        self.submit(read_notifications);
    }

    fn submit(&mut self, read: impl FnOnce() -> NoticeStatus + Send + 'static) {
        self.task = Some(read_background(read));
    }

    pub fn scroll(&mut self, delta: i32) -> Result<()> {
        if self.kind == Kind::Notices {
            let next = (self.scroll - 54. * delta as f32)
                .clamp(0., (self.cards_height - self.notice_view).max(0.));
            if next != self.scroll {
                self.scroll = next;
                self.paint()?;
            }
        }
        Ok(())
    }

    pub fn dragging(&self) -> bool {
        self.scroll_drag.is_some()
    }

    fn scrollbar_geometry(&self) -> Option<(f32, f32, f32, f32)> {
        if self.kind != Kind::Notices
            || self.cards_height <= self.notice_view
            || self.notice_view <= 0.
        {
            return None;
        }
        let track_top = NOTICE_LIST_TOP + 4.;
        let track_height = (self.notice_view - 4.).max(1.);
        let thumb_height = (track_height * self.notice_view / self.cards_height)
            .max(24.)
            .min(track_height);
        let max_scroll = (self.cards_height - self.notice_view).max(1.);
        let travel = (track_height - thumb_height).max(0.);
        let thumb_top = track_top + travel * (self.scroll / max_scroll);
        Some((track_top, track_height, thumb_top, thumb_height))
    }

    fn in_scrollbar(&self, point: POINT) -> Option<(f32, f32, f32, f32, f32)> {
        let (track_top, track_height, thumb_top, thumb_height) = self.scrollbar_geometry()?;
        let (x, y) = self.popup.local(point)?;
        let right = self.popup.width;
        if x >= right - 20.
            && x <= right - 4.
            && y >= NOTICE_LIST_TOP
            && y <= NOTICE_LIST_TOP + self.notice_view
        {
            Some((y, track_top, track_height, thumb_top, thumb_height))
        } else {
            None
        }
    }

    fn set_scroll_from_thumb(&mut self, thumb_top: f32, track_top: f32, track_height: f32, thumb_height: f32) -> bool {
        let max_scroll = (self.cards_height - self.notice_view).max(0.);
        let travel = (track_height - thumb_height).max(0.);
        let next = if travel > 0. {
            ((thumb_top - track_top) / travel).clamp(0., 1.) * max_scroll
        } else {
            0.
        };
        if (next - self.scroll).abs() > 0.05 {
            self.scroll = next;
            true
        } else {
            false
        }
    }

    pub fn down(&mut self, point: POINT) -> Result<()> {
        if let Some((y, track_top, track_height, thumb_top, thumb_height)) =
            self.in_scrollbar(point)
        {
            let grab = if y >= thumb_top && y <= thumb_top + thumb_height {
                y - thumb_top
            } else {
                let target_top = (y - thumb_height / 2.)
                    .clamp(track_top, track_top + (track_height - thumb_height).max(0.));
                self.set_scroll_from_thumb(target_top, track_top, track_height, thumb_height);
                thumb_height / 2.
            };
            self.scroll_drag = Some(grab);
            self.scroll_hover = true;
            self.hovered = None;
            self.pressed = None;
            unsafe {
                SetCapture(self.popup.hwnd());
            }
            self.paint()?;
            return Ok(());
        }
        self.feedback(point, true)
    }

    pub fn drag(&mut self, point: POINT) -> Result<()> {
        let Some(grab) = self.scroll_drag else {
            return Ok(());
        };
        let Some((track_top, track_height, _, thumb_height)) = self.scrollbar_geometry() else {
            self.scroll_drag = None;
            let _ = unsafe { ReleaseCapture() };
            return Ok(());
        };
        let local_y = (point.y - self.popup.origin.y) as f32 / self.popup.scale;
        if self.set_scroll_from_thumb(local_y - grab, track_top, track_height, thumb_height) {
            self.paint()?;
        }
        Ok(())
    }

    pub fn cancel_drag(&mut self) -> Result<()> {
        if self.scroll_drag.take().is_some() {
            self.paint()?;
        }
        Ok(())
    }

    fn hit(&self, point: POINT) -> Option<Hit> {
        let (x, y) = self.popup.local(point)?;
        self.rows
            .iter()
            .find(|(bounds, _)| x >= bounds[0] && x < bounds[2] && y >= bounds[1] && y < bounds[3])
            .map(|(_, hit)| *hit)
    }

    pub fn feedback(&mut self, point: POINT, held: bool) -> Result<()> {
        if self.scroll_drag.is_some() {
            if held {
                return self.drag(point);
            }
            self.scroll_drag = None;
            let _ = unsafe { ReleaseCapture() };
            self.scroll_hover = self.in_scrollbar(point).is_some();
            self.paint()?;
            return Ok(());
        }
        let scroll_hover = self.in_scrollbar(point).is_some();
        let hovered = if scroll_hover { None } else { self.hit(point) };
        let pressed = held.then_some(hovered).flatten();
        if self.hovered != hovered || self.pressed != pressed || self.scroll_hover != scroll_hover {
            self.hovered = hovered;
            self.pressed = pressed;
            self.scroll_hover = scroll_hover;
            self.paint()?;
        }
        Ok(())
    }

    pub fn click(&mut self, point: POINT) -> Result<Option<Change>> {
        if self.scroll_drag.take().is_some() {
            let _ = unsafe { ReleaseCapture() };
            self.scroll_hover = self.in_scrollbar(point).is_some();
            self.paint()?;
            return Ok(None);
        }
        self.pressed = None;
        let Some(hit) = self.hit(point) else {
            self.paint()?;
            return Ok(None);
        };
        match hit {
            Hit::Tool(t)=>return Ok(Some(Change::Tool(t))),
            Hit::Module(m)=>return Ok(Some(Change::Module(m))),
            Hit::Tools=>return Ok(Some(Change::Tools)),
            Hit::BackMonth | Hit::ForwardMonth => {
                let (year, month) = self.month;
                let at = i32::from(year) * 12 + i32::from(month - 1);
                let next = (at + if matches!(hit, Hit::BackMonth) { -1 } else { 1 })
                    .clamp(12, 9999 * 12 + 11);
                self.month = ((next / 12) as u16, (next % 12 + 1) as u16);
            }
            Hit::Today => self.month = (self.today.wYear, self.today.wMonth),
            Hit::Notices => return Ok(Some(Change::Notices)),
            Hit::Consent if self.snapshot.access == Some(Access::Denied) => {
                let _ = shell::launch(
                    "ms-settings:privacy-notifications",
                    "",
                    "",
                    "",
                    SW_SHOWNORMAL.0,
                );
            }
            Hit::Consent => {
                if let Ok(request) = UserNotificationListener::Current()
                    .and_then(|listener| listener.RequestAccessAsync())
                {
                    self.submit(move || {
                        let _ = request.join();
                        read_notifications()
                    });
                }
            }
            Hit::Remove(index) => {
                if let Some(notice) = self.snapshot.rows.get(index) {
                    let (id, created) = (notice.id, notice.created);
                    self.submit(move || {
                        if let Ok(listener) = UserNotificationListener::Current()
                            && listener.GetAccessStatus().ok() == Some(Access::Allowed)
                            && listener
                                .GetNotification(id)
                                .ok()
                                .and_then(|notice| notice.CreationTime().ok())
                                .is_some_and(|time| time.UniversalTime == created)
                        {
                            let _ = listener.RemoveNotification(id);
                        }
                        read_notifications()
                    });
                }
            }
        }
        self.paint()?;
        Ok(None)
    }

    fn paint(&mut self) -> Result<()> {
        self.rows.clear();
        self.popup.surface()?;
        if self.kind==Kind::Tools{return self.paint_tools()}
        let p = &self.popup;
        let button = |hit, bounds, filled| {
            let alpha = if self.pressed == Some(hit) {
                if p.light { 30 } else { 38 }
            } else if self.hovered == Some(hit) || filled {
                if p.light { 18 } else { 26 }
            } else {
                return;
            };
            let shade = if p.light { 0 } else { 255 };
            p.tile(bounds, 7., [shade, shade, shade, alpha]);
        };
        let [title, text, small, number, selected, arrow, month] = &self.fonts;
        if self.kind == Kind::Calendar {
            let date = self.today;
            p.text(
                &format!(
                    "{}月{}日，星期{}",
                    date.wMonth,
                    date.wDay,
                    if date.wDayOfWeek == 0 {
                        "日"
                    } else {
                        CHINESE[date.wDayOfWeek as usize]
                    }
                ),
                [21., 16., 307., 41.],
                p.ink(),
                title,
            );
            if let Some(lunar) = lunar_date(date) {
                p.text(&lunar, [21., 40., 307., 59.], p.muted(), text);
            }
            p.text(
                &format!("{} 年 {} 月", self.month.0, self.month.1),
                [21., 69., 218., 97.],
                p.ink(),
                month,
            );
            let previous = [254., 70., 283., 97.];
            let next = [283., 70., 312., 97.];
            button(Hit::BackMonth, previous, false);
            button(Hit::ForwardMonth, next, false);
            p.text("‹", previous, p.ink(), arrow);
            p.text("›", next, p.ink(), arrow);
            self.rows
                .extend([(previous, Hit::BackMonth), (next, Hit::ForwardMonth)]);
            let cell = (p.width - 28.) / 7.;
            for (index, day) in ["一", "二", "三", "四", "五", "六", "日"]
                .into_iter()
                .enumerate()
            {
                let left = 14. + index as f32 * cell;
                p.text(day, [left, 103., left + cell, 133.], p.muted(), small);
            }
            let offset = month_offset(self.month.0, self.month.1);
            for day in 1..=days(self.month.0, self.month.1) {
                let index = offset + day - 1;
                let x = 14. + (index % 7) as f32 * cell;
                let y = 133. + (index / 7) as f32 * 30.;
                let today = (self.month.0, self.month.1, day as u16)
                    == (date.wYear, date.wMonth, date.wDay);
                if today {
                    p.tile([x + 3., y + 1., x + cell - 3., y + 29.], 6., p.hover());
                }
                p.text(
                    &day.to_string(),
                    [x, y, x + cell, y + 30.],
                    p.ink(),
                    if today { selected } else { number },
                );
            }
            let y = 322.;
            let shade = if p.light { 0 } else { 255 };
            p.tile([18., y, 309., y + 1.], 0., [shade, shade, shade, 24]);
            let today = [15., y + 7., 62., y + 34.];
            let notices = [266., y + 7., 313., y + 34.];
            if self.content.config.has_tools(){
                let b=[126.,y+7.,202.,y+34.];
                button(Hit::Tools,b,false);p.text("快捷工具",b,p.ink(),number);self.rows.push((b,Hit::Tools));
            }
            button(Hit::Today, today, false);
            button(Hit::Notices, notices, false);
            p.text("今天", today, p.ink(), number);
            p.text("通知", notices, p.ink(), number);
            self.rows
                .extend([(today, Hit::Today), (notices, Hit::Notices)]);
        } else {
            let right = p.width - 13.;
            p.text("通知", [17., 14., 188., 43.], p.ink(), title);
            if self.snapshot.rows.is_empty() {
                let state = if !self.snapshot.loaded {
                    "正在读取通知…"
                } else {
                    match self.snapshot.access {
                        Some(Access::Unspecified) => {
                            "允许 Pudding 读取 Windows 通知后，可在这里查看。"
                        }
                        Some(Access::Denied) => "Windows 尚未允许 Pudding 读取通知。",
                        Some(Access::Allowed) => "暂无通知",
                        _ => "暂时无法读取 Windows 通知。",
                    }
                };
                p.text(state, [17., 41., right, 71.], p.muted(), text);
                if matches!(
                    self.snapshot.access,
                    Some(Access::Unspecified | Access::Denied)
                ) {
                    button(Hit::Consent, [14., 79., 108., 108.], true);
                    p.text(
                        if self.snapshot.access == Some(Access::Denied) {
                            "权限设置"
                        } else {
                            "允许访问"
                        },
                        [23., 79., 107., 108.],
                        p.ink(),
                        text,
                    );
                    self.rows.push(([14., 79., 108., 108.], Hit::Consent));
                }
            } else {
                let bottom = NOTICE_LIST_TOP + self.notice_view;
                let shade = if p.light { 0 } else { 255 };
                let card_right = p.width - 22.;
                p.canvas
                    .clip(p.rect([0., NOTICE_LIST_TOP, p.width, bottom]));
                let mut y = NOTICE_LIST_TOP - self.scroll;
                for (index, (notice, card)) in
                    self.snapshot.rows.iter().zip(&self.cards).enumerate()
                {
                    if y >= bottom {
                        break;
                    }
                    let end = y + card.height;
                    if end > NOTICE_LIST_TOP {
                        let bounds = [NOTICE_LIST_LEFT, y, card_right, end];
                        p.tile(bounds, 10., [shade, shade, shade, 20]);
                        p.stroke(bounds, 10., [shade, shade, shade, 18]);
                        p.text(
                            &notice.app,
                            [26.5, y + 9., card_right - 105., y + 26.],
                            p.muted(),
                            text,
                        );
                        p.text(
                            &notice_time(notice.created, self.today),
                            [card_right - 82., y + 9., card_right - 37., y + 26.],
                            p.muted(),
                            small,
                        );
                        p.canvas.text_layout(
                            p.point([26.5, y + 29.]),
                            &card.title,
                            crate::graphics::rgba_color(p.ink()),
                        );
                        if let Some(body) = &card.body {
                            p.canvas.text_layout(
                                p.point([26.5, y + 32. + card.title_height]),
                                body,
                                crate::graphics::rgba_color(p.muted()),
                            );
                        }
                        let dismiss = [card_right - 38., y + 10., card_right - 14., y + 34.];
                        button(Hit::Remove(index), dismiss, false);
                        p.text("×", dismiss, p.ink(), selected);
                        let hit = [
                            dismiss[0],
                            dismiss[1].max(NOTICE_LIST_TOP),
                            dismiss[2],
                            dismiss[3].min(bottom),
                        ];
                        if hit[1] < hit[3] {
                            self.rows.push((hit, Hit::Remove(index)));
                        }
                    }
                    y = end + NOTICE_CARD_GAP;
                }
                p.canvas.unclip();
                if let Some((_, _, thumb_top, thumb_height)) = self.scrollbar_geometry() {
                    let active = self.scroll_drag.is_some();
                    let bar_w = if active || self.scroll_hover { 4.5 } else { 3.5 };
                    let left = p.width - 14. - (bar_w - 3.5) / 2.;
                    let alpha = if active {
                        96
                    } else if self.scroll_hover {
                        72
                    } else {
                        44
                    };
                    p.tile(
                        [left, thumb_top, left + bar_w, thumb_top + thumb_height],
                        bar_w / 2.,
                        [shade, shade, shade, alpha],
                    );
                }
            }
        }
        p.canvas.finish()?;
        self.popup.show()
    }
}

pub(crate) fn prefetch_notices() -> Receiver<NoticeStatus> {
    read_background(read_notifications)
}

fn read_background(read: impl FnOnce() -> NoticeStatus + Send + 'static) -> Receiver<NoticeStatus> {
    let (send, receive) = mpsc::sync_channel(1);
    thread::spawn(move || {
        if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
            let _ = send.send(read());
            unsafe { RoUninitialize() };
        }
    });
    receive
}

fn read_notifications() -> NoticeStatus {
    let mut output = NoticeStatus {
        loaded: true,
        ..Default::default()
    };
    if let Ok(listener) = UserNotificationListener::Current() {
        output.access = listener.GetAccessStatus().ok();
        if output.access == Some(Access::Allowed)
            && let Ok(notices) = listener
                .GetNotificationsAsync(NotificationKinds::Toast)
                .and_then(|op| op.join())
        {
            let mut rows: Vec<_> = notices.into_iter().filter_map(read_notice).collect();
            rows.sort_by_key(|notice| std::cmp::Reverse((notice.created, notice.id)));
            output.rows = rows.into();
        }
    }
    output
}

fn read_notice(notice: UserNotification) -> Option<Notice> {
    let id = notice.Id().ok()?;
    let created = notice.CreationTime().ok()?.UniversalTime;
    let app_info = notice.AppInfo();
    let app_id = app_info
        .as_ref()
        .ok()
        .and_then(|app| app.AppUserModelId().ok())
        .map(|id| id.to_string_lossy());
    let app = app_info
        .and_then(|app| app.DisplayInfo())
        .and_then(|info| info.DisplayName())
        .ok()
        .map_or_else(|| "应用通知".into(), |name| name.to_string_lossy());
    let visual = notice.Notification().ok()?.Visual().ok()?;
    let binding = KnownNotificationBindings::ToastGeneric()
        .and_then(|key| visual.GetBinding(&key))
        .or_else(|_| visual.Bindings()?.GetAt(0))
        .ok()?;
    let mut elements = binding
        .GetTextElements()
        .ok()?
        .into_iter()
        .filter_map(|element| element.Text().ok())
        .map(|element| element.to_string_lossy().trim().to_string())
        .filter(|element| !element.is_empty());
    let title = elements.next().unwrap_or_else(|| "通知".into());
    let body = elements.collect::<Vec<_>>();
    let preview_title = wechat_preview_title(&app, &title, &body);
    Some(Notice {
        id,
        created,
        app,
        app_id,
        title,
        body: body.join(" "),
        preview_title,
    })
}

fn is_wechat_label(name: &str) -> bool {
    let name = name.trim();
    name == "微信" || name.eq_ignore_ascii_case("WeChat") || name.eq_ignore_ascii_case("Weixin")
}

fn wechat_preview_title(app: &str, title: &str, rows: &[String]) -> Option<String> {
    if !is_wechat_label(app) || !is_wechat_label(title) {
        return None;
    }
    let conversation = rows.first()?;
    if is_wechat_label(conversation)
        || matches!(
            conversation.as_str(),
            "新消息" | "你有一条新消息" | "收到一条新消息" | "New message"
        )
    {
        return None;
    }
    let sender = rows
        .get(1)
        .and_then(|message| {
            message
                .split_once(" : ")
                .or_else(|| message.split_once("： "))
        })
        .map(|(sender, _)| sender.trim())
        .filter(|sender| !sender.is_empty() && sender.chars().count() <= 24)
        .filter(|sender| *sender != conversation);
    Some(sender.map_or_else(
        || conversation.clone(),
        |sender| format!("{conversation} · {sender}"),
    ))
}

#[cfg(test)]
mod notification_tests {
    use super::*;
    use crate::appearance::App;

    #[test]
    fn wechat_preview_uses_conversation_and_sender_without_the_message() {
        let group = ["项目群".into(), "小林 : 见附件".into()];
        let direct = ["小林".into(), "见附件".into()];
        let hidden = ["你有一条新消息".into()];
        assert_eq!(
            wechat_preview_title("微信", "微信", &group).as_deref(),
            Some("项目群 · 小林")
        );
        assert_eq!(
            wechat_preview_title("微信", "微信", &direct).as_deref(),
            Some("小林")
        );
        assert_eq!(
            wechat_preview_title("微信", "微信", &direct[..1]).as_deref(),
            Some("小林")
        );
        assert_eq!(wechat_preview_title("微信", "微信", &hidden), None);
        assert_eq!(wechat_preview_title("QQ", "微信", &group), None);
    }

    #[test]
    fn qq_music_notifications_match_both_pins_and_running_executables() {
        let toast = |app_id: &str, title: &str| Notice {
            id: 0,
            created: 0,
            app: "Tencent".into(),
            app_id: Some(app_id.into()),
            title: title.into(),
            body: String::new(),
            preview_title: None,
        };
        let status = NoticeStatus {
            rows: [
                toast("QQ", "Chat"),
                toast("Tencent.QQMusic", "Latest music notification"),
                toast("Tencent.QQMusic", "Earlier music notification"),
            ]
            .into(),
            ..Default::default()
        };
        let tile = |id, name, launch| shell::Tile {
            app: App::new(id, name, launch),
            windows: Vec::new(),
            indicator: shell::Indicator::Closed,
        };
        let pinned = tile(
            "Tencent.QQMusic",
            "QQ音乐",
            r"shell:AppsFolder\Tencent.QQMusic",
        );
        let path = r"C:\Tencent\QQMusic\QQMusic.exe";
        let running = tile(path, "QQ音乐", path);
        let chat = tile("QQ", "QQ", r"shell:AppsFolder\QQ");

        for tile in [&pinned, &running] {
            assert_eq!(
                status.for_tile(tile, false, &HashSet::new()),
                (2, Some("Latest music notification"))
            );
        }
        assert_eq!(
            status.for_tile(&chat, true, &HashSet::new()),
            (1, Some("Chat"))
        );
    }

    #[test]
    fn acknowledging_a_visit_keeps_newer_notifications_and_other_apps() {
        let toast = |app: &str, created, title: &str| Notice {
            id: 1,
            created,
            app: app.into(),
            app_id: Some(app.into()),
            title: title.into(),
            body: String::new(),
            preview_title: None,
        };
        let status = NoticeStatus {
            rows: [
                toast("QQ", 30, "New QQ"),
                toast("Other", 20, "Other app"),
                toast("QQ", 10, "Old QQ"),
            ]
            .into(),
            ..Default::default()
        };
        let tile = |id| shell::Tile {
            app: App::new(id, id, id),
            windows: Vec::new(),
            indicator: shell::Indicator::Closed,
        };
        let mut seen = HashSet::new();
        assert!(status.acknowledge(&tile("QQ"), 15, &mut seen));
        assert_eq!(
            status.for_tile(&tile("QQ"), false, &seen),
            (1, Some("New QQ"))
        );
        assert_eq!(
            status.for_tile(&tile("Other"), false, &seen),
            (1, Some("Other app"))
        );
        assert!(status.acknowledge(&tile("QQ"), 30, &mut seen));
        assert_eq!(status.for_tile(&tile("QQ"), false, &seen), (0, None));
    }
}

fn notice_time(created: i64, today: SYSTEMTIME) -> String {
    let time = created as u64;
    let file = FILETIME {
        dwLowDateTime: time as u32,
        dwHighDateTime: (time >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    if unsafe {
        FileTimeToSystemTime(&file, &mut utc).is_ok()
            && SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_ok()
    } {
        if (local.wYear, local.wMonth, local.wDay) == (today.wYear, today.wMonth, today.wDay) {
            format!("{:02}:{:02}", local.wHour, local.wMinute)
        } else {
            format!(
                "{}月{}日 {:02}:{:02}",
                local.wMonth, local.wDay, local.wHour, local.wMinute
            )
        }
    } else {
        String::new()
    }
}

fn month_offset(year: u16, month: u16) -> u32 {
    let y = i32::from(year) - i32::from(month < 3);
    let methods = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    ((y + y / 4 - y / 100 + y / 400 + methods[(month - 1) as usize] + 7) % 7) as u32
}

fn days(year: u16, month: u16) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn lunar_date(date: SYSTEMTIME) -> Option<String> {
    let mut value = FILETIME::default();
    let date = SYSTEMTIME {
        wHour: 12,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
        ..date
    };
    unsafe { SystemTimeToFileTime(&date, &mut value) }.ok()?;
    let ticks = (u64::from(value.dwHighDateTime) << 32) | u64::from(value.dwLowDateTime);
    let instant = ticks as f64 / 10_000. - 11_644_473_600_000.;
    let mut error = UErrorCode(0);
    let zone = [71u16, 77, 84];
    unsafe {
        let calendar = ucal_open(
            zone.as_ptr(),
            3,
            s!("zh_CN@calendar=chinese"),
            UCAL_DEFAULT,
            &mut error,
        );
        if calendar.is_null() || error.0 > 0 {
            return None;
        }
        ucal_setMillis(calendar, instant, &mut error);
        let leap = ucal_get(calendar.cast(), UCAL_IS_LEAP_MONTH, &mut error) != 0;
        let month = ucal_get(calendar.cast(), UCAL_MONTH, &mut error);
        let day = ucal_get(calendar.cast(), UCAL_DATE, &mut error);
        ucal_close(calendar);
        if error.0 > 0 || !(0..12).contains(&month) || !(1..=30).contains(&day) {
            return None;
        }
        let day = match day {
            1..=10 => format!("初{}", CHINESE[day as usize]),
            11..=19 => format!("十{}", CHINESE[day as usize - 10]),
            20 => "二十".into(),
            21..=29 => format!("廿{}", CHINESE[day as usize - 20]),
            _ => "三十".into(),
        };
        Some(format!(
            "{}{}月{}",
            if leap { "闰" } else { "" },
            MONTHS[month as usize],
            day
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn civil_and_lunar_calendar_match_the_existing_dock_dates() {
        let date = SYSTEMTIME {
            wYear: 2026,
            wMonth: 11,
            wDay: 26,
            ..Default::default()
        };
        assert_eq!(month_offset(2026, 11), 6);
        assert_eq!(days(2024, 2), 29);
        assert_eq!(days(2100, 2), 28);
        assert_eq!(lunar_date(date).as_deref(), Some("十月十八"));
    }
}
