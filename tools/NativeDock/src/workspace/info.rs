use super::{Config, Module, monitor};
use crate::media_control::Track;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::Path,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Default, Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Details {
    pub task: String,
    pub started: u64,
    pub minutes: u32,
    pub city: String,
    pub output: String,
    pub work_start: String,
    pub work_end: String,
    pub pay_day: u8,
    pub deadline: String,
    pub event: String,
    pub sticker: String,
}
impl Details {
    pub fn load(root: &Path) -> Self {
        std::fs::read_to_string(root.join("desktop-info.json"))
            .ok()
            .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default()
    }
    pub fn line(&self, now: u64) -> String {
        if self.task.trim().is_empty() {
            return "请在组件中编辑待办".into();
        }
        let elapsed = now.saturating_sub(self.started);
        let t = if self.minutes > 0 {
            (self.minutes as u64 * 60).saturating_sub(elapsed)
        } else {
            elapsed
        };
        let time = if t == 0 && self.minutes > 0 {
            "已到时".into()
        } else {
            format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
        };
        format!("{time}  {}", self.task)
    }
}
pub fn daily(day: u16) -> &'static str {
    [
        "留一点时间给自己",
        "今天，先做最重要的事",
        "慢慢来，也在向前",
        "抬头看看窗外",
        "专注当下的一小步",
        "把好心情带回家",
        "去走走，吹吹风",
    ][day as usize % 7]
}
fn request(url: &str) -> Option<Value> {
    use std::os::windows::process::CommandExt;
    let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/curl.exe");
    let p = std::process::Command::new(exe)
        .creation_flags(0x08000000)
        .args([
            "--disable",
            "--silent",
            "--fail",
            "--max-time",
            "6",
            "--max-filesize",
            "1048576",
            "--proto",
            "=https",
            url,
        ])
        .output()
        .ok()?;
    if !p.status.success() {
        return None;
    }
    serde_json::from_slice(&p.stdout).ok()
}
fn weather(city: &str) -> Option<String> {
    let encoded: String = city
        .as_bytes()
        .iter()
        .take(128)
        .map(|b| format!("%{b:02X}"))
        .collect();
    let geo = request(&format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={encoded}&count=1&language=zh"
    ))?;
    let lat = geo["results"][0]["latitude"].as_f64()?;
    let lon = geo["results"][0]["longitude"].as_f64()?;
    let current = request(&format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,weather_code"
    ))?;
    let temp = current["current"]["temperature_2m"].as_f64()?;
    let condition = match current["current"]["weather_code"].as_u64()? {
        0 => "晴",
        1..=3 => "多云",
        45 | 48 => "雾",
        71..=77 | 85 | 86 => "雪",
        95.. => "雷雨",
        _ => "雨",
    };
    Some(format!("{city}   {temp:.0} °C   {condition}"))
}

