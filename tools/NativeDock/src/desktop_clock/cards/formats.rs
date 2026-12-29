mod classic;
use super::*;
use crate::workspace::info::{Outlook, condition};
use Shape::*;

// Coordinates are percentages of the frame. Font sizes are relative to
// the short edge so a portrait template never stretches type or artwork.
struct Face<'a> {
    canvas: &'a Drawing,
    rect: [f32; 4],
    unit: f32,
    font: Option<&'a str>,
}
impl Face<'_> {
    fn area(&self, x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
        let [l, t, r, b] = self.rect;
        let dx = (r - l) / 100.;
        let dy = (b - t) / 100.;
        [l + x * dx, t + y * dy, l + (x + w) * dx, t + (y + h) * dy]
    }
    fn text(
        &self,
        value: &str,
        area: [f32; 4],
        size: f32,
        ink: Ink,
        align: DWRITE_TEXT_ALIGNMENT,
    ) -> Result<()> {
        let font = popup::font_named(
            self.font,
            size,
            self.unit,
            if size >= 16. {
                DWRITE_FONT_WEIGHT_BOLD
            } else {
                DWRITE_FONT_WEIGHT_MEDIUM
            },
        )?;
        unsafe {
            font.SetTextAlignment(align)?;
        }
        let [x, y, w, h] = area;
        self.canvas.formatted_text(
            &value.encode_utf16().collect::<Vec<_>>(),
            self.area(x, y, w, h),
            rgba_color(ink),
            &font,
        );
        Ok(())
    }
    fn center(&self, value: &str, y: f32, h: f32, size: f32, ink: Ink) -> Result<()> {
        self.text(
            value,
            [5., y, 90., h],
            size,
            ink,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )
    }
    fn bar(&self, y: f32, h: f32, value: f32, color: Ink) {
        let radius = self.unit * 3.;
        self.canvas.tile(
            self.area(10., y, 80., h),
            radius,
            rgba_color([255, 255, 255, 30]),
        );
        if value > 0. {
            self.canvas.tile(
                self.area(10., y, 80. * value.min(1.), h),
                radius,
                rgba_color(color),
            );
        }
    }
}
pub(super) fn draw_weather_icon(canvas: &Drawing, kind: &str, area: [f32; 4]) {
    let [l, t, r, b] = area;
    let side = (r - l).min(b - t);
    if side < 4. {
        return;
    }
    let cx = (l + r) * 0.5;
    let cy = (t + b) * 0.5;
    let circle = |x: f32, y: f32, rad: f32, c: Ink| {
        canvas.tile([x - rad, y - rad, x + rad, y + rad], rad, rgba_color(c));
    };
    let cloud = |ox: f32, oy: f32, sc: f32, c: Ink| {
        let bw = 0.72 * sc;
        let bh = 0.28 * sc;
        let base_y = oy + 0.14 * sc;
        canvas.tile(
            [ox - bw * 0.5, base_y - bh * 0.5, ox + bw * 0.5, base_y + bh * 0.5],
            bh * 0.5,
            rgba_color(c),
        );
        circle(ox - 0.14 * sc, base_y - 0.12 * sc, 0.18 * sc, c);
        circle(ox + 0.08 * sc, base_y - 0.18 * sc, 0.22 * sc, c);
        circle(ox + 0.23 * sc, base_y - 0.05 * sc, 0.13 * sc, c);
    };
    let sun_gold: Ink = [255, 206, 86, 255];
    let sun_ray: Ink = [255, 218, 120, 220];
    let cloud_white: Ink = [236, 241, 248, 248];
    let cloud_back: Ink = [165, 176, 198, 190];
    let rain_blue: Ink = [116, 190, 255, 242];
    let snow_ice: Ink = [212, 236, 255, 248];

    match kind {
        "晴" => {
            circle(cx, cy, side * 0.22, sun_gold);
            let inner = side * 0.31;
            let outer = side * 0.42;
            let stroke = (side * 0.075).max(1.2);
            for i in 0..8 {
                let angle = i as f32 * std::f32::consts::FRAC_PI_4;
                let (sin, cos) = angle.sin_cos();
                canvas.line(
                    [cx + cos * inner, cy + sin * inner],
                    [cx + cos * outer, cy + sin * outer],
                    stroke,
                    rgba_color(sun_ray),
                );
            }
        }
        "多云" => {
            circle(cx + side * 0.16, cy - side * 0.16, side * 0.17, sun_gold);
            cloud(cx - side * 0.04, cy + side * 0.05, side * 0.94, cloud_white);
        }
        "雨" | "雷雨" | "雷阵雨" | "细雨" | "阵雨" | "冻雨" | "冰雨" => {
            cloud(cx, cy - side * 0.10, side * 0.90, cloud_white);
            let stroke = (side * 0.075).max(1.2);
            let y0 = cy + side * 0.20;
            let y1 = cy + side * 0.36;
            for dx in [-0.20, 0., 0.20] {
                if matches!(kind, "雷雨" | "雷阵雨") && dx == 0. {
                    let mid = y0 + (y1 - y0) * 0.52;
                    canvas.line(
                        [cx + side * 0.03, y0 - side * 0.02],
                        [cx - side * 0.05, mid],
                        stroke * 1.05,
                        rgba_color(sun_gold),
                    );
                    canvas.line(
                        [cx - side * 0.05, mid],
                        [cx + side * 0.04, mid],
                        stroke * 1.05,
                        rgba_color(sun_gold),
                    );
                    canvas.line(
                        [cx + side * 0.04, mid],
                        [cx - side * 0.03, y1 + side * 0.03],
                        stroke * 1.05,
                        rgba_color(sun_gold),
                    );
                } else {
                    canvas.line(
                        [cx + side * dx, y0],
                        [cx + side * (dx - 0.05), y1],
                        stroke,
                        rgba_color(rain_blue),
                    );
                }
            }
        }
        "雪" | "阵雪" => {
            cloud(cx, cy - side * 0.10, side * 0.90, cloud_white);
            let r = (side * 0.055).max(1.2);
            for (dx, dy) in [(-0.20, 0.26), (0., 0.32), (0.20, 0.26)] {
                circle(cx + side * dx, cy + side * dy, r, snow_ice);
            }
        }
        _ => {
            cloud(cx + side * 0.10, cy - side * 0.10, side * 0.72, cloud_back);
            cloud(cx - side * 0.04, cy + side * 0.06, side * 0.94, cloud_white);
        }
    }
}
fn forecast(
    f: &Face<'_>,
    shape: Shape,
    city: &str,
    temp: &str,
    sky: &str,
    out: &Outlook,
) -> Result<()> {
    let left = DWRITE_TEXT_ALIGNMENT_LEADING;
    let center = DWRITE_TEXT_ALIGNMENT_CENTER;
    let right = DWRITE_TEXT_ALIGNMENT_TRAILING;
    let range = out
        .days
        .first()
        .map(|(_, lo, hi, _)| format!("{lo}° / {hi}°"))
        .unwrap_or_default();
    if shape == Tall {
        f.center(city, 9., 12., 15., WHITE)?;
        draw_weather_icon(f.canvas, sky, f.area(26., 23., 48., 20.));
        f.center(temp, 44., 20., 31., WHITE)?;
        f.center(sky, 67., 11., 13., WHITE)?;
        f.center(&range, 81., 11., 12., DIM)?;
    } else if matches!(shape, Wide | Square) {
        return classic::weather(f, shape == Wide, city, temp, sky, out, &range);
    } else if out.hours.is_empty() {
        f.text(city, [8., 9., 60., 18.], 11., WHITE, left)?;
        draw_weather_icon(f.canvas, sky, f.area(70., 8., 22., 22.));
        f.text(temp, [8., 29., 84., 34.], 29., WHITE, left)?;
        f.text(sky, [8., 65., 84., 17.], 11., WHITE, left)?;
        f.text(&range, [8., 81., 84., 12.], 9.5, DIM, left)?;
    } else if shape == Banner {
        f.text(city, [7., 9., 40., 15.], 9.5, WHITE, left)?;
        f.text(temp, [7., 22., 36., 25.], 22., WHITE, left)?;
        draw_weather_icon(f.canvas, sky, f.area(81., 7., 12., 22.));
        let detail = if range.is_empty() {
            sky.to_string()
        } else {
            format!("{sky}  {range}")
        };
        f.text(&detail, [45., 29., 48., 14.], 9., DIM, right)?;
        f.canvas.tile(
            f.area(7., 49., 86., 0.6),
            0.,
            rgba_color([255, 255, 255, 22]),
        );
        let hours: Vec<_> = out.hours.iter().take(5).collect();
        let step = 86. / hours.len().max(1) as f32;
        for (i, (time, degree, code)) in hours.into_iter().enumerate() {
            let x = 7. + step * i as f32;
            f.text(time, [x, 54., step, 12.], 7.5, DIM, center)?;
            draw_weather_icon(f.canvas, condition(*code), f.area(x, 66., step, 13.));
            f.text(&format!("{degree}°"), [x, 80., step, 12.], 8.5, WHITE, center)?;
        }
    } else {
        let list = !out.days.is_empty();
        let scale = if shape == Panorama { 1.22 } else { 1. };
        let cut = if list { 33. } else { 48. };
        f.text(city, [8., 6., 48., cut * 0.30], 6.0 * scale, WHITE, left)?;
        f.text(temp, [7.5, cut * 0.38, 42., cut * 0.56], 14.0 * scale, WHITE, left)?;
        draw_weather_icon(f.canvas, sky, f.area(79., 6., 13., cut * 0.42));
        let detail = if range.is_empty() {
            sky.to_string()
        } else {
            format!("{sky}  {range}")
        };
        f.text(&detail, [46., cut * 0.56, 46., cut * 0.34], 5.4 * scale, DIM, right)?;
        f.canvas.tile(
            f.area(8., cut + 1., 84., 0.4),
            0.,
            rgba_color([255, 255, 255, 22]),
        );
        let hours: Vec<_> = out.hours.iter().take(5).collect();
        let row = if list { 22. } else { 40. };
        let step = 84. / hours.len().max(1) as f32;
        for (i, (time, degree, code)) in hours.into_iter().enumerate() {
            let x = 8. + step * i as f32;
            f.text(time, [x, cut + 4., step, row * 0.28], 4.6 * scale, DIM, center)?;
            draw_weather_icon(
                f.canvas,
                condition(*code),
                f.area(x, cut + 4. + row * 0.30, step, row * 0.34),
            );
            f.text(
                &format!("{degree}°"),
                [x, cut + 4. + row * 0.66, step, row * 0.30],
                5.0 * scale,
                WHITE,
                center,
            )?;
        }
        if list {
            f.canvas.tile(
                f.area(8., 62., 84., 0.4),
                0.,
                rgba_color([255, 255, 255, 22]),
            );
            let line = 28. / out.days.len().max(1) as f32;
            for (i, (day, lo, hi, code)) in out.days.iter().enumerate() {
                let y = 66. + i as f32 * line;
                f.text(day, [8., y, 24., line], 5.0 * scale, WHITE, left)?;
                draw_weather_icon(
                    f.canvas,
                    condition(*code),
                    f.area(34., y + line * 0.14, 9., line * 0.72),
                );
                f.text(condition(*code), [44., y, 20., line], 5.0 * scale, DIM, left)?;
                f.text(
                    &format!("{lo}° / {hi}°"),
                    [64., y, 28., line],
                    5.0 * scale,
                    WHITE,
                    right,
                )?;
            }
        }
    }
    Ok(())
}
pub(super) fn hover(
    canvas: &Drawing,
    kind: Widget,
    shape: Option<Shape>,
    radius: f32,
    rect: [f32; 4],
) -> Result<()> {
    let [l, t, r, b] = rect;
    let f = Face { canvas, rect, unit: (r - l).min(b - t) / 100., font: None };
    match kind {
        Sticker if shape != Some(Small) => {
            canvas.tile(rect, radius, rgba_color([0, 0, 0, 38]));
            let size = if matches!(shape, Some(Tall | Wide)) { 21. } else { 11. };
            f.glyph("\u{E70F}", [35., 35., 30., 30.], size, WHITE)?;
        }
        Work if matches!(shape, Some(Square | Large)) => {
            canvas.tile(f.area(79., 7., 13., 13.), 4. * f.unit, rgba_color([255, 255, 255, 22]));
            f.glyph("\u{E713}", [79., 7., 13., 13.], 8., WHITE)?;
        }
        Bookmark => canvas.tile(rect, radius, rgba_color([255, 255, 255, 18])),
        Countdown | Weather => canvas.tile(rect, radius, rgba_color([255, 255, 255, 5])),
        _ => {}
    }
    Ok(())
}

