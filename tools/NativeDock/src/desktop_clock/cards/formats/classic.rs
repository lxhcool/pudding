//! Station card layouts. All dimensions are relative to the current face so that
//! the desktop, layout thumbnails and live settings preview use the same artwork.
use super::*;
use crate::glyphs::Glyph;

const LEFT: DWRITE_TEXT_ALIGNMENT = DWRITE_TEXT_ALIGNMENT_LEADING;
const RIGHT: DWRITE_TEXT_ALIGNMENT = DWRITE_TEXT_ALIGNMENT_TRAILING;
const CENTER: DWRITE_TEXT_ALIGNMENT = DWRITE_TEXT_ALIGNMENT_CENTER;
const DARK: Ink = [20, 21, 24, 255];
const TANGERINE: Ink = [249, 115, 22, 255];
const APRICOT: Ink = [251, 146, 60, 255];
const AMBER: Ink = [252, 211, 77, 255];
const EMERALD: Ink = [52, 211, 153, 235];

// Keep the icon outlines independent of the user-selected text font.
const CLOCK_ICON: &str = "M12 2 A10 10 0 1 1 12 22 A10 10 0 1 1 12 2 Z M12 6 V12 L16 14.5";
const PIN_ICON: &str = "M12 22 C8 18 4 14 4 9.8 A8 8 0 1 1 20 9.8 C20 14 16 18 12 22 Z \
    M12 7 A2.8 2.8 0 1 1 12 12.6 A2.8 2.8 0 1 1 12 7 Z";
const REFRESH_ICON: &str = "M3 12 A9 9 0 0 1 19.8 7.5 M20 3 V8 H15 \
    M21 12 A9 9 0 0 1 4.2 16.5 M4 21 V16 H9";
const COPY_ICON: &str = "M11 8 H18 Q21 8 21 11 V18 Q21 21 18 21 H11 Q8 21 8 18 V11 Q8 8 11 8 Z \
    M4 15 Q3 14 3 12 V6 Q3 3 6 3 H12 Q14 3 15 4";
const CHECK_ICON: &str = "M3 12 L9 18 L21 5";
const OPEN_QUOTE: &str = "M10 4 C5 5 2 9 2 15 V18 Q2 20 4 20 H8 Q10 20 10 18 V14 Q10 12 8 12 H6 Q6 9 10 7 Z \
    M22 4 C17 5 14 9 14 15 V18 Q14 20 16 20 H20 Q22 20 22 18 V14 Q22 12 20 12 H18 Q18 9 22 7 Z";
const CLOSE_QUOTE: &str = "M14 20 C19 19 22 15 22 9 V6 Q22 4 20 4 H16 Q14 4 14 6 V10 Q14 12 16 12 H18 Q18 15 14 17 Z \
    M2 20 C7 19 10 15 10 9 V6 Q10 4 8 4 H4 Q2 4 2 6 V10 Q2 12 4 12 H6 Q6 15 2 17 Z";
const MOON_ICON: &str = "M10 2 A10 10 0 1 0 22 14 A9 9 0 0 1 10 2 Z";
const CLOUD_SUN: &str = "M5 20 A4 4 0 0 1 4.5 12 A6 6 0 0 1 16.2 13 A3.6 3.6 0 0 1 16.5 20 Z \
    M13 5.5 A4 4 0 0 1 19 11 M16 1 V2 M21 3 L20.3 3.7 M23 8 H22";

fn white(alpha: u8) -> Ink {
    [255, 255, 255, alpha]
}