fn lrc(text: &str) -> Vec<(u64, String)> {
    let mut lines = Vec::new();
    let mut offset = 0i64;
    for row in text.lines() {
        let mut rest = row.trim();
        let mut times = Vec::new();
        while let Some((tag, next)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            rest = next;
            let Some((minute, second)) = tag.split_once(':') else {
                continue;
            };
            if minute.eq_ignore_ascii_case("offset") {
                offset = second.trim().parse::<i32>().unwrap_or(0) as i64;
                continue;
            }
            if let (Ok(m), Ok(s)) = (minute.parse::<u16>(), second.parse::<f64>())
                && (0.0..60.).contains(&s)
            {
                times.push(m as i64 * 60000 + (s * 1000.).round() as i64);
            }
        }
        for t in times {
            lines.push((t, rest.trim().chars().take(180).collect::<String>()));
        }
    }
    lines.sort_by_key(|v| v.0);
    lines
        .into_iter()
        .map(|(t, s)| ((t - offset).max(0) as u64, s))
        .collect()
}
fn spawn<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx
}
#[derive(Default)]
pub struct Info {
    pub text: String,
    pub task: String,
    pub weather: String,
    pub load: monitor::Sample,
    pub gpu: String,
    pub details: Details,
    next: Option<Instant>,
    counters: monitor::Counters,
    gpu_job: Option<Receiver<Option<String>>>,
    gpu_due: Option<Instant>,
    city: String,
    forecast: Option<Receiver<Option<String>>>,
    due: Option<Instant>,
    song: u64,
    words: Vec<(u64, String)>,
    lyrics: Option<Receiver<Vec<(u64, String)>>>,
}
impl Info {
    pub fn tick(&mut self, root: &Path, c: Config, track: Option<&Track>, now: Instant) {
        use crate::desktop_clock::layout::Widget::*;
        let active = |kind| c.cards[kind as usize].enabled;
        let task = active(Task);
        let weather_on = active(Weather);
        let load = active(Monitor) || c.contains(Module::Load);
        let details = task || weather_on || active(Work) || active(Countdown) || active(Sticker);
        let timer = task || c.contains(Module::Text);
        if !timer && !details && !load {
            return;
        }
        if self.next.is_none_or(|t| t <= now) {
            self.next = Some(now + Duration::from_secs(1));
            if details || (timer && c.text == 1) {
                self.details = Details::load(root);
            }
            if load {
                self.load = self.counters.sample();
                if c.gpu
                    && c.contains(Module::Load)
                    && self.gpu_due.is_none_or(|t| t <= now)
                    && self.gpu_job.is_none()
                {
                    self.gpu_due = Some(now + Duration::from_secs(10));
                    self.gpu_job = Some(spawn(monitor::gpu));
                }
                if let Some(res) = self.gpu_job.as_ref().and_then(|r| r.try_recv().ok()) {
                    self.gpu = res.unwrap_or_else(|| "GPU —".into());
                    self.gpu_job = None;
                }
            } else {
                self.counters = Default::default();
            }
            self.task = self.details.line(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
            );
            if weather_on {
                if self.details.city != self.city {
                    self.city = self.details.city.clone();
                    self.forecast = None;
                    self.due = None;
                }
                if self.city.trim().is_empty() {
                    self.weather = "请在桌面组件中填写城市".into()
                } else if self.due.is_none_or(|t| t <= now) {
                    let city = self.city.clone();
                    self.weather = format!("{city}   正在读取天气");
                    self.due = Some(now + Duration::from_secs(1800));
                    self.forecast = Some(spawn(move || weather(&city)));
                }
                if let Some(result) = self.forecast.as_ref().and_then(|r| r.try_recv().ok()) {
                    self.weather =
                        result.unwrap_or_else(|| format!("{}   天气暂不可用", self.city));
                    self.forecast = None;
                }
            }
        }
        if c.contains(Module::Text) {
            self.text = match c.text {
                1 => self.task.clone(),
                2 => self.current_line(track),
                _ => {
                    let day = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }
                        .wDayOfWeek;
                    daily(day).into()
                }
            };
        }
    }
    fn current_line(&mut self, track: Option<&Track>) -> String {
        let Some(t) = track else {
            return "等待播放".into();
        };
        if self.song != t.id {
            self.song = t.id;
            self.words.clear();
            let id = t.id;
            self.lyrics = (id != 0).then(|| {
                spawn(move || {
                    request(&format!(
                        "https://music.163.com/api/song/lyric?id={id}&lv=1"
                    ))
                    .and_then(|v| v["lrc"]["lyric"].as_str().map(lrc))
                    .unwrap_or_default()
                })
            });
        }
        if let Some(words) = self.lyrics.as_ref().and_then(|r| r.try_recv().ok()) {
            self.words = words;
            self.lyrics = None;
        }
        self.words
            .partition_point(|v| v.0 <= t.elapsed_ms)
            .checked_sub(1)
            .map(|i| self.words[i].1.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| t.title.clone())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn elapsed_and_countdown_never_wrap() {
        let mut d = Details {
            started: 100,
            task: "读书".into(),
            ..Default::default()
        };
        assert_eq!(d.line(101), "00:00:01  读书");
        d.minutes = 1;
        assert_eq!(d.line(120), "00:00:40  读书");
        assert!(d.line(165).contains("已到时"));
    }
    #[test]
    fn lyric_tags_apply_offset_and_sort() {
        assert_eq!(
            lrc("[00:02][00:01.5]a\n[offset:200]"),
            vec![(1300, "a".into()), (1800, "a".into())]
        );
    }
}
