use super::*;
use crate::workspace::{Config, info::Info};
use windows::Win32::Graphics::DirectWrite::*;
#[derive(Default)]
pub struct Board {
    window: Option<(Window, Host)>,
    last: Option<(POINT, String)>,
    next: Option<Instant>,
    request: HWND,
}

fn month(year: u16, month: u16) -> u16 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}
fn first(day: u16, weekday: u16) -> u16 {
    (weekday + 7 - (day - 1) % 7) % 7
}
impl Board {
    pub fn poll(&mut self, instance: HINSTANCE, c: Config, info: &Info, now: Instant) {
        if !(c.calendar || c.weather || c.task) {
            self.last = None;
            self.window = None;
            return;
        }
        if self.next.is_some_and(|t| t > now) {
            return;
        }
        self.next = Some(now + Duration::from_secs(1));
        if self.update(instance, c, info).is_err() {
            self.last = None;
            self.window = None;
        }
    }
    fn update(&mut self, instance: HINSTANCE, c: Config, info: &Info) -> Result<()> {
        let (work, screen, dpi) = crate::appearance_preview::display_info();
        let Some(host) = desktop_host(&mut self.request, screen) else {
            self.window = None;
            self.last = None;
            return Ok(());
        };
        if self
            .window
            .as_ref()
            .is_none_or(|(w, h)| *h != host || !unsafe { IsWindow(Some(w.0)) }.as_bool())
        {
            self.window = Some((
                Window::child_with_style(
                    instance,
                    host.parent,
                    w!("Pudding Desktop Info"),
                    WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW,
                )?,
                host,
            ));
            self.last = None;
        }
        let hwnd = self.window.as_ref().unwrap().0.0;
        let day = unsafe { GetLocalTime() };
        let task = if c.task { info.task.as_str() } else { "" };
        let weather = if c.weather { info.weather.as_str() } else { "" };
        let height = 24.
            + if c.calendar { 236. } else { 0. }
            + if c.task { 50. } else { 0. }
            + if c.weather { 52. } else { 0. };
        let scale = (dpi as f32)
            .min((work.right - work.left) as f32 / 328.)
            .min((work.bottom - work.top) as f32 / (height + 48.));
        let px = |v: f32| (v * scale).round() as i32;
        let (w, h) = (px(280.), px(height));
        let mut origin = POINT {
            x: work.right - w - px(24.),
            y: work.top + px(24.),
        };
        unsafe { ScreenToClient(host.parent, &mut origin).ok()? };
        let signature = (
            origin,
            format!(
                "{}-{}-{}-{w}-{h}-{task}-{weather}-{}",
                day.wYear, day.wMonth, day.wDay, c.calendar
            ),
        );
        if self.last.as_ref() == Some(&signature) {
            return Ok(());
        }
        let mut canvas = Drawing::new(w, h)?;
        canvas.begin(None, color(0, 0, 0, 0))?;
        canvas.tile(
            [0., 0., w as f32, h as f32],
            16. * scale,
            color(24, 25, 30, 184),
        );
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let font = |size: f32, center: bool| -> Result<IDWriteTextFormat> {
            unsafe {
                let fmt = factory.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    DWRITE_FONT_WEIGHT_MEDIUM,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * scale,
                    w!("zh-CN"),
                )?;
                fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                if center {
                    fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                }
                Ok(fmt)
            }
        };
        let (title, small, date) = (font(15., false)?, font(11., false)?, font(12., true)?);
        let white = color(245, 247, 250, 255);
        let muted = color(199, 207, 218, 240);
        let green = color(76, 225, 168, 255);
        let line = |text: &str, x: f32, y: f32, width: f32, fmt: &IDWriteTextFormat, ink| {
            canvas.formatted_text(
                &text.encode_utf16().collect::<Vec<_>>(),
                [x * scale, y * scale, (x + width) * scale, (y + 24.) * scale],
                ink,
                fmt,
            );
        };
        let mut y = 12.;
        if c.weather {
            line(weather, 18., y, 244., &title, white);
            line("天气数据来自 Open-Meteo", 18., y + 20., 244., &small, muted);
            y += 52.;
        }
        if c.task {
            line("待办", 18., y, 244., &small, green);
            line(task, 18., y + 19., 244., &title, white);
            y += 50.;
        }
        if c.calendar {
            line(
                &format!("{} 年 {} 月", day.wYear, day.wMonth),
                18.,
                y,
                244.,
                &title,
                white,
            );
            y += 32.;
            for (i, d) in ["日", "一", "二", "三", "四", "五", "六"]
                .iter()
                .enumerate()
            {
                line(d, 14. + 36. * i as f32, y, 36., &date, muted);
            }
            y += 27.;
            for n in 1..=month(day.wYear, day.wMonth) {
                let k = first(day.wDay, day.wDayOfWeek) + n - 1;
                let (x, t) = (14. + 36. * (k % 7) as f32, y + 28. * (k / 7) as f32);
                if n == day.wDay {
                    canvas.tile(
                        [
                            (x + 6.) * scale,
                            t * scale,
                            (x + 30.) * scale,
                            (t + 24.) * scale,
                        ],
                        12. * scale,
                        color(5, 150, 105, 246),
                    );
                }
                line(&n.to_string(), x, t, 36., &date, white);
            }
        }
        canvas.finish()?;
        canvas.show(hwnd, origin, None)?;
        unsafe {
            SetWindowPos(
                hwnd,
                Some(host.after),
                origin.x,
                origin.y,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
        }
        self.last = Some(signature);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calendar_handles_sundays_and_leap_centuries() {
        assert_eq!(month(2000, 2), 29);
        assert_eq!(month(2100, 2), 28);
        assert_eq!(first(12, 6), 2);
    }
}