impl Face<'_> {
    fn icon(&self, path: &str, [x, y, w, h]: [f32; 4], size: f32, ink: Ink) -> Result<()> {
        let [l, t, r, b] = self.area(x, y, w, h);
        let side = (size * self.unit).min((r - l).min(b - t) * 0.88);
        if side < 1. {
            return Ok(());
        }
        let stroke = if path == OPEN_QUOTE || path == CLOSE_QUOTE {
            0.
        } else if path == CLOUD_SUN {
            side * 0.065
        } else {
            (side * 0.105).max(0.7)
        };
        Glyph::new(self.canvas, path)?.draw(
            self.canvas,
            [(l + r) * 0.5, (t + b) * 0.5],
            side,
            rgba_color(ink),
            stroke,
        );
        Ok(())
    }

    // A compact 2×1 card and a square use different relative type scales.
    // Select weight by function, so the headline is distinct on both sizes.
    fn heading(
        &self,
        value: &str,
        [x, y, w, h]: [f32; 4],
        size: f32,
        ink: Ink,
        align: DWRITE_TEXT_ALIGNMENT,
    ) -> Result<()> {
        let font = popup::font_named(
            self.font.or(Some("Microsoft YaHei UI")),
            size,
            self.unit,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
        )?;
        unsafe { font.SetTextAlignment(align)? };
        self.canvas.formatted_text(
            &value.encode_utf16().collect::<Vec<_>>(),
            self.area(x, y, w, h),
            rgba_color(ink),
            &font,
        );
        Ok(())
    }

    pub(super) fn glyph(&self, glyph: &str, area: [f32; 4], size: f32, ink: Ink) -> Result<()> {
        let icons = Face {
            font: Some("Segoe MDL2 Assets"),
            ..*self
        };
        icons.text(glyph, area, size, ink, CENTER)
    }

    fn mono(
        &self,
        value: &str,
        area: [f32; 4],
        size: f32,
        ink: Ink,
        align: DWRITE_TEXT_ALIGNMENT,
    ) -> Result<()> {
        let digits = Face {
            font: self.font.or(Some("Consolas")),
            ..*self
        };
        digits.text(value, area, size, ink, align)
    }

    fn meter(&self, [x, y, w, h]: [f32; 4], percent: u16, start: Ink, end: Ink) -> Result<()> {
        let [l, t, r, b] = self.area(x, y, w, h);
        let rad = (b - t) / 2.;
        self.canvas.tile([l, t, r, b], rad, rgba_color(white(24)));
        if percent != 0 {
            let right = l + (r - l) * f32::from(percent.min(100)) / 100.;
            let gradient =
                self.canvas
                    .gradient_between([l, t], [right, t], &[(0., start), (1., end)])?;
            self.canvas
                .fill_gradient([l, t, right, b], rad.min((right - l) * 0.5), &gradient);
        }
        Ok(())
    }
}

pub(super) fn bookmark(
    f: &Face<'_>,
    shape: Shape,
    radius: f32,
    title: &str,
    url: &str,
    icon: &str,
    hide_title: bool,
) -> Result<()> {
    let [l, t, r, b] = f.rect;
    let compact = shape == Small;
    let horizontal = shape == Wide;
    let titled = horizontal && !hide_title;
    let corner = if compact {
        radius.min(25. * f.unit)
    } else {
        radius
    };
    let glass = f.canvas.gradient_between(
        [l, t],
        [r, b],
        &[(0., [75, 79, 95, 162]), (1., [36, 40, 52, 165])],
    )?;
    f.canvas.fill_gradient(f.rect, corner, &glass);
    let (size, text_size) = match shape {
        Wide => (39., 16.5),
        Tall => (61., 25.),
        _ => (53., 21.),
    };
    let side = size * f.unit;
    let cx = if titled {
        l + (r - l) * 0.19
    } else {
        (l + r) * 0.5
    };
    let cy = (t + b) * 0.5;
    let icon_bounds = [
        cx - side * 0.5,
        cy - side * 0.5,
        cx + side * 0.5,
        cy + side * 0.5,
    ];
    let icon_corner = if compact { side * 0.29 } else { side * 0.25 };
    if icon.is_empty() || !f.canvas.local_artwork(icon, icon_bounds, icon_corner) {
        let [x, y, u, v] = icon_bounds;
        if compact {
            let bg =
                f.canvas
                    .gradient_between([x, y], [u, v], &[(0., white(46)), (1., white(15))])?;
            f.canvas.fill_gradient(icon_bounds, icon_corner, &bg);
            f.canvas.stroke(
                icon_bounds,
                icon_corner,
                1.3 * f.unit,
                rgba_color(white(31)),
            );
        } else {
            f.canvas
                .tile(icon_bounds, icon_corner, rgba_color(white(26)));
        }
        let monogram = Face {
            rect: icon_bounds,
            ..*f
        };
        if title.is_empty() || (title == "新书签" && url.is_empty()) {
            monogram.icon(
                crate::glyphs::OFFLINE,
                [0., 0., 100., 100.],
                size * 0.48,
                white(225),
            )?;
        } else {
            let first = title
                .chars()
                .next()
                .unwrap_or_default()
                .to_ascii_uppercase();
            monogram.heading(
                &first.to_string(),
                [0., 0., 100., 100.],
                text_size,
                white(235),
                CENTER,
            )?;
        }
    }
    if titled {
        let address = url
            .split_once("://")
            .map_or(url, |(_, rest)| rest)
            .trim_end_matches('/');
        f.heading(title, [36., 20., 56., 29.], 17., WHITE, LEFT)?;
        f.text(
            if address.is_empty() {
                "点击访问"
            } else {
                address
            },
            [36., 51., 56., 27.],
            14.5,
            white(160),
            LEFT,
        )?;
    }
    Ok(())
}

