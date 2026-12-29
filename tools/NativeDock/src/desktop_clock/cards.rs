mod formats;
pub(crate) mod station;
use super::{
    SYSTEMTIME,
    layout::{Shape, Widget},
};
use crate::{
    graphics::{Drawing, rgba_color},
    media_control::Track,
    popup,
    workspace::{info::Info, monitor::Sample},
};
use Widget::*;
use std::sync::Arc;
use windows::{Win32::Graphics::DirectWrite::*, core::Result};

#[derive(PartialEq)]
pub enum Content {
    Launcher(u64, f32),
    Time(SYSTEMTIME),
    Forecast(String, String, String, Arc<crate::workspace::info::Outlook>),
    Day(u16, u16, u16, u16),
    Month(u16, u16, u16, u16, bool),
    Progress {
        today: u16,
        week: u16,
        pay: u16,
        status: String,
        start: String,
        end: String,
    },
    Words(String, String, bool),
    Saying(String, bool),
    Link {
        title: String,
        url: String,
        icon: String,
        hide_title: bool,
    },
    Event(String, String, i32),
    Playing(String, String, Arc<[u8]>, bool),
    Stats(Sample),
    Timer(String, String),
    QuickTool(QuickKind, u8),
    Station(station::Card),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickKind {
    Clipboard,
    Shelf,
    Scene,
}
fn days(y: u16, m: u16) -> u16 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}
fn serial(y: u16, m: u16, d: u16) -> i32 {
    let years = y as i32 - 1;
    years * 365 + years / 4 - years / 100
        + years / 400
        + (1..m).map(|n| days(y, n) as i32).sum::<i32>()
        + d as i32
}
pub(crate) fn date(s: &str) -> Option<(u16, u16, u16)> {
    let mut p = s.split('-');
    let y = p.next()?.parse().ok()?;
    let m = p.next()?.parse().ok()?;
    let d = p.next()?.parse().ok()?;
    (p.next().is_none()
        && (1..=9999).contains(&y)
        && (1..=12).contains(&m)
        && (1..=days(y, m)).contains(&d))
    .then_some((y, m, d))
}
pub(crate) fn minutes(s: &str) -> Option<u16> {
    let (a, b) = s.split_once(':')?;
    let h = a.parse::<u16>().ok()?;
    let m = b.parse::<u16>().ok()?;
    if h < 24 && m < 60 {
        Some(h * 60 + m)
    } else {
        None
    }
}
fn payday(y: u16, m: u16, d: u16, pay: u16) -> u16 {
    let this = days(y, m);
    if d <= pay.min(this) {
        pay.min(this) - d
    } else {
        this - d + pay.min(days(if m == 12 { y + 1 } else { y }, m % 12 + 1))
    }
}
const WEEK: [&str; 7] = [
    "星期日",
    "星期一",
    "星期二",
    "星期三",
    "星期四",
    "星期五",
    "星期六",
];

