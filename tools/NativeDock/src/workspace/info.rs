use super::{Config, Module, monitor};
use crate::{desktop_clock::layout::Widget, media_control::Track};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::Path,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

mod feeds;
mod moment;
mod providers;
mod weather;
pub use moment::MomentEntry;
pub use weather::{City, Outlook, condition, search_cities};

pub fn updated_at() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:02}/{:02} {:02}:{:02}", t.wMonth, t.wDay, t.wHour, t.wMinute)
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct TodoItem {
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct SnippetItem {
    pub label: String,
    pub value: String,
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct HotItem {
    pub title: String,
    pub hot: String,
    pub url: String,
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct GithubData {
    pub username: String,
    pub total: u32,
    pub levels: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CopyItem {
    Quote,
    Note,
    Snippet(usize),
    Seconds,
    Milliseconds,
    Uuid,
    Password,
    Translation,
}

#[derive(Default, Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Details {
    pub task: String,
    pub started: u64,
    pub minutes: u32,
    pub paused_at: u64,
    pub player: String,
    pub coordinates: Option<[f64; 2]>,
    pub city: String,
    pub weather_auto: bool,
    pub output: String,
    pub work_start: String,
    pub work_end: String,
    pub pay_day: u8,
    pub deadline: String,
    pub event: String,
    pub anniversary: bool,
    pub sticker: String,
    pub sticker_style: String,
    pub sticker_overflow: String,
    pub calendar_hide_lunar: bool,
    pub bookmark_title: String,
    pub bookmark_url: String,
    pub bookmark_icon: String,
    pub bookmark_hide_title: bool,
    pub font: String,
    pub fonts: HashMap<String, String>,
    pub todo_title: String,
    pub todo_updated_at: String,
    #[serde(default = "Details::default_todos")]
    pub todos: Vec<TodoItem>,
    pub note: String,
    pub note_title: String,
    pub note_updated_at: String,
    pub hotboard_platform: String,
    pub github_user: String,
    pub moment_text: String,
    pub moment_location: String,
    pub moment_image: String,
    pub moment_author: String,
    pub moment_liked: bool,
    pub moment_timestamp: u64,
    pub moment_index: usize,
    pub moment_image_index: usize,
    pub moment_history: Vec<MomentEntry>,
    pub snippet_title: String,
    #[serde(default = "Details::default_snippets")]
    pub snippets: Vec<SnippetItem>,
    pub devtools_title: String,
    pub translate_direction: String,
    pub translate_source: String,
    pub translate_result: String,
}
impl Details {
    pub fn default_todos() -> Vec<TodoItem> {
        [
            ("拒绝焦虑保持心情", true),
            ("早睡早起少熬夜", true),
            ("坚持运动一小时", false),
            ("每天八杯水~", false),
        ]
        .map(|(text, done)| TodoItem { text: text.into(), done })
        .into()
    }
    pub fn default_snippets() -> Vec<SnippetItem> {
        [
            ("发票税号", "91350200MA3XXXXXX"),
            ("常用邮箱", "developer@example.com"),
            ("收货地址", "福建省厦门市思明区软件园二期"),
            ("Git提交", "git add -A && git commit -m \"update\" && git push"),
            ("常用电话", "13800138000"),
        ]
        .map(|(label, value)| SnippetItem { label: label.into(), value: value.into() })
        .into()
    }
    pub fn todo_list(&self) -> Vec<TodoItem> {
        self.todos.clone()
    }
    pub fn snippet_list(&self) -> Vec<SnippetItem> {
        self.snippets.clone()
    }
    pub fn try_save(&self, root: &Path) -> std::io::Result<()> {
        crate::appearance::Settings::save_json_at(root, "desktop-info.json", self)
    }
    pub fn widget_font(&self, kind: crate::desktop_clock::layout::Widget) -> Option<&str> {
        let key = format!("{kind:?}");
        if let Some(name) = self.fonts.get(&key).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            return Some(name);
        }
        let global = self.font.trim();
        if !global.is_empty() {
            Some(global)
        } else {
            None
        }
    }
    pub fn load(root: &Path) -> Self {
        Self::try_load(root).unwrap_or_else(|_| Self::initial())
    }
    fn initial() -> Self {
        Self {
            todos: Self::default_todos(),
            snippets: Self::default_snippets(),
            ..Default::default()
        }
    }
    pub fn try_load(root: &Path) -> std::io::Result<Self> {
        match std::fs::read_to_string(root.join("desktop-info.json")) {
            Ok(data) => Ok(serde_json::from_str(data.trim_start_matches('\u{feff}'))?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::initial()),
            Err(err) => Err(err),
        }
    }
    pub fn line(&self, now: u64) -> String {
        if self.task.trim().is_empty() {
            return "请在组件中编辑待办".into();
        }
        let paused = self.paused_at != 0;
        let elapsed = if paused { self.paused_at } else { now }.saturating_sub(self.started);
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
        let prefix = if paused { "已暂停 · " } else { "" };
        format!("{time}  {prefix}{}", self.task)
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
    pub launchers: crate::desktop_clock::launcher::Library,
    pub text: String,
    pub task: String,
    pub weather: String,
    pub outlook: std::sync::Arc<Outlook>,
    pub load: monitor::Sample,
    pub gpu: String,
    pub active_scene: u8,
    pub details: Details,
    details_modified: Option<SystemTime>,
    pub players: Vec<String>,
    pub selected_track: Option<Track>,
    coordinates: Option<[f64; 2]>,
    next: Option<Instant>,
    counters: monitor::Counters,
    gpu_job: Option<Receiver<Option<String>>>,
    gpu_due: Option<Instant>,
    city: String,
    weather_auto: bool,
    forecast: Option<Receiver<Option<(String, Outlook)>>>,
    due: Option<Instant>,
    pub quote: String,
    pub quote_source: String,
    quote_job: Option<Receiver<(String, String)>>,
    quote_due: Option<Instant>,
    song: u64,
    words: Vec<(u64, String)>,
    lyrics: Option<Receiver<Vec<(u64, String)>>>,
    pub hotboard: Vec<HotItem>,
    pub hotboard_platform: String,
    hotboard_job: Option<Receiver<Vec<HotItem>>>,
    hotboard_due: Option<Instant>,
    hotboard_cache: HashMap<String, (Instant, Vec<HotItem>)>,
    pub github: GithubData,
    github_job: Option<Receiver<Option<GithubData>>>,
    github_due: Option<Instant>,
    pub translate_result: String,
    pub translate_error: String,
    pub translating: bool,
    translate_source: String,
    translate_direction: String,
    translate_job: Option<Receiver<Option<String>>>,
    pub unix_now: u64,
    pub unix_ms: u64,
    pub toast: Option<(CopyItem, Instant)>,
}

impl Info {
    fn sync_details(&mut self, root: &Path) {
        // The gallery needs saved content even before the first widget is enabled.
        let modified = match std::fs::metadata(root.join("desktop-info.json")) {
            Ok(meta) => meta.modified().ok(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(UNIX_EPOCH),
            Err(_) => return,
        };
        if modified.is_some() && modified == self.details_modified {
            return;
        }
        let next = Details::load(root);
        if next.player != self.details.player {
            self.selected_track = None;
        }
        self.details = next;
        self.details_modified = modified;
    }

    pub fn tick(&mut self, root: &Path, c: Config, track: Option<&Track>, now: Instant) {
        use crate::desktop_clock::layout::Widget::*;
        let active = |kind| c.cards[kind as usize].enabled;
        if self.toast.is_some_and(|(_, until)| until <= now) {
            self.toast = None;
        }
        self.poll_translation(root);
        if self.next.is_none_or(|t| t <= now) {
            self.next = Some(now + Duration::from_secs(1));
            let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            self.unix_now = elapsed.as_secs();
            self.unix_ms = elapsed.as_millis() as u64;
            self.sync_details(root);
            let load = active(Monitor) || c.contains(Module::Load);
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
            self.task = self.details.line(self.unix_now);
            self.poll_weather(now, active(Weather));
            self.poll_quote(now, active(Quote));
            self.poll_hotboard(now, active(Hotboard));
            self.poll_github(now, active(Github));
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
    fn old_settings_use_samples_only_for_missing_lists() {
        let old: Details = serde_json::from_str(r#"{"city":"成都","sticker":"圆满"}"#).unwrap();
        assert_eq!(old.city, "成都");
        assert_eq!(old.sticker, "圆满");
        assert!(!old.weather_auto);
        assert!(!old.todo_list().is_empty());
        assert!(!old.snippet_list().is_empty());
        let cleared: Details = serde_json::from_str(r#"{"todos":[],"snippets":[]}"#).unwrap();
        assert!(cleared.todo_list().is_empty());
        assert!(cleared.snippet_list().is_empty());
    }

    #[test]
    fn gallery_loads_saved_details_without_enabling_network_feeds() {
        let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap().to_u128();
        let root = std::env::temp_dir().join(format!("pudding-gallery-{id}"));
        let d = Details {
            city: "北京".into(),
            translate_source: "存档".into(),
            translate_result: "archive".into(),
            bookmark_url: "https://example.com".into(),
            fonts: HashMap::from([("Clock".into(), "Arial".into())]),
            ..Default::default()
        };
        d.try_save(&root).unwrap();
        let mut info = Info::default();
        let mut config = Config::default();
        for slot in &mut config.slots {
            slot.enabled = false;
        }
        for card in &mut config.cards {
            card.enabled = false;
        }
        info.tick(&root, config, None, Instant::now());
        assert_eq!(info.details, d);
        assert_eq!(info.details.widget_font(Widget::Clock), Some("Arial"));
        assert_eq!(info.translated_text(), "archive");
        assert!(info.translate_job.is_none());
        assert!(info.github_job.is_none());
        assert!(info.hotboard_job.is_none());
        assert!(info.quote_job.is_none());
        assert!(info.forecast.is_none());
        std::fs::remove_file(root.join("desktop-info.json")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn translation_response_cannot_overwrite_other_text_or_direction() {
        let mut info = Info::default();
        info.details.translate_source = "测试".into();
        info.details.translate_direction = "zh2en".into();
        info.details.translate_result = "test".into();
        info.translate_source = "测试".into();
        info.translate_result = "unrelated preview".into();
        assert!(info.translation_matches(" 测试 ", "auto"));
        assert!(!info.translation_matches("测试", "zh2en"));
        assert_eq!(info.translated_text(), "test");
        info.translate_direction = "zh2en".into();
        info.translate_source = "另一个词".into();
        assert_eq!(info.translated_text(), "test");
        info.translate("", "auto");
        assert!(!info.translating);
        assert!(info.translate_result.is_empty());
    }

    #[test]
    fn switching_feeds_does_not_show_the_previous_result() {
        let now = Instant::now();
        let mut info = Info::default();
        let item = HotItem { title: "新闻".into(), ..Default::default() };
        info.hotboard_cache.insert("weibo".into(), (now + Duration::from_secs(30), vec![item.clone()]));
        info.poll_hotboard(now, false);
        assert_eq!(info.hotboard, vec![item]);
        info.details.hotboard_platform = "zhihu".into();
        info.poll_hotboard(now, false);
        assert!(info.hotboard.is_empty());
        info.details.hotboard_platform = "weibo".into();
        info.poll_hotboard(now + Duration::from_secs(60), false);
        assert!(info.hotboard.is_empty());
    }

    #[test]
    fn forecast_uses_local_time_across_midnight_and_skips_missing_points() {
        let forecast = Outlook::read(&serde_json::json!({
            "current":{"time":"2026-12-16T23:15"},
            "hourly":{"time":["2026-12-16T23:00","2026-12-17T00:00","2026-12-17T01:00"],
                "temperature_2m":[2.7,-1.6,null],"weather_code":[0,3,1]},
            "daily":{"time":["2026-12-16","2026-12-17"],"temperature_2m_min":[-2,0],
                "temperature_2m_max":[4.7,3],"weather_code":[1]}
        }));
        assert_eq!(forecast.hours, vec![("00:00".into(), -2, 3)]);
        assert_eq!(forecast.days.len(), 1);
        assert_eq!(forecast.days[0].1, -2);
        assert_eq!(forecast.days[0].2, 5);
    }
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
        d.paused_at = 120;
        assert_eq!(d.line(165), "00:00:40  已暂停 · 读书");
        assert_eq!(d.line(165), d.line(86400));
        d.minutes = 0;
        assert_eq!(d.line(86400), "00:00:20  已暂停 · 读书");
    }
    #[test]
    fn city_search_accepts_both_chinese_forms() {
        use super::weather::alternate_city;
        assert_eq!(alternate_city("厦门").as_deref(), Some("厦门市"));
        assert_eq!(alternate_city("北京市").as_deref(), Some("北京"));
        assert_eq!(alternate_city("Beijing"), None);
    }
    #[test]
    fn lyric_tags_apply_offset_and_sort() {
        assert_eq!(
            lrc("[00:02][00:01.5]a\n[offset:200]"),
            vec![(1300, "a".into()), (1800, "a".into())]
        );
    }
}