pub(super) fn capsule(
    f: &Face<'_>,
    shape: Shape,
    radius: f32,
    words: &str,
    style: &str,
    protrude: bool,
) -> Result<()> {
    let face = Face {
        font: f.font.or(Some(match style {
            "cute" => "YouYuan",
            "sans" => "Microsoft YaHei",
            _ => "KaiTi",
        })),
        ..*f
    };
    let foreground = [250, 213, 161, 255];
    let red = [231, 60, 91, 255];
    let brown = [58, 40, 44, 255];
    if shape == Small {
        f.canvas.tile(f.rect, radius, rgba_color(red));
        return face.center(
            &words.chars().next().unwrap_or('圆').to_string(),
            0.,
            100.,
            50.,
            foreground,
        );
    }
    let vertical = shape == Tall;
    let first_half = if vertical {
        f.area(0., 0., 100., 50.)
    } else {
        f.area(0., 0., 50., 100.)
    };
    if protrude {
        f.canvas.tile(f.rect, radius, rgba_color(red));
        let [l, t, r, b] = first_half;
        let lip = f.unit * 4.;
        let extended = if vertical {
            [l, t, r, b + lip]
        } else {
            [l, t, r + lip, b]
        };
        f.canvas.tile(extended, radius, rgba_color(brown));
    } else {
        // Paint disjoint halves. Stacking two antialiased rounded backgrounds
        // leaves a red fringe around the dark half, especially at fractional DPI.
        let second_half = if vertical {
            f.area(0., 50., 100., 50.)
        } else {
            f.area(50., 0., 50., 100.)
        };
        f.canvas.clip(first_half);
        f.canvas.tile(f.rect, radius, rgba_color(brown));
        f.canvas.unclip();
        f.canvas.clip(second_half);
        f.canvas.tile(f.rect, radius, rgba_color(red));
        f.canvas.unclip();
    }
    for (i, ch) in words.chars().take(2).enumerate() {
        let offset = 50. * i as f32;
        let (cell, size) = if vertical {
            ([0., offset - 1., 100., 50.], if i == 0 { 52. } else { 55. })
        } else {
            (
                [offset, 0., 50., 100.],
                if matches!(shape, Square | Large) {
                    37.
                } else {
                    52.
                },
            )
        };
        face.text(&ch.to_string(), cell, size, foreground, CENTER)?;
    }
    Ok(())
}

fn countdown_percent(days: i32) -> u16 {
    if days <= 0 {
        100
    } else {
        (100 - days).max(8) as u16
    }
}