/// The exact text shown and copied while the first request is in flight.
pub fn quote_text(info: Option<&Info>) -> &str {
    info.map(|i| i.quote.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("落霞与孤鹜齐飞，秋水共长天一色。")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassicAction {
    CopyQuote,
    Refresh,
    OpenBookmark,
    OpenClipboard,
    OpenShelf,
    SwitchScene(u8),
    MusicPrev,
    MusicToggle,
    MusicNext,
    Edit,
}

// The face renderer uses percentages [left, top, width, height]. Keep its
// header button rectangles and the corresponding desktop hit areas together.
const QUOTE_COPY: [f32; 4] = [66., 7., 14., 13.];
const WEATHER_REFRESH: [f32; 4] = [61., 8., 16., 14.];

/// Coordinates are fractions of the artwork, excluding label and side gutters.
pub fn classic_action(kind: Widget, shape: Option<Shape>, [x, y]: [f32; 2]) -> ClassicAction {
    let header_hit = |[l, t, w, h]: [f32; 4]| {
        let (x, y) = (100. * x, 100. * y);
        x >= l && x < l + w && y >= 0. && y < t + h
    };
    match kind {
        Quote if header_hit(QUOTE_COPY) => ClassicAction::CopyQuote,
        Quote => ClassicAction::Refresh,
        Weather if shape == Some(Shape::Square) && header_hit(WEATHER_REFRESH) => {
            ClassicAction::Refresh
        }
        Music => {
            let wide_like = matches!(shape, Some(Shape::Wide | Shape::Banner));
            if wide_like && y >= 0.56 {
                if (0.44..0.61).contains(&x) {
                    return ClassicAction::MusicPrev;
                }
                if (0.61..0.77).contains(&x) {
                    return ClassicAction::MusicToggle;
                }
                if (0.77..0.96).contains(&x) {
                    return ClassicAction::MusicNext;
                }
            } else if !wide_like && y >= 0.72 {
                if x < 0.37 {
                    return ClassicAction::MusicPrev;
                }
                if x <= 0.63 {
                    return ClassicAction::MusicToggle;
                }
                return ClassicAction::MusicNext;
            }
            ClassicAction::Edit
        }
        Bookmark => ClassicAction::OpenBookmark,
        Clipboard => ClassicAction::OpenClipboard,
        Shelf => ClassicAction::OpenShelf,
        Scene => {
            if shape == Some(Shape::Square) {
                // 2x2: top row (y 0.34..0.63) has 3 pills (0,1,2); bottom row (y 0.64..0.94) has 2 pills (3,4)
                if (0.32..0.64).contains(&y) {
                    let col = ((x - 0.09) / 0.82 * 3.).floor().clamp(0., 2.) as u8;
                    return ClassicAction::SwitchScene(col);
                } else if y >= 0.64 {
                    let col = ((x - 0.09) / 0.82 * 2.).floor().clamp(0., 1.) as u8;
                    return ClassicAction::SwitchScene(3 + col);
                }
            } else if y >= 0.42 {
                // Wide (2x1) & Banner (4x2): 5 scene pills across the bottom row
                let col = ((x - 0.07) / 0.86 * 5.).floor().clamp(0., 4.) as u8;
                return ClassicAction::SwitchScene(col);
            }
            ClassicAction::Edit
        }
        _ => ClassicAction::Edit,
    }
}

impl Content {
    // Gallery samples never request network data or start media sessions.
    pub fn read(kind: Widget, t: SYSTEMTIME, info: Option<&Info>, track: Option<&Track>) -> Self {
        Self::read_with_details(kind, t, info, track, info.map(|i| &i.details))
    }
    pub fn read_with_details(kind: Widget, t: SYSTEMTIME, info: Option<&Info>, track: Option<&Track>, details: Option<&crate::workspace::info::Details>) -> Self {
        let (y, m, d, w) = (t.wYear, t.wMonth, t.wDay, t.wDayOfWeek);
        match kind {
            Clock => Self::Time(SYSTEMTIME {
                wSecond: 0,
                wMilliseconds: 0,
                ..t
            }),
            Weather => {
                // The editor must never label cached conditions with a newly
                // entered city or trigger network traffic before saving.
                if let (Some(info), Some(draft)) = (info, details)
                    && (draft.city != info.details.city
                        || draft.weather_auto != info.details.weather_auto
                        || draft.coordinates != info.details.coordinates)
                {
                    let name = if draft.weather_auto { "自动定位" } else { draft.city.trim() };
                    return Self::Forecast(
                        name.into(), "—".into(), "保存后更新天气".into(), Arc::default(),
                    );
                }
                let outlook = info.map(|i| i.outlook.clone()).unwrap_or_else(|| {
                    Arc::new(crate::workspace::info::Outlook {
                        wind: "东南风 2级".into(),
                        aqi: "优 42".into(),
                        humidity: "78%".into(),
                        night: false,
                        hours: [15, 16, 16, 17, 16, 15]
                            .into_iter()
                            .enumerate()
                            .map(|(i, temp)| {
                                (
                                    format!("{:02}:00", (t.wHour as usize + i + 1) % 24),
                                    temp,
                                    if i < 3 { 0 } else { 2 },
                                )
                            })
                            .collect(),
                        days: [
                            ("今天", 13, 19, 0),
                            ("明天", 14, 18, 2),
                            ("后天", 12, 17, 61),
                        ]
                        .map(|(d, lo, hi, c)| (d.to_string(), lo, hi, c))
                        .into(),
                    })
                });
                let raw = info.map_or("厦门   14 °C   晴", |i| i.weather.as_str());
                let mut fields = raw.rsplitn(3, "   ");
                let last = fields.next().unwrap_or_default();
                let second = fields.next();
                if let Some(city) = fields.next() {
                    Self::Forecast(
                        city.into(),
                        second.unwrap_or_default().replace(" °C", "°"),
                        last.into(),
                        outlook,
                    )
                } else {
                    Self::Forecast(
                        second.unwrap_or("天气").into(),
                        "—".into(),
                        if second.is_some() {
                            last
                        } else {
                            "点击设置城市"
                        }
                        .into(),
                        outlook,
                    )
                }
            }
            Calendar => Self::Month(y, m, d, w, !details.is_some_and(|v| v.calendar_hide_lunar)),
            Date => Self::Day(y, m, d, w),
            Work => {
                let a = details.and_then(|v| minutes(&v.work_start)).unwrap_or(540);
                let b = details.and_then(|v| minutes(&v.work_end)).unwrap_or(1080).max(a + 30);
                let pay = details
                    .map(|v| v.pay_day)
                    .filter(|v| (1..=31).contains(v))
                    .unwrap_or(15);
                let now = t.wHour * 60 + t.wMinute;
                let weekend = matches!(w, 0 | 6);
                let (today, status) = if weekend {
                    (100, "周末愉快 ✨".to_owned())
                } else if now < a {
                    let left = a - now;
                    (0, format!("距上班 {}h {}m", left / 60, left % 60))
                } else if now >= b {
                    (100, "已下班 · 自由时光 🎉".to_owned())
                } else {
                    let left = b - now;
                    let pct = ((now - a) as f32 * 100. / (b - a) as f32).round() as u16;
                    (pct, format!("距下班 {}h {}m", left / 60, left % 60))
                };
                // The current workday contributes only the part already elapsed.
                let week = if weekend { 100 } else { ((w - 1) * 100 + today + 2) / 5 };
                let clock = |n: u16| format!("{:02}:{:02}", n / 60 % 24, n % 60);
                Self::Progress {
                    today, week, pay: payday(y, m, d, pay as u16), status,
                    start: clock(a), end: clock(b),
                }
            }
            Sticker => Self::Words(
                details
                    .map(|v| v.sticker.trim())
                    .filter(|v| !v.is_empty())
                    .unwrap_or("圆满")
                    .chars()
                    .take(2)
                    .collect(),
                details.map(|v| v.sticker_style.clone()).unwrap_or_default(),
                details.is_some_and(|v| v.sticker_overflow == "protrude"),
            ),
            Quote => Self::Saying(
                quote_text(info).into(),
                info.and_then(|i| i.toast.as_ref())
                    .is_some_and(|(s, _)| *s == crate::workspace::info::CopyItem::Quote),
            ),
            Bookmark => Self::Link {
                title: details.map(|v| v.bookmark_title.trim())
                    .filter(|s| !s.is_empty()).unwrap_or("新书签").into(),
                url: details.map(|v| v.bookmark_url.trim().to_owned())
                    .unwrap_or_else(|| "https://github.com".into()),
                icon: details.map(|v| v.bookmark_icon.trim().to_owned()).unwrap_or_default(),
                hide_title: details.is_some_and(|v| v.bookmark_hide_title),
            },
            Clipboard => Self::QuickTool(QuickKind::Clipboard, 0),
            Shelf => Self::QuickTool(QuickKind::Shelf, 0),
            Scene => Self::QuickTool(QuickKind::Scene, info.map_or(0, |i| i.active_scene)),
            Countdown => {
                let end = details.and_then(|v| date(&v.deadline));
                let (yy, mm, dd) = end.unwrap_or((y + 1, 1, 1));
                let label = details
                    .map(|i| i.event.trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(if end.is_some() {
                        "倒数日"
                    } else {
                        "元旦跨年"
                    });
                Self::Event(
                    label.into(),
                    format!("{yy}-{mm:02}-{dd:02}"),
                    serial(yy, mm, dd) - serial(y, m, d),
                )
            }
            Music => {
                let track = match info {
                    Some(i) if !i.details.player.is_empty() => i.selected_track.as_ref(),
                    _ => track.or_else(|| info.and_then(|i| i.selected_track.as_ref())),
                };
                if let Some(song) = track.filter(|song| !song.title.is_empty()) {
                    Self::Playing(
                        song.title.clone(),
                        song.artist.clone(),
                        song.cover.clone(),
                        song.playing == Some(true),
                    )
                } else {
                    Self::Playing(
                        if info.is_some() {
                            "等待播放"
                        } else {
                            "暮色电台"
                        }
                        .into(),
                        if info.is_some() {
                            "点击设置播放器"
                        } else {
                            "Pudding Music"
                        }
                        .into(),
                        Arc::default(),
                        info.is_none(),
                    )
                }
            }
            Monitor => Self::Stats(info.map(|i| i.load.clone()).unwrap_or_else(|| Sample {
                cpu: Some(26),
                memory: Some(64),
                network: ["46 KB/s".into(), "2.1 MB/s".into()],
            })),
            Task => {
                let preview;
                let line = if let (Some(info), Some(d)) = (info, details)
                    && (d.task != info.details.task || d.minutes != info.details.minutes)
                {
                    let mut draft = d.clone();
                    draft.started = info.unix_now;
                    draft.paused_at = 0;
                    preview = draft.line(info.unix_now);
                    preview.as_str()
                } else {
                    info.map_or("00:24:56  阅读时间", |i| i.task.as_str())
                };
                let (time, label) = line
                    .split_once("  ")
                    .unwrap_or(("待办计时", "点击设置待办"));
                Self::Timer(time.into(), label.into())
            }
            Todo | Note | Hotboard | Github | Moment | Snippet | Devtools | Translate => {
                Self::Station(station::Card::read(kind, t, info, details))
            }
            _ => Self::Launcher(0, 1.),
        }
    }
}

type Ink = [u8; 4];
const WHITE: Ink = [248, 248, 251, 255];
const DIM: Ink = [175, 177, 190, 255];
const ORANGE: Ink = [255, 133, 37, 255];
const MINT: Ink = [74, 220, 183, 255];

// Narrow icons need a wider text line. Use only the side gutters, without
// enlarging the artwork, the selection frame or the folder's hit regions.
pub fn label_padding(width: f32, caption: f32) -> f32 {
    ((caption * 3.4 - width) * 0.5)
        .clamp(0., caption * 0.75)
        .floor()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Hover {
    #[default]
    None,
    Tile,
    Slot(usize),
    Station(station::Action),
    Drag(bool),
}

pub fn draw_widget(
    canvas: &Drawing,
    library: &super::launcher::Library,
    caption: f32,
    kind: Widget,
    data: &Content,
    shape: Option<Shape>,
    radius: f32,
    bounds: [f32; 4],
    font: Option<&str>,
) -> Result<()> {
    draw_widget_with_hover(
        canvas,
        library,
        caption,
        kind,
        data,
        shape,
        radius,
        bounds,
        Hover::None,
        font,
    )
}

pub fn draw_widget_with_hover(
    canvas: &Drawing,
    library: &super::launcher::Library,
    caption: f32,
    kind: Widget,
    data: &Content,
    shape: Option<Shape>,
    radius: f32,
    [l, t, r, b]: [f32; 4],
    hover: Hover,
    font_name: Option<&str>,
) -> Result<()> {
    let bottom = b - caption;
    let label = |name: &str, area: [f32; 4], height: f32| -> Result<()> {
        let font = popup::font_named(font_name, height, 1., DWRITE_FONT_WEIGHT_MEDIUM)?;
        unsafe {
            font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        }
        let limit = (((area[2] - area[0]) / height).floor() as usize).max(2);
        let value = if name.chars().count() > limit {
            name.chars().take(limit - 1).collect::<String>() + "…"
        } else {
            name.to_string()
        };
        let value: Vec<_> = value.encode_utf16().collect();
        let [x, y, u, v] = area;
        canvas.formatted_text(
            &value,
            [x, y + 1., u, v + 1.],
            rgba_color([0, 0, 0, 190]),
            &font,
        );
        canvas.formatted_text(&value, area, rgba_color(WHITE), &font);
        Ok(())
    };
    let mut name = match data {
        Content::Link { title, .. } => title.as_str(),
        _ => kind.name(),
    };
    let mut caption_top = bottom;
    if let Content::Launcher(id, icon_ratio) = data {
        let entry = library.get(*id);
        let side = (r - l).min(bottom - t);
        if let Some(entry) = entry {
            name = &entry.name;
            let hovered_tile = hover == Hover::Tile;
            let small_app = !entry.folder && shape == Some(Shape::Small);
            let tile_rect = super::launcher::launcher_body(
                [l, t, r, bottom],
                shape,
                entry.folder.then_some(entry.items.len()),
            );
            caption_top = tile_rect[3];
            let tile_radius = radius;
            let (top, bot, border) = if hovered_tile {
                ([42, 45, 55, 242], [28, 30, 38, 242], [255, 255, 255, 48])
            } else {
                ([34, 36, 44, 238], [22, 24, 30, 238], [255, 255, 255, 26])
            };
            let bg = canvas.gradient(tile_rect[1], tile_rect[3], &[(0., top), (1., bot)])?;
            canvas.fill_gradient(tile_rect, tile_radius, &bg);
            canvas.stroke(
                [
                    tile_rect[0] + 0.5,
                    tile_rect[1] + 0.5,
                    tile_rect[2] - 0.5,
                    tile_rect[3] - 0.5,
                ],
                tile_radius,
                1.,
                rgba_color(border),
            );
            let square_app = !entry.folder && shape == Some(Shape::Square) && caption <= 0.;
            let slots = if square_app {
                let d = side * 0.44;
                let cx = (l + r) * 0.5;
                let cy = t + (bottom - t) * 0.39;
                vec![super::launcher::IconSlot {
                    area: [cx - d * 0.5, cy - d * 0.5, cx + d * 0.5, cy + d * 0.5],
                    cell: [l, t, r, bottom],
                    label: None,
                    direct: true,
                }]
            } else if small_app {
                let tray = (side * 0.60).round();
                let d = (side * 0.43).round();
                let cx = (tile_rect[0] + tile_rect[2]) * 0.5;
                let cy = (tile_rect[1] + tile_rect[3]) * 0.5;
                let tr = (tray * 0.26).max(6.);
                let tray_fill = if hovered_tile {
                    [255, 255, 255, 28]
                } else {
                    [255, 255, 255, 13]
                };
                canvas.tile(
                    [cx - tray * 0.5, cy - tray * 0.5, cx + tray * 0.5, cy + tray * 0.5],
                    tr,
                    rgba_color(tray_fill),
                );
                vec![super::launcher::IconSlot {
                    area: [cx - d * 0.5, cy - d * 0.5, cx + d * 0.5, cy + d * 0.5],
                    cell: tile_rect,
                    label: None,
                    direct: true,
                }]
            } else {
                super::launcher::icon_slots(
                    tile_rect,
                    entry.items.len(),
                    entry.folder,
                    *icon_ratio,
                )
            };
            for (i, slot) in slots.iter().enumerate() {
                let [x, _, u, _] = slot.area;
                if entry.folder && slot.direct {
                    let [cl, ct, cr, cb] = slot.cell;
                    let pad = ((cr - cl).min(cb - ct) * 0.08).max(2.);
                    let tray = [cl + pad, ct + pad, cr - pad, cb - pad];
                    let tr = ((tray[2] - tray[0]).min(tray[3] - tray[1]) * 0.26).max(5.);
                    let fill = if hover == Hover::Slot(i) {
                        [255, 255, 255, 32]
                    } else {
                        [255, 255, 255, 13]
                    };
                    canvas.tile(tray, tr, rgba_color(fill));
                }
                if let Some(icon) = library.icon(*id, i)
                    && canvas.draw_cropped_icon(icon.0, slot.area).is_ok()
                {
                } else if let Some(item) = entry.items.get(i) {
                    label(
                        &item.app.name.chars().take(1).collect::<String>(),
                        slot.area,
                        (u - x) * 0.55,
                    )?;
                }
                if entry.folder
                    && let Some(label_area) = slot.label
                    && let Some(item) = entry.items.get(i)
                {
                    let cell_h = slot.cell[3] - slot.cell[1];
                    let lh = (cell_h * 0.145).clamp(9., 13.);
                    let font = popup::font_named(font_name, lh, 1., DWRITE_FONT_WEIGHT_NORMAL)?;
                    unsafe {
                        font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    }
                    let value: Vec<_> = item.app.name.encode_utf16().collect();
                    canvas.formatted_text(
                        &value,
                        label_area,
                        rgba_color([210, 214, 226, 235]),
                        &font,
                    );
                }
            }
            if square_app {
                let label_h = (side * 0.115).clamp(11., 18.);
                let label_top = t + (bottom - t) * 0.69;
                label(&entry.name, [l + 8., label_top, r - 8., bottom - 6.], label_h)?;
            }
            if let Hover::Drag(valid) = hover {
                let border = if valid {
                    [67, 230, 173, 255]
                } else {
                    [255, 100, 105, 255]
                };
                if !valid {
                    canvas.tile(tile_rect, tile_radius, rgba_color([240, 65, 83, 72]));
                }
                canvas.stroke(
                    [
                        tile_rect[0] + 1.,
                        tile_rect[1] + 1.,
                        tile_rect[2] - 1.,
                        tile_rect[3] - 1.,
                    ],
                    tile_radius,
                    2.,
                    rgba_color(border),
                );
            }
        } else {
            label("?", [l, t, r, bottom], side * 0.48)?;
        }
    } else {
        if let Content::Station(card) = data {
            card.draw(canvas, shape, radius, [l, t, r, bottom], font_name, hover)?;
        } else {
            draw_in(canvas, kind, data, shape, radius, [l, t, r, bottom], font_name)?;
        }
        if let Hover::Drag(valid) = hover {
            let border = if valid {
                [67, 230, 173, 255]
            } else {
                [255, 100, 105, 255]
            };
            if !valid {
                canvas.tile([l, t, r, bottom], radius, rgba_color([240, 65, 83, 72]));
            }
            canvas.stroke(
                [l + 1., t + 1., r - 1., bottom - 1.],
                radius,
                2.,
                rgba_color(border),
            );
        } else if hover == Hover::Tile {
            formats::hover(canvas, kind, shape, radius, [l, t, r, bottom])?;
            canvas.stroke(
                [l + 0.5, t + 0.5, r - 0.5, bottom - 0.5],
                radius,
                1.,
                rgba_color([255, 255, 255, 48]),
            );
        } else if kind != Clock
            || shape.is_some_and(|v| matches!(v, Shape::Small | Shape::Tall | Shape::Square | Shape::Large))
        {
            canvas.stroke(
                [l + 0.5, t + 0.5, r - 0.5, bottom - 0.5],
                radius,
                1.,
                rgba_color([255, 255, 255, 26]),
            );
        }
    }
    if caption > 0. && !matches!(data, Content::Link { hide_title: true, .. }) {
        let pad = label_padding(r - l, caption);
        label(
            name,
            [l - pad, caption_top, r + pad, caption_top + caption],
            caption * 0.64,
        )?;
    }
    Ok(())
}

pub fn draw_in(
    canvas: &Drawing,
    kind: Widget,
    data: &Content,
    shape: Option<Shape>,
    radius: f32,
    [l, t, r, b]: [f32; 4],
    font_name: Option<&str>,
) -> Result<()> {
    if let Content::Station(card) = data {
        return card.draw(canvas, shape, radius, [l, t, r, b], font_name, Hover::None);
    }
    let compact = matches!(shape, Some(Shape::Small | Shape::Wide));
    let square = kind == Task && ((b - t) - (r - l)).abs() <= 1.;
    let [w, h] = if square { [180., 180.] } else { kind.artwork() };
    let s = ((r - l) / w).min((b - t) / h);
    let x = (l + r - w * s) * 0.5;
    let y = (t + b - h * s) * 0.5;
    let rect = |l: f32, t: f32, r: f32, b: f32| [x + l * s, y + t * s, x + r * s, y + b * s];
    let tile =
        |l, t, r, b, radius: f32, c| canvas.tile(rect(l, t, r, b), radius * s, rgba_color(c));
    let text = |label: &str,
                l,
                t,
                r,
                b,
                size: f32,
                ink: Ink,
                align: DWRITE_TEXT_ALIGNMENT|
     -> Result<()> {
        let weight = if size >= 16. {
            DWRITE_FONT_WEIGHT_BOLD
        } else {
            DWRITE_FONT_WEIGHT_MEDIUM
        };
        let font = popup::font_named(font_name, size, s, weight)?;
        unsafe {
            font.SetTextAlignment(align)?;
        }
        canvas.formatted_text(
            &label.encode_utf16().collect::<Vec<_>>(),
            rect(l, t, r, b),
            rgba_color(ink),
            &font,
        );
        Ok(())
    };
    let left = DWRITE_TEXT_ALIGNMENT_LEADING;
    let center = DWRITE_TEXT_ALIGNMENT_CENTER;
    let right = DWRITE_TEXT_ALIGNMENT_TRAILING;
    let bar = |v: u16, top: f32, ink: Ink| -> Result<()> {
        tile(16., top, 164., top + 7., 3.5, [255, 255, 255, 26]);
        if v > 0 {
            let area = rect(16., top, 16. + 1.48 * v as f32, top + 7.);
            let end = if ink == ORANGE {
                [255, 215, 68, 255]
            } else {
                [103, 231, 226, 255]
            };
            let brush = canvas.gradient_between(
                [area[0], area[1]],
                [area[2], area[1]],
                &[(0., ink), (1., end)],
            )?;
            canvas.fill_gradient(area, 3.5 * s, &brush);
        }
        Ok(())
    };
    let (top, bottom) = ([34, 36, 44, 244], [20, 22, 29, 244]);
    let custom_face = matches!(kind, Weather | Calendar | Work | Sticker | Countdown | Quote | Bookmark);
    if !custom_face && kind != Music
        && (kind != Clock
            || shape
                .is_some_and(|v| matches!(v, Shape::Small | Shape::Tall | Shape::Square | Shape::Large)))
    {
        let brush = canvas.gradient(t, b, &[(0., top), (1., bottom)])?;
        canvas.fill_gradient([l, t, r, b], radius, &brush);
    }
    if let Some(shape) = shape.or_else(|| custom_face.then_some(Shape::Square))
        && formats::draw(canvas, data, shape, radius, [l, t, r, b], font_name)?
    {
        return Ok(());
    }
    match data {
        Content::Launcher(..)
        | Content::Station(..) => return Ok(()),
        Content::Time(time) => return super::draw(canvas, x, y, s, *time),
        Content::Day(_, _, day, week) if compact => {
            text(
                WEEK[*week as usize],
                14.,
                28.,
                166.,
                64.,
                22.,
                ORANGE,
                center,
            )?;
            text(&day.to_string(), 14., 66., 166., 152., 66., WHITE, center)?;
        }
        Content::Playing(title, artist, cover, _) if compact => {
            if !cover.is_empty()
                && let Ok(image) = canvas.bitmap_from_bytes(cover)
            {
                canvas.rounded_bitmap(&image, rect(12., 17., 96., 101.), 13. * s);
            } else {
                tile(12., 17., 96., 101., 42., [12, 16, 21, 232]);
                text("♪", 12., 15., 96., 101., 38., MINT, center)?;
            }
            text(title, 109., 16., 267., 61., 27., WHITE, left)?;
            text(artist, 109., 62., 267., 102., 23., DIM, left)?;
        }
        Content::Day(year, month, day, week) => {
            text(
                &format!("{year}年{month}月"),
                16.,
                11.,
                111.,
                40.,
                15.,
                DIM,
                left,
            )?;
            text(
                WEEK[*week as usize],
                110.,
                11.,
                164.,
                40.,
                15.,
                ORANGE,
                right,
            )?;
            text(&day.to_string(), 14., 36., 166., 112., 60., ORANGE, left)?;
            for i in 0..days(*year, *month) {
                let cx = 20. + 14. * (i % 11) as f32;
                let cy = 123. + 16. * (i / 11) as f32;
                tile(
                    cx - 4.3,
                    cy - 4.3,
                    cx + 4.3,
                    cy + 4.3,
                    4.3,
                    if i + 1 == *day {
                        ORANGE
                    } else if i < *day {
                        [255, 255, 255, 58]
                    } else {
                        [255, 255, 255, 19]
                    },
                );
            }
        }
        // These faces draw their own backgrounds and adapt to the entire frame.
        Content::Month(..)
        | Content::Forecast(..)
        | Content::Progress { .. }
        | Content::Words(..)
        | Content::Saying(..)
        | Content::Link { .. }
        | Content::QuickTool(..)
        | Content::Event(..) => {}
        Content::Stats(sample) => {
            text("系统监控", 16., 13., 164., 39., 14.5, WHITE, left)?;
            for (i, (label, value, ink)) in
                [("CPU", sample.cpu, MINT), ("内存", sample.memory, ORANGE)]
                    .into_iter()
                    .enumerate()
            {
                let top = 46. + 42. * i as f32;
                text(label, 16., top, 90., top + 24., 13., DIM, left)?;
                text(
                    &value.map_or("—".into(), |v| format!("{v}%")),
                    90.,
                    top,
                    164.,
                    top + 24.,
                    13.,
                    ink,
                    right,
                )?;
                bar(value.unwrap_or(0) as u16, top + 27., ink)?;
            }
            text(
                &format!("↑ {}", sample.network[0]),
                16.,
                135.,
                92.,
                164.,
                12.,
                WHITE,
                left,
            )?;
            text(
                &format!("↓ {}", sample.network[1]),
                88.,
                135.,
                164.,
                164.,
                12.,
                WHITE,
                right,
            )?;
        }
        Content::Playing(title, artist, cover, on) => {
            if !cover.is_empty()
                && let Ok(image) = canvas.bitmap_from_bytes(cover)
            {
                canvas.rounded_bitmap(&image, rect(15., 15., 103., 103.), 14. * s);
            } else {
                tile(15., 15., 103., 103., 44., [12, 16, 21, 232]);
                tile(39., 39., 79., 79., 20., [74, 173, 150, 255]);
                text("♪", 39., 36., 79., 79., 23., WHITE, center)?;
            }
            text(title, 118., 12., 262., 46., 18., WHITE, left)?;
            text(artist, 118., 45., 262., 70., 14., DIM, left)?;
            for (i, v) in [5., 12., 19., 10., 16., 6., 11.].iter().enumerate() {
                let l = 119. + 6. * i as f32;
                let h = if *on { *v } else { 4. };
                tile(l, 88. - h / 2., l + 3., 88. + h / 2., 1.5, MINT);
            }
            text(
                if *on {
                    "正在播放"
                } else if title == "等待播放" {
                    "空闲"
                } else {
                    "已暂停"
                },
                169.,
                74.,
                262.,
                102.,
                12.,
                MINT,
                left,
            )?;
        }
        Content::Timer(time, label) if square => {
            let lavender = [174, 162, 255, 255];
            let done = time == "已到时";
            let paused = label.contains("已暂停");
            let idle = time == "待办计时";
            let accent = if done {
                ORANGE
            } else if paused || idle {
                DIM
            } else {
                lavender
            };
            let badge = if done {
                "已到时"
            } else if paused {
                "已暂停"
            } else if idle {
                "待机"
            } else {
                "计时中"
            };
            tile(16., 20., 22., 26., 3., accent);
            text("待办计时", 28., 11., 112., 35., 14.5, WHITE, left)?;
            tile(116., 14., 164., 32., 9., [accent[0], accent[1], accent[2], 32]);
            text(badge, 116., 14., 164., 32., 10.5, accent, center)?;
            tile(16., 48., 164., 114., 12., [255, 255, 255, 11]);
            let digits = if idle { "00:00:00" } else { time };
            let size = if done {
                26.
            } else if digits.len() > 8 {
                20.
            } else {
                28.
            };
            text(digits, 20., 50., 160., 112., size, if done { ORANGE } else { WHITE }, center)?;
            let clean_label = label.strip_prefix("已暂停 · ").unwrap_or(label);
            text(clean_label, 16., 128., 164., 162., 13.5, DIM, center)?;
        }
        Content::Timer(time, label) => {
            let lavender = [174, 162, 255, 255];
            let done = time == "已到时";
            let paused = label.contains("已暂停");
            let idle = time == "待办计时";
            let accent = if done {
                ORANGE
            } else if paused || idle {
                DIM
            } else {
                lavender
            };
            let badge = if done {
                "已到时"
            } else if paused {
                "已暂停"
            } else if idle {
                "待机"
            } else {
                "计时中"
            };
            tile(14., 15., 18., 67., 2., accent);
            let clean_label = label.strip_prefix("已暂停 · ").unwrap_or(label);
            text(clean_label, 26., 13., 118., 35., 13., DIM, left)?;
            tile(122., 15., 166., 33., 9., [accent[0], accent[1], accent[2], 32]);
            text(badge, 122., 15., 166., 33., 10., accent, center)?;
            let digits = if idle { "00:00:00" } else { time };
            text(
                digits,
                26.,
                37.,
                166.,
                70.,
                if done { 22. } else { 23. },
                if done { ORANGE } else { WHITE },
                left,
            )?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn station_headers_keep_copy_refresh_and_edit_separate() {
        let action = |kind, point| classic_action(kind, Some(Shape::Square), point);
        assert_eq!(action(Quote, [0.72, 0.13]), ClassicAction::CopyQuote);
        assert_eq!(action(Quote, [0.86, 0.13]), ClassicAction::Refresh);
        assert_eq!(action(Quote, [0.72, 0.60]), ClassicAction::Refresh);
        assert_eq!(action(Weather, [0.69, 0.15]), ClassicAction::Refresh);
        assert_eq!(action(Weather, [0.85, 0.15]), ClassicAction::Edit);
        assert_eq!(action(Weather, [0.69, 0.60]), ClassicAction::Edit);
        assert_eq!(classic_action(Weather, Some(Shape::Wide), [0.69, 0.15]), ClassicAction::Edit);
        assert_eq!(classic_action(Bookmark, Some(Shape::Small), [0.5, 0.5]), ClassicAction::OpenBookmark);
        assert_eq!(classic_action(Clock, None, [0.5, 0.5]), ClassicAction::Edit);
    }

    #[test]
    fn station_workday_tracks_only_elapsed_work_hours() {
        let snapshot = |weekday, hour, minute| {
            let t = SYSTEMTIME {
                wYear: 2026, wMonth: 12, wDay: 15,
                wDayOfWeek: weekday, wHour: hour, wMinute: minute,
                ..Default::default()
            };
            let Content::Progress { today, week, pay, .. } = Content::read(Work, t, None, None)
                else { panic!("expected workday") };
            (today, week, pay)
        };
        assert_eq!(snapshot(1, 8, 30), (0, 0, 0));
        assert_eq!(snapshot(1, 13, 30), (50, 10, 0));
        assert_eq!(snapshot(2, 13, 30), (50, 30, 0));
        assert_eq!(snapshot(5, 18, 0), (100, 100, 0));
        assert_eq!(snapshot(6, 8, 0), (100, 100, 0));
        assert_eq!(snapshot(0, 12, 30), (100, 100, 0));
    }

    #[test]
    fn station_preview_uses_edited_content_without_saving() {
        let draft = crate::workspace::info::Details {
            bookmark_title: "游记".into(),
            bookmark_url: "https://example.com".into(),
            bookmark_hide_title: true,
            sticker: "上岸".into(),
            sticker_style: "cute".into(),
            sticker_overflow: "protrude".into(),
            calendar_hide_lunar: true,
            ..Default::default()
        };
        let preview = |kind| Content::read_with_details(
            kind, SYSTEMTIME::default(), None, None, Some(&draft),
        );
        assert!(matches!(preview(Bookmark),
            Content::Link { title, url, hide_title: true, .. }
                if title == "游记" && url == "https://example.com"
        ));
        assert!(matches!(preview(Sticker),
            Content::Words(words, style, true) if words == "上岸" && style == "cute"
        ));
        assert!(matches!(preview(Calendar), Content::Month(_, _, _, _, false)));
    }

    #[test]
    fn five_character_app_names_fit_the_desktop_gutter() {
        for dpi in [1_f32, 1.25, 1.5, 1.75, 2.] {
            let caption = (18. * dpi).round();
            let width = 32. * dpi;
            let line = width + 2. * label_padding(width, caption);
            assert!(line >= 5. * caption * 0.64 && line < 60. * dpi);
        }
    }
    #[test]
    fn calendar_and_payday_boundaries() {
        assert_eq!(days(2000, 2), 29);
        assert_eq!(days(2100, 2), 28);
        assert_eq!(payday(2026, 12, 15, 10), 26);
        assert_eq!(payday(2026, 2, 28, 31), 0);
        assert_eq!(date("2026-02-29"), None);
        assert_eq!(serial(2027, 1, 1) - serial(2026, 12, 15), 17);
        assert_eq!(minutes("24:01"), None);
    }
}