pub(super) fn draw(
    canvas: &Drawing,
    data: &Content,
    shape: Shape,
    radius: f32,
    bounds: [f32; 4],
    font: Option<&str>,
) -> Result<bool> {
    let [l, t, r, b] = bounds;
    let f = Face {
        canvas,
        rect: bounds,
        unit: (r - l).min(b - t) / 100.,
        font,
    };
    let horizontal = matches!(shape, Wide | Banner);
    let tall = shape == Tall;
    let small = shape == Small;
    let left = DWRITE_TEXT_ALIGNMENT_LEADING;
    let center = DWRITE_TEXT_ALIGNMENT_CENTER;
    let right = DWRITE_TEXT_ALIGNMENT_TRAILING;
    match data {
        Content::Forecast(city, temp, sky, out) => {
            classic::weather_base(&f, radius, sky, out.night)?;
            if small {
                f.center(city, 5., 31., 20., WHITE)?;
                f.center(temp, 31., 43., 36., WHITE)?;
                f.center(sky, 70., 26., 18., DIM)?;
            } else {
                forecast(&f, shape, city, temp, sky, out)?;
            }
        }
        Content::Time(time) if !horizontal => {
            let dots = |n: u16, y: f32| {
                let value = format!("{n:02}");
                let scale = 7.4 * f.unit;
                let x = (l + r - scale * crate::desktop_clock::mini_text_cols(&value)) * 0.5;
                crate::desktop_clock::draw_mini_text(
                    canvas,
                    x,
                    t + (b - t) * y,
                    scale,
                    &value,
                    rgba_color(if y < 0.4 { WHITE } else { MINT }),
                    rgba_color(MINT),
                    rgba_color([0, 0, 0, 75]),
                );
            };
            if tall {
                dots(time.wHour, 0.20);
                dots(time.wMinute, 0.49);
                f.center(WEEK[time.wDayOfWeek as usize], 78., 12., 15., DIM)?;
            } else {
                dots(time.wHour, 0.08);
                dots(time.wMinute, 0.54);
            }
        }
        Content::Words(words, style, protrude) => {
            classic::capsule(&f, shape, radius, words, style, *protrude)?;
        }
        Content::Month(y, m, d, w, lunar) => {
            classic::calendar(&f, shape, radius, *y, *m, *d, *w, *lunar)?;
        }
        Content::Link { title, url, icon, hide_title } => {
            classic::bookmark(&f, shape, radius, title, url, icon, *hide_title)?;
        }
        Content::Day(y, m, d, w) if tall || horizontal || small => {
            if horizontal {
                f.text(&d.to_string(), [8., 10., 38., 80.], 46., ORANGE, center)?;
                f.text(&format!("{y}年{m}月"), [48., 18., 46., 30.], 13., DIM, left)?;
                f.text(WEEK[*w as usize], [48., 50., 46., 32.], 17., WHITE, left)?;
            } else if tall {
                f.center(&format!("{m}月"), 10., 15., 16., DIM)?;
                f.center(&d.to_string(), 27., 36., 46., ORANGE)?;
                f.center(WEEK[*w as usize], 64., 13., 15., WHITE)?;
                f.bar(85., 3., *d as f32 / days(*y, *m) as f32, ORANGE);
            } else {
                f.center(WEEK[*w as usize], 15., 22., 15., ORANGE)?;
                f.center(&d.to_string(), 36., 48., 38., WHITE)?;
            }
        }
        Content::Progress { today, week, pay, status, start, end } => {
            classic::workday(&f, shape, radius, *today, *week, *pay, status, start, end)?;
        }
        Content::Stats(v) if small || tall || horizontal => {
            for (i, (label, value, ink)) in [("CPU", v.cpu, MINT), ("内存", v.memory, ORANGE)]
                .into_iter()
                .enumerate()
            {
                let value = value.map_or_else(|| "—".into(), |n| format!("{n}%"));
                if horizontal {
                    let x = 3. + i as f32 * 47.;
                    f.text(label, [x, 9., 47., 33.], 16., DIM, center)?;
                    f.text(&value, [x, 40., 47., 46.], 25., ink, center)?;
                } else if tall {
                    let y = 7. + i as f32 * 34.;
                    f.center(label, y, 12., 15., DIM)?;
                    f.center(&value, y + 11., 18., 25., ink)?;
                } else {
                    let y = 10. + i as f32 * 38.;
                    f.text(label, [9., y, 41., 39.], 14., DIM, left)?;
                    f.text(&value, [48., y, 43., 39.], 16., ink, right)?;
                }
            }
            if tall {
                f.center(&format!("↓ {}", v.network[1]), 77., 15., 12., WHITE)?;
            }
        }
        Content::Event(label, date, n) => {
            classic::countdown(&f, shape, radius, label, date, *n)?;
        }
        Content::Timer(time, task) if small || tall => {
            f.center(task, if tall { 13. } else { 8. }, 24., 15., DIM)?;
            if tall && time.contains(':') {
                for (i, part) in time.split(':').take(3).enumerate() {
                    f.center(
                        part,
                        34. + i as f32 * 18.,
                        18.,
                        28.,
                        if i == 2 { [190, 174, 255, 255] } else { WHITE },
                    )?;
                }
            } else {
                f.center(
                    time,
                    37.,
                    43.,
                    if time.len() > 9 { 13. } else { 17. },
                    WHITE,
                )?;
            }
        }
        Content::Playing(title, artist, cover, on) => {
            use crate::glyphs::{self, Glyph};
            let cover_img = if !cover.is_empty() {
                canvas.bitmap_and_accent(cover).ok()
            } else {
                None
            };
            let accent = cover_img
                .as_ref()
                .and_then(|(_, a)| *a)
                .map(|[ar, ag, ab]| [ar, ag, ab, 255])
                .unwrap_or(if *on { [244, 114, 128, 255] } else { [138, 150, 176, 255] });
            let w = r - l;
            let h = b - t;

            // Base obsidian canvas
            canvas.tile(bounds, radius, rgba_color([14, 16, 22, 248]));

            // Full-bleed cinematic album cover backdrop (aspect-fill, zero distortion)
            if let Some((img, _)) = cover_img.as_ref() {
                canvas.rounded_bitmap_cover(img, bounds, radius, 1.);
                let scrim = if matches!(shape, Wide | Banner) {
                    canvas.gradient_between(
                        [l, t],
                        [r, t],
                        &[
                            (0., [14, 16, 22, 138]),
                            (0.38, [14, 16, 22, 208]),
                            (0.72, [12, 14, 20, 236]),
                            (1., [10, 12, 18, 244]),
                        ],
                    )?
                } else {
                    // Poster scrim for Square (2x2), Tall (1x2), Large (4x4):
                    // top half showcases crisp full-bleed album art, bottom half fades to obsidian.
                    canvas.gradient_between(
                        [l, t],
                        [l, b],
                        &[
                            (0., [12, 14, 20, 16]),
                            (0.42, [12, 14, 20, 72]),
                            (0.70, [10, 12, 18, 212]),
                            (1., [8, 10, 16, 246]),
                        ],
                    )?
                };
                canvas.fill_gradient(bounds, radius, &scrim);
                // Ambient accent color wash clipped cleanly inside the rounded card
                let wash = canvas.gradient_between(
                    [l, t],
                    [r, b],
                    &[
                        (0., [accent[0], accent[1], accent[2], if *on { 48 } else { 20 }]),
                        (0.55, [accent[0], accent[1], accent[2], if *on { 18 } else { 6 }]),
                        (1., [accent[0], accent[1], accent[2], 0]),
                    ],
                )?;
                canvas.fill_gradient(bounds, radius, &wash);
            } else {
                let bg = canvas.gradient_between(
                    [l, t],
                    [r, b],
                    if *on {
                        &[(0., [54, 28, 48, 248]), (0.55, [22, 20, 30, 248]), (1., [13, 15, 22, 248])]
                    } else {
                        &[(0., [32, 36, 48, 248]), (0.6, [19, 22, 30, 248]), (1., [13, 15, 22, 248])]
                    },
                )?;
                canvas.fill_gradient(bounds, radius, &bg);
            }

            // Crisp specular rim highlight
            canvas.stroke(
                [l + 0.5, t + 0.5, r - 0.5, b - 0.5],
                radius,
                1.,
                rgba_color([255, 255, 255, 34]),
            );

            // Sleeve + peeking grooved vinyl disc (for Wide & Banner)
            let draw_vinyl_sleeve = |area: [f32; 4], peek: f32| -> Result<()> {
                let d = (area[2] - area[0]).min(area[3] - area[1]);
                let cr = (d * 0.18).clamp(7., 13.);
                // Peeking black vinyl disc behind the right edge of the sleeve
                let disc_r = d * 0.45;
                let disc_cx = area[2] - d * (0.5 - peek);
                let disc_cy = (area[1] + area[3]) * 0.5;
                canvas.tile(
                    [disc_cx - disc_r, disc_cy - disc_r, disc_cx + disc_r, disc_cy + disc_r],
                    disc_r,
                    rgba_color([16, 18, 24, 248]),
                );
                canvas.stroke(
                    [disc_cx - disc_r * 0.78, disc_cy - disc_r * 0.78, disc_cx + disc_r * 0.78, disc_cy + disc_r * 0.78],
                    disc_r * 0.78,
                    0.8,
                    rgba_color([255, 255, 255, 24]),
                );
                canvas.stroke(
                    [disc_cx - disc_r * 0.56, disc_cy - disc_r * 0.56, disc_cx + disc_r * 0.56, disc_cy + disc_r * 0.56],
                    disc_r * 0.56,
                    0.8,
                    rgba_color([255, 255, 255, 18]),
                );
                let lbl = disc_r * 0.36;
                canvas.tile(
                    [disc_cx - lbl, disc_cy - lbl, disc_cx + lbl, disc_cy + lbl],
                    lbl,
                    rgba_color(accent),
                );
                let hole = (disc_r * 0.12).max(1.5);
                canvas.tile(
                    [disc_cx - hole, disc_cy - hole, disc_cx + hole, disc_cy + hole],
                    hole,
                    rgba_color([14, 16, 22, 255]),
                );
                // Soft shadow under the album sleeve
                canvas.tile(
                    [area[0] + 1.5, area[1] + 2.5, area[2] + 1.5, area[3] + 2.5],
                    cr,
                    rgba_color([0, 0, 0, 92]),
                );
                if let Some((img, _)) = cover_img.as_ref() {
                    canvas.rounded_bitmap_cover(img, area, cr, 1.);
                } else {
                    let sleeve = canvas.gradient_between(
                        [area[0], area[1]],
                        [area[2], area[3]],
                        if *on {
                            &[(0., [236, 98, 118, 244]), (1., [98, 42, 82, 248])]
                        } else {
                            &[(0., [58, 66, 86, 244]), (1., [30, 34, 46, 248])]
                        },
                    )?;
                    canvas.fill_gradient(area, cr, &sleeve);
                    let cx = (area[0] + area[2]) * 0.5;
                    let cy = (area[1] + area[3]) * 0.5;
                    if let Ok(note) = Glyph::new(canvas, glyphs::NOTE) {
                        note.draw(
                            canvas,
                            [cx, cy],
                            d * 0.42,
                            rgba_color([255, 255, 255, 232]),
                            (d * 0.055).max(1.3),
                        );
                    }
                }
                canvas.stroke(
                    [area[0] + 0.5, area[1] + 0.5, area[2] - 0.5, area[3] - 0.5],
                    cr,
                    1.,
                    rgba_color([255, 255, 255, 48]),
                );
                Ok(())
            };

            let draw_eq = |ex: f32, ey: f32, bw: f32, gap: f32, max_h: f32| {
                let heights = [0.46f32, 0.96, 0.64, 0.84];
                let ink = if *on { accent } else { [180, 188, 205, 110] };
                for (i, &frac) in heights.iter().enumerate() {
                    let bh = if *on { max_h * frac } else { (max_h * 0.25).max(1.6) };
                    let bx = ex + i as f32 * (bw + gap);
                    canvas.tile(
                        [bx, ey + (max_h - bh) * 0.5, bx + bw, ey + (max_h + bh) * 0.5],
                        bw * 0.5,
                        rgba_color(ink),
                    );
                }
            };

            let draw_controls = |x_prev: f32, x_play: f32, x_next: f32, cy: f32, pill_r: f32, icon_s: f32| {
                if let Ok(g) = Glyph::new(canvas, glyphs::PREVIOUS) {
                    g.draw(canvas, [x_prev, cy], icon_s, rgba_color([236, 240, 248, 218]), 0.);
                }
                canvas.tile(
                    [x_play - pill_r, cy - pill_r, x_play + pill_r, cy + pill_r],
                    pill_r,
                    rgba_color(if *on { [255, 255, 255, 232] } else { [255, 255, 255, 38] }),
                );
                let play_glyph = if *on { glyphs::PAUSE } else { glyphs::PLAY };
                if let Ok(g) = Glyph::new(canvas, play_glyph) {
                    let nudge = if *on { 0. } else { icon_s * 0.08 };
                    g.draw(
                        canvas,
                        [x_play + nudge, cy],
                        icon_s * 0.86,
                        rgba_color(if *on { [16, 18, 24, 255] } else { WHITE }),
                        0.,
                    );
                }
                if let Ok(g) = Glyph::new(canvas, glyphs::NEXT) {
                    g.draw(canvas, [x_next, cy], icon_s, rgba_color([236, 240, 248, 218]), 0.);
                }
            };

            if shape == Wide {
                let d = h * 0.52;
                let cx = l + h * 0.14;
                let cy = (t + b - d) * 0.5;
                draw_vinyl_sleeve([cx, cy, cx + d, cy + d], 0.22)?;
                let tx = ((cx + d * 1.22 - l) / w) * 100. + 4.5;
                let tw = (94.5 - tx).max(28.);
                f.text(title, [tx, 10., (tw - 10.).max(20.), 29.], 15.2, WHITE, left)?;
                draw_eq(r - h * 0.27, t + h * 0.17, f.unit * 1.7, f.unit * 1.4, f.unit * 10.5);
                f.text(artist, [tx, 39., tw, 21.], 11.6, [220, 226, 238, 195], left)?;
                let ctrl_y = t + h * 0.77;
                let pill_r = (h * 0.132).clamp(9., 13.5);
                let icon_s = (h * 0.118).clamp(8., 12.);
                draw_controls(
                    l + w * 0.50,
                    l + w * 0.66,
                    l + w * 0.82,
                    ctrl_y,
                    pill_r,
                    icon_s,
                );
            } else if shape == Banner {
                let d = h * 0.70;
                let cx = l + h * 0.14;
                let cy = (t + b - d) * 0.5;
                draw_vinyl_sleeve([cx, cy, cx + d, cy + d], 0.28)?;
                let tx = ((cx + d * 1.28 - l) / w) * 100. + 4.5;
                let tw = (93.5 - tx).max(24.);
                let status = if *on { "正在播放" } else if title == "等待播放" { "等待播放" } else { "已暂停" };
                let badge = f.area(tx, 13., 19., 13.5);
                canvas.tile(
                    badge,
                    (badge[3] - badge[1]) * 0.5,
                    rgba_color([accent[0], accent[1], accent[2], 42]),
                );
                f.text(status, [tx, 13., 19., 13.5], 8., accent, center)?;
                draw_eq(r - h * 0.24, t + h * 0.15, f.unit * 1.8, f.unit * 1.5, f.unit * 9.5);
                f.text(title, [tx, 31., tw, 22.], 15., WHITE, left)?;
                f.text(artist, [tx, 53., tw, 15.], 10.8, [215, 222, 236, 192], left)?;
                let ctrl_y = t + h * 0.80;
                let pill_r = (h * 0.095).clamp(10., 14.);
                let icon_s = (h * 0.088).clamp(8.5, 12.5);
                draw_controls(
                    l + w * 0.53,
                    l + w * 0.68,
                    l + w * 0.83,
                    ctrl_y,
                    pill_r,
                    icon_s,
                );
            } else if tall {
                // Full-bleed vertical poster card
                if cover_img.is_none() {
                    let d = w * 0.56;
                    draw_vinyl_sleeve([(l + r - d) * 0.5, t + h * 0.12, (l + r + d) * 0.5, t + h * 0.12 + d], 0.18)?;
                } else {
                    let pill = [r - w * 0.34, t + h * 0.06, r - w * 0.10, t + h * 0.14];
                    canvas.tile(pill, (pill[3] - pill[1]) * 0.5, rgba_color([12, 14, 20, 148]));
                    draw_eq(pill[0] + (pill[2] - pill[0]) * 0.22, pill[1] + (pill[3] - pill[1]) * 0.22, f.unit * 1.6, f.unit * 1.3, (pill[3] - pill[1]) * 0.56);
                }
                f.center(title, 54., 13., 13.5, WHITE)?;
                f.center(artist, 66., 11., 10.5, [215, 222, 236, 190])?;
                let ctrl_y = t + h * 0.86;
                let pill_r = (w * 0.14).clamp(9., 13.);
                let icon_s = (w * 0.12).clamp(7.5, 11.);
                draw_controls(
                    l + w * 0.24,
                    l + w * 0.50,
                    l + w * 0.76,
                    ctrl_y,
                    pill_r,
                    icon_s,
                );
            } else {
                // Square (2x2) & Large (4x4): Full-bleed Apple Music Poster Card
                if cover_img.is_none() {
                    let d = w * 0.44;
                    draw_vinyl_sleeve([l + w * 0.10, t + h * 0.10, l + w * 0.10 + d, t + h * 0.10 + d], 0.22)?;
                }
                let pill = [r - w * 0.24, t + h * 0.08, r - w * 0.08, t + h * 0.18];
                canvas.tile(pill, (pill[3] - pill[1]) * 0.5, rgba_color([12, 14, 20, 152]));
                draw_eq(
                    pill[0] + (pill[2] - pill[0]) * 0.22,
                    pill[1] + (pill[3] - pill[1]) * 0.24,
                    f.unit * 1.7,
                    f.unit * 1.4,
                    (pill[3] - pill[1]) * 0.52,
                );
                f.text(title, [9., 56., 82., 13.], 10.8, WHITE, left)?;
                f.text(artist, [9., 68.5, 82., 10.5], 8.2, [215, 222, 236, 192], left)?;
                let ctrl_y = t + h * 0.87;
                let pill_r = (h * 0.072).clamp(8.5, 13.);
                let icon_s = (h * 0.064).clamp(7.5, 11.5);
                draw_controls(
                    l + w * 0.26,
                    l + w * 0.50,
                    l + w * 0.74,
                    ctrl_y,
                    pill_r,
                    icon_s,
                );
            }
        }
        Content::Saying(words, copied) => classic::quote(&f, shape, radius, words, *copied)?,
        Content::QuickTool(kind, active_scene) => {
            use crate::glyphs::Glyph;
            const COPY_PATH: &str = "M 8 5 H 6 Q 4 5 4 7 V 19 Q 4 21 6 21 H 18 Q 20 21 20 19 V 7 Q 20 5 18 5 H 16 M 8 3 H 16 V 7 H 8 Z M 8 12 H 16 M 8 16 H 13";
            const FILES_PATH: &str = "M 2 8 V 6 Q 2 4 4 4 H 9 L 12 7 H 20 Q 22 7 22 9 V 18 Q 22 20 20 20 H 4 Q 2 20 2 18 Z M 2 10 H 22";
            let w = r - l;
            let h = b - t;
            match kind {
                QuickKind::Clipboard | QuickKind::Shelf => {
                    let is_clip = *kind == QuickKind::Clipboard;
                    let (icon_path, accent, title, sub) = if is_clip {
                        (COPY_PATH, [112, 229, 189, 255], "剪贴板历史", "点击查看复制记录")
                    } else {
                        (FILES_PATH, [131, 194, 255, 255], "文件暂存", "临时中转与拖拽")
                    };
                    if small {
                        let box_s = (w.min(h) * 0.44).round();
                        let cx = (l + r) * 0.5;
                        let cy = t + h * 0.38;
                        canvas.tile(
                            [cx - box_s * 0.5, cy - box_s * 0.5, cx + box_s * 0.5, cy + box_s * 0.5],
                            (box_s * 0.28).max(7.),
                            rgba_color([accent[0], accent[1], accent[2], 32]),
                        );
                        if let Ok(g) = Glyph::new(canvas, icon_path) {
                            g.draw(canvas, [cx, cy], box_s * 0.56, rgba_color(accent), (box_s * 0.06).max(1.3));
                        }
                        f.center(if is_clip { "剪贴板" } else { "暂存架" }, 66., 24., 15., WHITE)?;
                    } else if horizontal {
                        let box_s = (h * 0.52).round();
                        let bx = l + h * 0.18;
                        let by = (t + b - box_s) * 0.5;
                        canvas.tile(
                            [bx, by, bx + box_s, by + box_s],
                            (box_s * 0.28).max(8.),
                            rgba_color([accent[0], accent[1], accent[2], 32]),
                        );
                        if let Ok(g) = Glyph::new(canvas, icon_path) {
                            g.draw(
                                canvas,
                                [bx + box_s * 0.5, by + box_s * 0.5],
                                box_s * 0.56,
                                rgba_color(accent),
                                (box_s * 0.055).max(1.4),
                            );
                        }
                        let tx = ((bx + box_s - l) / w) * 100. + 6.;
                        f.text(title, [tx, 18., (86. - tx).max(20.), 30.], 15., WHITE, left)?;
                        f.text(sub, [tx, 50., (86. - tx).max(20.), 26.], 11.5, DIM, left)?;
                        f.text("›", [85., 26., 10., 48.], 22., DIM, center)?;
                    } else {
                        // Square (2x2)
                        let bx = l + w * 0.09;
                        let by = t + h * 0.09;
                        let bs = (w * 0.15).round();
                        canvas.tile(
                            [bx, by, bx + bs, by + bs],
                            (bs * 0.30).max(5.),
                            rgba_color([accent[0], accent[1], accent[2], 34]),
                        );
                        if let Ok(g) = Glyph::new(canvas, icon_path) {
                            g.draw(
                                canvas,
                                [bx + bs * 0.5, by + bs * 0.5],
                                bs * 0.60,
                                rgba_color(accent),
                                (bs * 0.07).max(1.2),
                            );
                        }
                        f.text(title, [28., 9.5, 62., 14.], 8.2, WHITE, left)?;
                        canvas.tile(f.area(9., 28., 82., 0.6), 0., rgba_color([255, 255, 255, 16]));
                        let tray = f.area(9., 36., 82., 40.);
                        canvas.tile(tray, 10., rgba_color([255, 255, 255, 10]));
                        canvas.stroke(tray, 10., 1., rgba_color([255, 255, 255, 18]));
                        if let Ok(g) = Glyph::new(canvas, icon_path) {
                            g.draw(
                                canvas,
                                [(tray[0] + tray[2]) * 0.5, (tray[1] + tray[3]) * 0.5],
                                (tray[3] - tray[1]) * 0.44,
                                rgba_color([accent[0], accent[1], accent[2], 190]),
                                1.5,
                            );
                        }
                        f.center(sub, 80., 13., 7.2, DIM)?;
                    }
                }
                QuickKind::Scene => {
                    let scenes = ["默认", "工作", "游戏", "观影", "睡眠"];
                    let current = (*active_scene as usize).min(scenes.len() - 1);
                    let active_bg = [249, 115, 22, 46];
                    let active_border = [249, 115, 22, 165];
                    let active_ink = [251, 146, 60, 255];
                    if shape == Square {
                        f.text("场景切换", [9., 8., 50., 13.], 8.2, WHITE, left)?;
                        f.text(scenes[current], [60., 8., 31., 13.], 7.6, active_ink, right)?;
                        canvas.tile(f.area(9., 25., 82., 0.6), 0., rgba_color([255, 255, 255, 16]));
                        // Top row: 3 pills (0, 1, 2); Bottom row: 2 pills (3, 4)
                        let gap = 4.;
                        for i in 0..3 {
                            let pw = (82. - gap * 2.) / 3.;
                            let px = 9. + i as f32 * (pw + gap);
                            let rect = f.area(px, 34., pw, 25.);
                            let on = i == current;
                            canvas.tile(rect, 9., rgba_color(if on { active_bg } else { [255, 255, 255, 13] }));
                            if on {
                                canvas.stroke(rect, 9., 1., rgba_color(active_border));
                            }
                            f.text(scenes[i], [px, 34., pw, 25.], 7.8, if on { active_ink } else { WHITE }, center)?;
                        }
                        for i in 0..2 {
                            let pw = (82. - gap) / 2.;
                            let px = 9. + i as f32 * (pw + gap);
                            let rect = f.area(px, 65., pw, 25.);
                            let on = i + 3 == current;
                            canvas.tile(rect, 9., rgba_color(if on { active_bg } else { [255, 255, 255, 13] }));
                            if on {
                                canvas.stroke(rect, 9., 1., rgba_color(active_border));
                            }
                            f.text(scenes[i + 3], [px, 65., pw, 25.], 7.8, if on { active_ink } else { WHITE }, center)?;
                        }
                    } else {
                        // Wide (2x1) & Banner (4x2): header + 5 scene pills along bottom
                        let is_banner = shape == Banner;
                        f.text(
                            "场景切换",
                            [7., 10., 46., 24.],
                            if is_banner { 11.5 } else { 13.5 },
                            WHITE,
                            left,
                        )?;
                        f.text(
                            scenes[current],
                            [54., 10., 39., 24.],
                            if is_banner { 10.5 } else { 12. },
                            active_ink,
                            right,
                        )?;
                        let track = f.area(7., 44., 86., 44.);
                        canvas.tile(track, (track[3] - track[1]) * 0.32, rgba_color([255, 255, 255, 11]));
                        let pw = 86. / 5.;
                        for (i, label) in scenes.iter().enumerate() {
                            let px = 7. + i as f32 * pw;
                            let on = i == current;
                            if on {
                                let pill = f.area(px + 1., 47., pw - 2., 38.);
                                let pr = (pill[3] - pill[1]) * 0.30;
                                canvas.tile(pill, pr, rgba_color(active_bg));
                                canvas.stroke(pill, pr, 1., rgba_color(active_border));
                            }
                            f.text(
                                label,
                                [px, 45., pw, 42.],
                                if is_banner { 10. } else { 11.5 },
                                if on { active_ink } else { [218, 224, 236, 210] },
                                center,
                            )?;
                        }
                    }
                }
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}