pub(super) fn countdown(
    f: &Face<'_>,
    shape: Shape,
    radius: f32,
    label: &str,
    date: &str,
    days: i32,
) -> Result<()> {
    let value = days.unsigned_abs().to_string();
    let progress = countdown_percent(days);
    let gold = [251, 191, 36, 255];
    let [_, t, _, b] = f.rect;
    let bg = f.canvas.gradient(t, b, &[(0., [34, 36, 44, 244]), (1., [20, 22, 29, 244])])?;
    f.canvas.fill_gradient(f.rect, radius, &bg);
    if matches!(shape, Wide | Banner | Panorama) {
        f.heading(label, [9., 11., 44., 26.], 16., white(230), LEFT)?;
        f.mono(date, [9., 37., 44., 24.], 14., white(150), LEFT)?;
        let size = (93. / value.len() as f32).min(33.);
        f.mono(&value, [53., 9., 30., 54.], size, TANGERINE, RIGHT)?;
        f.text("天", [84., 28., 8., 25.], 14., APRICOT, LEFT)?;
        f.meter([9., 78., 82., 8.], progress, gold, TANGERINE)?;
    } else {
        let tall = shape == Tall;
        f.text(
            label,
            [10., 13., 80., 17.],
            if tall { 14. } else { 8.5 },
            white(198),
            CENTER,
        )?;
        let size = (135. / value.len() as f32).min(if tall { 40. } else { 34. });
        f.mono(&value, [7., 30., 86., 43.], size, TANGERINE, CENTER)?;
        if tall {
            f.center(date, 64., 13., 12., white(110))?;
        }
        f.meter([15., 82., 70., 2.6], progress, gold, TANGERINE)?;
    }
    Ok(())
}

pub(super) fn workday(
    f: &Face<'_>,
    shape: Shape,
    radius: f32,
    today: u16,
    week: u16,
    pay: u16,
    status: &str,
    start: &str,
    end: &str,
) -> Result<()> {
    let [_, t, _, b] = f.rect;
    let bg = f.canvas.gradient(t, b, &[(0., [34, 36, 44, 244]), (1., [20, 22, 29, 244])])?;
    f.canvas.fill_gradient(f.rect, radius, &bg);
    let status = status.trim_end_matches(['✨', '🎉']).trim_end();
    if matches!(shape, Wide | Banner | Panorama) {
        let payday = if pay == 0 {
            "今日发薪".into()
        } else {
            format!("发薪 {pay}天")
        };
        f.heading(status, [8., 9., 54., 31.], 14.7, white(245), LEFT)?;
        f.text(&payday, [63., 9., 29., 31.], 13.5, AMBER, RIGHT)?;
        f.meter([8., 49., 84., 8.], today, APRICOT, AMBER)?;
        f.mono(start, [8., 63., 24., 25.], 14., white(155), LEFT)?;
        f.center(&format!("今日 {today}%"), 63., 25., 13.5, white(167))?;
        f.mono(end, [68., 63., 24., 25.], 14., white(155), RIGHT)?;
    } else if shape == Tall {
        f.heading("下班与发薪", [5., 5., 90., 12.], 14., WHITE, CENTER)?;
        f.center(status, 17., 10., 11., white(214))?;
        f.mono(
            &format!("{today}%"),
            [9., 26., 82., 14.],
            20.,
            APRICOT,
            CENTER,
        )?;
        f.meter([10., 42., 80., 3.], today, TANGERINE, AMBER)?;
        f.center(&format!("本周 {week}%"), 49., 11., 13., white(184))?;
        f.meter(
            [10., 62., 80., 3.],
            week,
            [16, 185, 129, 255],
            [94, 234, 212, 255],
        )?;
        f.center("距离发薪日", 71., 10., 12., white(156))?;
        f.center(&format!("{pay} 天"), 80., 14., 18., AMBER)?;
    } else {
        let body = 7.2;
        f.icon(CLOCK_ICON, [8., 7., 10., 12.], 8., APRICOT)?;
        f.heading("下班与发薪", [21., 7., 56., 12.], 8., WHITE, LEFT)?;
        f.text(status, [9., 25., 62., 12.], body, white(224), LEFT)?;
        f.mono(
            &format!("{today}%"),
            [70., 25., 21., 12.],
            7.8,
            [253, 186, 116, 255],
            RIGHT,
        )?;
        f.meter([9., 39., 82., 4.], today, TANGERINE, AMBER)?;
        f.text("本周进度", [9., 48., 56., 12.], body, white(183), LEFT)?;
        f.mono(
            &format!("{week}%"),
            [68., 48., 23., 12.],
            7.8,
            [110, 231, 183, 255],
            RIGHT,
        )?;
        f.meter(
            [9., 62., 82., 4.],
            week,
            [16, 185, 129, 255],
            [94, 234, 212, 255],
        )?;
        f.canvas
            .tile(f.area(9., 75., 82., 0.6), 0., rgba_color(white(18)));
        let payday = if pay == 0 {
            "就是今天".into()
        } else {
            format!("{pay} 天")
        };
        f.text("距离发薪日", [9., 78., 43., 16.], body, white(160), LEFT)?;
        f.heading(&payday, [52., 78., 39., 16.], body, AMBER, RIGHT)?;
    }
    Ok(())
}

