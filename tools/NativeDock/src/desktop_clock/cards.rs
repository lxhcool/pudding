use super::{SYSTEMTIME, layout::Widget};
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
    Time(SYSTEMTIME),
    Forecast(String, String, String),
    Day(u16, u16, u16, u16),
    Month(u16, u16, u16, u16),
    Progress(u16, u16, u16),
    Words(String),
    Saying(&'static str),
    Event(String, String, i32),
    Playing(String, String, Arc<[u8]>, bool),
    Stats(Sample),
    Timer(String, String),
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
fn date(s: &str) -> Option<(u16, u16, u16)> {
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
fn minutes(s: &str) -> Option<u16> {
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
impl Content {
    // Gallery samples never request network data or start media sessions.
    pub fn read(kind: Widget, t: SYSTEMTIME, info: Option<&Info>, track: Option<&Track>) -> Self {
        let (y, m, d, w) = (t.wYear, t.wMonth, t.wDay, t.wDayOfWeek);
        let details = info.map(|i| &i.details);
        match kind {
            Clock => Self::Time(SYSTEMTIME {
                wSecond: 0,
                wMilliseconds: 0,
                ..t
            }),
            Weather => {
                let raw = info.map_or("厦门   14 °C   晴", |i| i.weather.as_str());
                let mut fields = raw.rsplitn(3, "   ");
                let last = fields.next().unwrap_or_default();
                let second = fields.next();
                if let Some(city) = fields.next() {
                    Self::Forecast(
                        city.into(),
                        second.unwrap_or_default().replace(" °C", "°"),
                        last.into(),
                    )
                } else {
                    Self::Forecast(
                        second.unwrap_or("天气").into(),
                        "—".into(),
                        if second.is_some() {
                            last
                        } else {
                            "请先设置城市"
                        }
                        .into(),
                    )
                }
            }
            Calendar => Self::Month(y, m, d, w),
            Date => Self::Day(y, m, d, w),
            Work => {
                let a = details.and_then(|v| minutes(&v.work_start)).unwrap_or(540);
                let b = details.and_then(|v| minutes(&v.work_end)).unwrap_or(1080);
                let pay = details
                    .map(|v| v.pay_day)
                    .filter(|v| (1..=31).contains(v))
                    .unwrap_or(10);
                let progress = if b <= a {
                    0
                } else {
                    ((t.wHour * 60 + t.wMinute).saturating_sub(a) as u32 * 100 / (b - a) as u32)
                        .min(100) as u16
                };
                Self::Progress(
                    progress,
                    ((w + 6) % 7 + 1).min(5) * 20,
                    payday(y, m, d, pay as u16),
                )
            }
            Sticker => Self::Words(
                details
                    .map(|v| v.sticker.trim())
                    .filter(|v| !v.is_empty())
                    .unwrap_or("圆满")
                    .chars()
                    .take(2)
                    .collect(),
            ),
            Quote => Self::Saying(crate::workspace::info::daily(w)),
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
                if let Some(song) = track {
                    Self::Playing(
                        song.title.clone(),
                        song.artist.clone(),
                        song.cover.clone(),
                        song.playing != Some(false),
                    )
                } else {
                    Self::Playing(
                        if info.is_some() {
                            "等待播放"
                        } else {
                            "暮色电台"
                        }
                        .into(),
                        "Pudding Music".into(),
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
                let line = info.map_or("00:24:56  阅读时间", |i| i.task.as_str());
                let (time, label) = line
                    .split_once("  ")
                    .unwrap_or(("待办计时", "请先编辑待办"));
                Self::Timer(time.into(), label.into())
            }
        }
    }
}

type Ink = [u8; 4];
const WHITE: Ink = [248, 248, 251, 255];
const DIM: Ink = [175, 177, 190, 255];
const ORANGE: Ink = [255, 133, 37, 255];
const MINT: Ink = [74, 220, 183, 255];
const GOLD: Ink = [255, 222, 157, 255];

pub fn draw_in(
    canvas: &Drawing,
    kind: Widget,
    data: &Content,
    compact: bool,
    [l, t, r, b]: [f32; 4],
) -> Result<()> {
    let square = matches!(kind, Task | Countdown) && ((b - t) - (r - l)).abs() <= 1.;
    let [w, h] = if square {
        [180., 180.]
    } else {
        kind.dimensions()
    };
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
        let font = popup::font(size, s, weight)?;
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
    let (top, bottom) = match kind {
        Weather => ([43, 49, 82, 247], [21, 24, 35, 245]),
        Quote => ([151, 66, 24, 255], [31, 15, 11, 255]),
        Music => ([50, 76, 74, 250], [20, 28, 32, 250]),
        Sticker => ([62, 40, 45, 255], [62, 40, 45, 255]),
        Task => ([56, 49, 88, 248], [28, 25, 47, 248]),
        _ => ([28, 29, 35, 246], [18, 19, 24, 246]),
    };
    if kind != Clock {
        let brush = canvas.gradient(t, b, &[(0., top), (1., bottom)])?;
        let radius = if matches!(kind, Countdown | Task) && !square {
            24. * s
        } else {
            (b - t) * (24. / 180.)
        };
        canvas.fill_gradient([l, t, r, b], radius, &brush);
    }
    match data {
        Content::Time(time) => return super::draw(canvas, x, y, s, *time),
        Content::Day(_, _, day, week) if compact => {
            text(
                WEEK[*week as usize],
                10.,
                14.,
                170.,
                59.,
                29.,
                ORANGE,
                center,
            )?;
            text(&day.to_string(), 8., 54., 172., 164., 86., WHITE, center)?;
        }
        Content::Forecast(city, temp, condition) if compact => {
            text(city, 12., 12., 168., 52., 27., WHITE, center)?;
            text(temp, 9., 48., 171., 126., 56., WHITE, center)?;
            text(condition, 9., 124., 171., 163., 22., DIM, center)?;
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
            text(title, 109., 18., 267., 61., 23., WHITE, left)?;
            text(artist, 109., 62., 267., 99., 18., DIM, left)?;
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
        Content::Month(year, month, day, week) => {
            text(
                &format!("{year} 年 {month} 月"),
                16.,
                8.,
                210.,
                38.,
                16.,
                WHITE,
                left,
            )?;
            for (i, name) in ["日", "一", "二", "三", "四", "五", "六"]
                .iter()
                .enumerate()
            {
                let x = 14. + 28. * i as f32;
                text(name, x, 40., x + 28., 61., 12., DIM, center)?;
            }
            let first = (week + 7 - (day - 1) % 7) % 7;
            for n in 1..=days(*year, *month) {
                let k = n - 1 + first;
                let x = 14. + 28. * (k % 7) as f32;
                let y = 62. + 24. * (k / 7) as f32;
                if n == *day {
                    tile(x + 3., y + 1., x + 25., y + 23., 11., [5, 153, 108, 255]);
                }
                text(&n.to_string(), x, y, x + 28., y + 24., 13., WHITE, center)?;
            }
        }
        Content::Forecast(city, temp, condition) => {
            text(city, 16., 10., 126., 39., 16., WHITE, left)?;
            let icon = match condition.as_str() {
                "晴" => "☀",
                "雪" => "❄",
                "雨" | "雷雨" => "☂",
                _ => "☁",
            };
            text(icon, 123., 7., 166., 46., 27., GOLD, right)?;
            text(temp, 14., 42., 166., 112., 48., WHITE, left)?;
            text(condition, 16., 111., 164., 140., 15., WHITE, left)?;
            text("Open-Meteo", 16., 140., 165., 166., 12., DIM, left)?;
        }
        Content::Progress(day, week, pay) => {
            text("下班与发薪", 16., 10., 166., 39., 16., WHITE, left)?;
            text(
                if *day == 100 {
                    "已下班"
                } else {
                    "今日进度"
                },
                16.,
                42.,
                113.,
                67.,
                14.,
                DIM,
                left,
            )?;
            text(&format!("{day}%"), 111., 42., 164., 67., 14., ORANGE, right)?;
            bar(*day, 71., ORANGE)?;
            text("本周进度", 16., 86., 113., 111., 14., DIM, left)?;
            text(&format!("{week}%"), 111., 86., 164., 111., 14., MINT, right)?;
            bar(*week, 115., MINT)?;
            text("距离发薪日", 16., 134., 110., 167., 14., DIM, left)?;
            text(
                &format!("{pay} 天"),
                109.,
                134.,
                164.,
                167.,
                16.,
                GOLD,
                right,
            )?;
        }
        Content::Words(words) => {
            canvas.clip([l, (t + b) * 0.5, r, b]);
            canvas.tile(
                [l, t, r, b],
                (b - t) * (24. / 180.),
                rgba_color([229, 58, 88, 255]),
            );
            canvas.unclip();
            for (i, c) in words.chars().enumerate() {
                let top = 90. * i as f32;
                text(&c.to_string(), 0., top, w, top + 90., 40., GOLD, center)?;
            }
        }
        Content::Saying(words) => {
            text("“", 14., 6., 50., 60., 40., GOLD, left)?;
            text("每日一言", 42., 9., 165., 40., 15., WHITE, left)?;
            text("”", 90., 102., 169., 210., 92., [255, 196, 125, 31], right)?;
            let a = words.chars().take(6).collect::<String>();
            let b = words.chars().skip(6).collect::<String>();
            let top = if b.is_empty() { 79. } else { 65. };
            text(&a, 12., top, 168., top + 27., 17., WHITE, center)?;
            text(&b, 12., top + 28., 168., top + 55., 17., WHITE, center)?;
        }
        Content::Event(event, until, n) => {
            let label = if *n == 0 {
                "今天".into()
            } else if *n < 0 {
                format!("+{}天", -n)
            } else {
                format!("{n}天")
            };
            let long = label.chars().count() > 4;
            if square {
                text(event, 16., 10., 164., 39., 16., WHITE, left)?;
                text(
                    &label,
                    14.,
                    43.,
                    166.,
                    109.,
                    if long { 25. } else { 42. },
                    ORANGE,
                    left,
                )?;
                text(until, 16., 109., 164., 139., 14., DIM, left)?;
            } else {
                text(event, 15., 6., 102., 35., 15., WHITE, left)?;
                text(until, 15., 32., 103., 56., 12., DIM, left)?;
                text(
                    &label,
                    92.,
                    8.,
                    165.,
                    55.,
                    if long { 16. } else { 24. },
                    ORANGE,
                    right,
                )?;
            }
            bar(
                (100 - n.abs().min(365) * 95 / 365) as u16,
                if square { 150. } else { 61. },
                ORANGE,
            )?;
        }
        Content::Stats(sample) => {
            text("系统监控", 16., 9., 165., 40., 16., WHITE, left)?;
            for (i, (label, value, ink)) in
                [("CPU", sample.cpu, MINT), ("内存", sample.memory, ORANGE)]
                    .into_iter()
                    .enumerate()
            {
                let top = 42. + 43. * i as f32;
                text(label, 16., top, 90., top + 25., 14., DIM, left)?;
                text(
                    &value.map_or("—".into(), |v| format!("{v}%")),
                    90.,
                    top,
                    164.,
                    top + 25.,
                    14.,
                    ink,
                    right,
                )?;
                bar(value.unwrap_or(0) as u16, top + 28., ink)?;
            }
            text(
                &format!("↑ {}", sample.network[0]),
                14.,
                134.,
                90.,
                165.,
                11.,
                WHITE,
                left,
            )?;
            text(
                &format!("↓ {}", sample.network[1]),
                90.,
                134.,
                166.,
                165.,
                11.,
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
            let lavender = [190, 174, 255, 255];
            text("待办计时", 16., 10., 132., 39., 16., WHITE, left)?;
            canvas.stroke(
                rect(146., 16., 164., 34.),
                9. * s,
                1.6 * s,
                rgba_color(lavender),
            );
            tile(154., 19., 156., 26., 1., lavender);
            tile(154., 24., 160., 26., 1., lavender);
            let digits = if time == "待办计时" {
                "00:00:00"
            } else {
                time
            };
            let size = if digits.len() > 9 { 21. } else { 31. };
            text(digits, 14., 49., 166., 108., size, lavender, left)?;
            tile(16., 119., 164., 120., 0., [255, 255, 255, 32]);
            text(label, 16., 129., 164., 165., 14., DIM, left)?;
        }
        Content::Timer(time, label) => {
            text(label, 16., 7., 164., 34., 14., DIM, left)?;
            text(time, 15., 30., 166., 72., 26., WHITE, left)?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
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