fn calendar_dots(f: &Face<'_>, bounds: [f32; 4], count: u16, day: u16, diameter: f32) {
    let [l, t, r, b] = bounds;
    let d = diameter * f.unit;
    for row in 0..3 {
        let cols = if row == 2 { count - 20 } else { 10 };
        for col in 0..cols {
            let date = 10 * row + col + 1;
            let ink = if date == day {
                TANGERINE
            } else if date < day {
                white(51)
            } else {
                white(13)
            };
            let x = l + (r - l - d) * f32::from(col) / f32::from(cols - 1);
            let y = t + (b - t - d) * f32::from(row) * 0.5;
            f.canvas
                .tile([x, y, x + d, y + d], d * 0.5, rgba_color(ink));
        }
    }
}

fn monday_offset(day: u16, weekday: u16) -> u16 {
    // SYSTEMTIME uses Sunday = 0. Station's grid starts on Monday.
    (weekday + 6 + 7 - (day - 1) % 7) % 7
}

pub(super) fn calendar(
    f: &Face<'_>,
    shape: Shape,
    radius: f32,
    year: u16,
    month: u16,
    day: u16,
    weekday: u16,
    lunar: bool,
) -> Result<()> {
    let count = days(year, month);
    let weekday_text = WEEK[weekday as usize];
    let [_, t, _, b] = f.rect;
    let bg = f.canvas.gradient(t, b, &[(0., [34, 36, 44, 244]), (1., [20, 22, 29, 244])])?;
    f.canvas.fill_gradient(f.rect, radius, &bg);
    if !matches!(shape, Wide | Banner | Panorama) {
        if shape == Tall {
            f.center(&format!("{year}年{month}月"), 7., 12., 14., white(180))?;
            f.center(weekday_text, 20., 11., 15., APRICOT)?;
            f.center(&day.to_string(), 29., 32., 44., TANGERINE)?;
        } else {
            f.heading(
                &format!("{year}年{month}月"),
                [9., 7., 53., 14.],
                7.8,
                white(196),
                LEFT,
            )?;
            f.heading(weekday_text, [63., 7., 28., 14.], 7.8, APRICOT, RIGHT)?;
            f.text(&day.to_string(), [9., 20., 80., 45.], 29., TANGERINE, LEFT)?;
        }
        calendar_dots(f, f.area(9., 69., 82., 22.), count, day, 4.8);
        return Ok(());
    }

    f.heading(
        &format!("{month}月{day}日"),
        [4., 5., 22., 17.],
        10.,
        WHITE,
        LEFT,
    )?;
    f.heading(weekday_text, [26., 6., 11., 17.], 7., APRICOT, RIGHT)?;
    if lunar
        && let Some(label) = crate::status_panels::lunar_date(SYSTEMTIME {
            wYear: year,
            wMonth: month,
            wDay: day,
            ..Default::default()
        })
    {
        f.text(
            &format!("农历{label}"),
            [4., 21., 33., 15.],
            7.,
            white(157),
            LEFT,
        )?;
    }
    calendar_dots(f, f.area(4., 73., 33., 20.), count, day, 4.1);
    f.canvas
        .tile(f.area(40., 7., 0.3, 86.), 0., rgba_color(white(21)));
    let step = 53. / 7.;
    for (i, name) in ["一", "二", "三", "四", "五", "六", "日"]
        .iter()
        .enumerate()
    {
        let color = if i > 4 { white(176) } else { white(136) };
        f.heading(
            name,
            [43. + step * i as f32, 5., step, 11.],
            6.5,
            color,
            CENTER,
        )?;
    }
    let first = monday_offset(day, weekday);
    let rows = (first + count).div_ceil(7);
    let row_height = 77. / f32::from(rows);
    for n in 1..=count {
        let pos = first + n - 1;
        let x = 43. + step * f32::from(pos % 7);
        let y = 17. + row_height * f32::from(pos / 7);
        if n == day {
            let [l, t, r, b] = f.area(x, y, step, row_height);
            let rad = ((b - t) * 0.48).min(6.2 * f.unit);
            let (cx, cy) = ((l + r) / 2., (t + b) / 2.);
            f.canvas.tile(
                [cx - rad, cy - rad, cx + rad, cy + rad],
                rad,
                rgba_color(TANGERINE),
            );
        }
        let cell = [x, y, step, row_height];
        if n == day {
            f.heading(&n.to_string(), cell, 6.9, WHITE, CENTER)?;
        } else {
            f.text(&n.to_string(), cell, 6.8, white(214), CENTER)?;
        }
    }
    Ok(())
}

pub(super) fn weather_base(f: &Face<'_>, radius: f32, sky: &str, night: bool) -> Result<()> {
    let [l, t, r, b] = f.rect;
    // A diagonal wash approximates Station's blurred weather-dependent glow,
    // with the outer corners clipped by the same rounded face as the background.
    let glow = match sky {
        "晴" if night => [34, 37, 61, 248],
        "雨" | "雷雨" | "雷阵雨" | "细雨" | "阵雨" | "冻雨" | "冰雨" => {
            [22, 44, 60, 248]
        }
        "雪" | "阵雪" | "多云" | "雾" | "阴" => [39, 44, 56, 248],
        _ => [47, 39, 29, 248],
    };
    let brush = f.canvas.gradient_between(
        [l, b],
        [r, t],
        &[
            (0., [22, 24, 29, 243]),
            (0.58, [22, 24, 29, 243]),
            (1., glow),
        ],
    )?;
    f.canvas.fill_gradient(f.rect, radius, &brush);
    Ok(())
}

pub(super) fn weather(
    f: &Face<'_>,
    wide: bool,
    city: &str,
    temp: &str,
    sky: &str,
    out: &Outlook,
    range: &str,
) -> Result<()> {
    let pending = temp == "—" || temp.is_empty();
    if wide && pending {
        f.icon(CLOUD_SUN, [7., 23., 22., 54.], 36., APRICOT)?;
        f.heading(city, [34., 14., 59., 32.], 16., WHITE, LEFT)?;
        f.text(sky, [34., 51., 59., 30.], 14., white(174), LEFT)?;
        return Ok(());
    }
    if !wide {
        let city_width = (city.chars().count() as f32 * 8.5 + 1.5).min(41.);
        f.heading(city, [9., 8., city_width, 14.], 7.8, white(240), LEFT)?;
        f.icon(PIN_ICON, [10. + city_width, 8., 8., 14.], 6.8, white(148))?;
        f.icon(REFRESH_ICON, WEATHER_REFRESH, 7.4, white(168))?;
        if pending {
            // Show an intentional empty state instead of a fictitious
            // condition icon and a single oversized temperature dash.
            f.icon(CLOUD_SUN, [29., 30., 42., 36.], 28., [249, 183, 98, 255])?;
            f.center(sky, 70., 16., 7.7, white(194))?;
            return Ok(());
        }
    }
    let icon = if wide {
        [7., 14., 11., 27.]
    } else {
        [78., 8., 14., 14.]
    };
    if out.night && sky == "晴" {
        f.icon(
            MOON_ICON,
            icon,
            if wide { 21. } else { 12. },
            [176, 183, 255, 255],
        )?;
    } else if sky == "多云" && !out.night {
        f.icon(CLOUD_SUN, icon, if wide { 22. } else { 12. }, AMBER)?;
    } else {
        draw_weather_icon(f.canvas, sky, f.area(icon[0], icon[1], icon[2], icon[3]));
    }
    if wide {
        f.heading(city, [21., 10., 41., 35.], 16., WHITE, LEFT)?;
        f.mono(temp, [63., 9., 30., 37.], 27., WHITE, RIGHT)?;
        f.text(sky, [8., 57., 38., 29.], 14.5, white(175), LEFT)?;
        f.text(&out.wind, [46., 57., 46., 29.], 14., white(150), RIGHT)?;
    } else {
        let width = (temp.chars().count() as f32 * 12.7 + 2.).min(51.);
        if width + range.chars().count() as f32 * 3.9 > 81. {
            f.mono(temp, [8., 23., 84., 31.], 22., WHITE, LEFT)?;
            f.mono(range, [9., 52., 83., 12.], 7.4, white(151), LEFT)?;
        } else {
            f.mono(temp, [8., 28., width, 35.], 23., WHITE, LEFT)?;
            f.mono(
                range,
                [10. + width, 44., 82. - width, 14.],
                7.,
                white(145),
                LEFT,
            )?;
        }
        let detail = if out.wind.is_empty() {
            sky.into()
        } else {
            format!("{sky} · {}", out.wind)
        };
        f.text(&detail, [9., 68., 83., 12.], 7.2, white(204), LEFT)?;
        if !out.aqi.is_empty() {
            let short = out.aqi.chars().count() >= 6;
            let (label, width) = if short {
                ("空气", 15.)
            } else {
                ("空气指数", 28.)
            };
            f.text(label, [9., 81., width, 11.], 6.5, white(151), LEFT)?;
            f.text(
                &out.aqi,
                [9. + width, 81., 51. - width, 11.],
                6.5,
                EMERALD,
                LEFT,
            )?;
        }
        if !out.humidity.is_empty() {
            let x = if out.aqi.is_empty() { 9. } else { 60. };
            f.text(
                &format!("湿度 {}", out.humidity),
                [x, 81., 92. - x, 11.],
                6.5,
                white(145),
                LEFT,
            )?;
        }
    }
    Ok(())
}

pub(super) fn quote(
    f: &Face<'_>,
    shape: Shape,
    radius: f32,
    words: &str,
    copied: bool,
) -> Result<()> {
    let [_, t, _, b] = f.rect;
    let bg = f.canvas.gradient(
        t,
        b,
        &[
            (0., [88, 46, 24, 244]),
            (0.55, [36, 25, 22, 246]),
            (1., [20, 20, 26, 246]),
        ],
    )?;
    f.canvas.fill_gradient(f.rect, radius, &bg);
    let wide = matches!(shape, Wide | Banner | Panorama);
    let scale = if wide { 1.55 } else { 1. };
    f.icon(OPEN_QUOTE, [9., 7., 10., 13.], 8.0 * scale, APRICOT)?;
    f.heading(
        "每日一言",
        [21., 7., 43., 13.],
        8. * scale,
        white(245),
        LEFT,
    )?;
    let (glyph, ink) = if copied {
        (CHECK_ICON, EMERALD)
    } else {
        (COPY_ICON, white(178))
    };
    f.icon(glyph, QUOTE_COPY, 7.4 * scale, ink)?;
    f.icon(REFRESH_ICON, [80., 7., 11., 13.], 7.4 * scale, white(178))?;
    f.icon(CLOSE_QUOTE, [53., 55., 43., 43.], 35., [249, 115, 22, 24])?;
    let long = words.chars().count() > 18;
    let font_size = if shape == Tall {
        11.5
    } else if long {
        7.5 * scale
    } else {
        8.4 * scale
    };
    let font = popup::font_named(
        f.font.or(Some("Microsoft YaHei UI")),
        font_size,
        f.unit,
        DWRITE_FONT_WEIGHT_MEDIUM,
    )?;
    unsafe {
        font.SetTextAlignment(CENTER)?;
        font.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        let line = font_size * f.unit;
        font.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line * 1.62, line * 1.12)?;
    }
    let text: Vec<u16> = format!("“{words}”").encode_utf16().collect();
    f.canvas.formatted_text(
        &text,
        f.area(7., 25., 86., 68.),
        rgba_color(white(245)),
        &font,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn countdown_never_wraps_on_old_or_distant_dates() {
        assert_eq!(countdown_percent(-1), 100);
        assert_eq!(countdown_percent(0), 100);
        assert_eq!(countdown_percent(1), 99);
        assert_eq!(countdown_percent(99), 8);
        assert_eq!(countdown_percent(454), 8);
    }
    #[test]
    fn month_grid_starts_on_monday() {
        assert_eq!(monday_offset(1, 1), 0);
        assert_eq!(monday_offset(29, 0), 6);
        assert_eq!(monday_offset(19, 6), 1); // December 2026
    }
}
