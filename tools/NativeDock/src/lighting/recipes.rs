use super::{Client, Result, Snapshot, directory, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::System::Com::CoCreateGuid;

const BAD: &str = "请检查预设名称、颜色、亮度和周期。";

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Recipe {
    pub id: String,
    pub name: String,
    pub effect: u8,
    pub white: bool,
    pub temperature: u32,
    pub colors: Vec<String>,
    pub brightness: u32,
    pub minimum_brightness: u32,
    pub period_seconds: f64,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            effect: 0,
            white: false,
            temperature: 2700,
            colors: vec!["#FFB566".into()],
            brightness: 40,
            minimum_brightness: 10,
            period_seconds: 16.,
        }
    }
}

impl Recipe {
    pub fn supported_by(&self, snapshot: &Snapshot) -> bool {
        let look = if self.white {
            "color-temperature"
        } else {
            "color"
        };
        snapshot.writable(look).is_some() && snapshot.writable("brightness").is_some()
    }

    pub fn normalize(mut self) -> Result<Self> {
        self.name = self.name.trim().to_string();
        let valid = (1..=24).contains(&self.name.chars().count())
            && self.effect < 6
            && (1..=100).contains(&self.brightness)
            && (self.effect != 1 || (1..=self.brightness).contains(&self.minimum_brightness))
            && (self.effect == 0 || (6. ..=600.).contains(&self.period_seconds))
            && (!self.white || self.effect < 2 && (1000..=20000).contains(&self.temperature));
        if !valid {
            return Err(BAD);
        }
        if self.white {
            self.colors = vec!["#FFFFFF".into()];
        }
        if !(if matches!(self.effect, 2 | 3) { 2 } else { 1 }..=8).contains(&self.colors.len()) {
            return Err(BAD);
        }
        for color in &mut self.colors {
            *color = format!("#{:06X}", rgb(color).ok_or(BAD)?);
        }
        self.minimum_brightness = self.minimum_brightness.clamp(1, self.brightness);
        if self.effect == 0 {
            self.period_seconds = 16.;
        }
        if !self.white {
            self.temperature = 2700;
        }
        Ok(self)
    }

    pub fn summary(&self) -> String {
        let look = match self.effect {
            1 => format!("呼吸 · {:.0}秒", self.period_seconds),
            2 => format!("渐变 · {:.0}秒", self.period_seconds),
            3 => format!("循环 · {:.0}秒", self.period_seconds),
            4 => "烛火 · 摇曳".into(),
            5 => "雷雨 · 脉冲".into(),
            _ if self.white => format!("{}K", self.temperature),
            _ => self.colors.first().cloned().unwrap_or_default(),
        };
        format!("{look} · {}%", self.brightness)
    }

    fn frame(
        &self,
        snapshot: &Snapshot,
        time: f64,
        power: bool,
    ) -> Result<Vec<(&'static str, Value)>> {
        let mut frame = Vec::with_capacity(3);
        let periodic = (time / self.period_seconds).rem_euclid(1.);
        let oscillation = (1. - (periodic * std::f64::consts::TAU).cos()) * 0.5;
        let mut brightness = f64::from(self.brightness);
        if self.effect == 1 {
            brightness = f64::from(self.minimum_brightness)
                + f64::from(self.brightness - self.minimum_brightness) * oscillation;
        } else if self.effect == 4 {
            // Organic warm candle flicker combining incommensurate sine waves.
            let flicker = (time * 3.7).sin() * 0.45
                + (time * 6.3 + 1.1).sin() * 0.35
                + (time * 11.1 + 2.4).sin() * 0.20;
            let factor = (0.78 + flicker * 0.22).clamp(0.45, 1.0);
            brightness = (f64::from(self.brightness) * factor).max(5.);
        } else if self.effect == 5 {
            // Deep storm blue with brief lightning flashes every period.
            let flash = periodic > 0.86 && periodic < 0.90 || periodic > 0.92 && periodic < 0.945;
            brightness = if flash {
                (f64::from(self.brightness) * 2.4).clamp(75., 100.)
            } else {
                f64::from(self.minimum_brightness.max(8))
            };
        }
        if power && snapshot.writable("on").is_some() {
            frame.push(("on", json!(true)));
        }
        let (name, value) = if self.white {
            ("color-temperature", f64::from(self.temperature))
        } else if self.effect == 4 {
            let count = self.colors.len();
            let a = rgb(&self.colors[0]).ok_or(BAD)?;
            let b = rgb(&self.colors[1 % count]).ok_or(BAD)?;
            let blend = ((time * 2.9).sin() * 0.5 + 0.5).clamp(0., 1.);
            let lerp = |shift: u32| {
                let a = f64::from((a >> shift) & 255);
                let b = f64::from((b >> shift) & 255);
                ((a + (b - a) * blend).round() as u32) << shift
            };
            ("color", f64::from((lerp(16) | lerp(8) | lerp(0)).max(1)))
        } else if self.effect == 5 {
            let flash = periodic > 0.86 && periodic < 0.90 || periodic > 0.92 && periodic < 0.945;
            let hex = if flash {
                0xE6F2FF
            } else {
                rgb(&self.colors[0]).unwrap_or(0x1E3A8A)
            };
            ("color", f64::from(hex))
        } else {
            let count = self.colors.len();
            let position = match self.effect {
                2 => oscillation * (count - 1) as f64,
                3 => periodic * count as f64,
                _ => 0.,
            };
            let index = position.floor() as usize % count;
            let mut blend = position.fract();
            if self.effect == 3 {
                blend = blend * blend * (3. - 2. * blend);
            }
            let a = rgb(&self.colors[index]).ok_or(BAD)?;
            let b = rgb(&self.colors[(index + 1) % count]).ok_or(BAD)?;
            let lerp = |shift: u32| {
                let a = f64::from((a >> shift) & 255);
                let b = f64::from((b >> shift) & 255);
                ((a + (b - a) * blend).round() as u32) << shift
            };
            ("color", f64::from((lerp(16) | lerp(8) | lerp(0)).max(1)))
        };
        for (name, number) in [(name, value), ("brightness", brightness)] {
            let p = snapshot.writable(name).ok_or("此灯具不支持该预设。")?;
            let low = f64::from(p.minimum);
            let step = f64::from(p.step.max(1));
            let value =
                (low + ((number - low) / step).round() * step).clamp(low, f64::from(p.maximum));
            frame.push((name, json!(value as u32)));
        }
        Ok(frame)
    }
}

fn rgb(text: &str) -> Option<u32> {
    let text = text.trim().trim_start_matches('#');
    if text.len() != 6 {
        return None;
    }
    u32::from_str_radix(text, 16).ok()
}

pub struct Store {
    entries: Vec<Recipe>,
    removed: Option<Recipe>,
}

const DEFAULTS: [(&str, &str, bool, u32, u32, u8, &str, u32, u32); 16] = [
    ("reading", "专注阅读", true, 4000, 70, 0, "", 10, 16),
    ("evening", "晚间暖光", true, 2700, 25, 0, "", 10, 16),
    ("night", "柔和夜灯", true, 2200, 5, 0, "", 1, 16),
    ("peach", "蜜桃日落", false, 2700, 40, 0, "#FF9E70", 10, 16),
    ("blue", "雾蓝时刻", false, 2700, 30, 0, "#7BA5FF", 10, 16),
    ("mint", "薄荷森林", false, 2700, 35, 0, "#9CE4BB", 10, 16),
    ("breathe", "暖光呼吸", true, 2700, 40, 1, "", 10, 12),
    (
        "gradient",
        "晚霞渐变",
        false,
        2700,
        40,
        2,
        "#FFAC76,#B196EE",
        10,
        20,
    ),
    (
        "cycle",
        "极光流转",
        false,
        2700,
        35,
        3,
        "#9CE4BB,#7BA5FF,#B196EE",
        10,
        30,
    ),
    (
        "candle",
        "壁炉烛火",
        false,
        2700,
        38,
        4,
        "#FF7B29,#FFD080",
        12,
        12,
    ),
    (
        "ocean",
        "海浪潮汐",
        false,
        2700,
        42,
        2,
        "#1D4ED8,#38BDF8,#0EA5E9",
        15,
        24,
    ),
    (
        "cyber",
        "赛博霓虹",
        false,
        2700,
        55,
        3,
        "#00F5D4,#FF2E93,#7B61FF",
        20,
        12,
    ),
    (
        "sakura",
        "樱花微风",
        false,
        2700,
        45,
        2,
        "#FFB7D5,#FFD6A5,#FFF1E6",
        18,
        18,
    ),
    (
        "storm",
        "雷雨闪电",
        false,
        2700,
        40,
        5,
        "#1E3A8A",
        12,
        14,
    ),
    (
        "party",
        "派对律动",
        false,
        2700,
        65,
        3,
        "#FF4D6D,#FFBE0B,#00F5D4,#3A86FF,#9B5DE5",
        25,
        8,
    ),
    (
        "sunrise",
        "日出唤醒",
        false,
        2700,
        60,
        2,
        "#FF5E3A,#FF9E44,#FFD27D,#FFF4D6",
        10,
        45,
    ),
];

impl Store {
    pub fn load() -> Self {
        let defaults = DEFAULTS.into_iter().map(
            |(
                id,
                name,
                white,
                temperature,
                brightness,
                effect,
                colors,
                minimum_brightness,
                period,
            )| Recipe {
                id: id.into(),
                name: name.into(),
                white,
                temperature,
                brightness,
                effect,
                colors: colors.split(',').map(str::to_string).collect(),
                minimum_brightness,
                period_seconds: f64::from(period),
            },
        );
        let saved = directory()
            .and_then(|dir| {
                ["recipes.json", "recipes.json.bak"]
                    .into_iter()
                    .find_map(|name| {
                        let data = fs::read(dir.join(name)).ok()?;
                        let entries: Vec<Recipe> = serde_json::from_slice(&data).ok()?;
                        entries
                            .into_iter()
                            .map(Recipe::normalize)
                            .collect::<Result<Vec<_>>>()
                            .ok()
                    })
            })
            .unwrap_or_default();
        Self {
            entries: defaults.chain(saved).collect(),
            removed: None,
        }
    }

    pub fn entries(&self) -> &[Recipe] {
        &self.entries
    }
    pub fn custom(index: usize) -> bool {
        index >= DEFAULTS.len()
    }
    pub fn can_undo(&self) -> bool {
        self.removed.is_some()
    }

    pub fn save(&mut self, mut recipe: Recipe, index: Option<usize>) -> Result<()> {
        recipe = recipe.normalize()?;
        let mut next = self.entries.clone();
        if let Some(row) = index
            .filter(|index| Self::custom(*index))
            .and_then(|index| next.get_mut(index))
        {
            recipe.id.clone_from(&row.id);
            *row = recipe;
        } else {
            recipe.id = format!(
                "custom-{}",
                format!(
                    "{:?}",
                    unsafe { CoCreateGuid() }.map_err(|_| "无法新建预设。")?
                )
                .replace('-', "")
                .to_ascii_lowercase()
            );
            next.push(recipe);
        }
        persist(&next)?;
        self.entries = next;
        Ok(())
    }

    pub fn remove(&mut self, index: usize) -> Result<()> {
        if !Self::custom(index) || index >= self.entries.len() {
            return Ok(());
        }
        let mut next = self.entries.clone();
        let recipe = next.remove(index);
        persist(&next)?;
        self.entries = next;
        self.removed = Some(recipe);
        Ok(())
    }

    pub fn undo(&mut self) -> Result<()> {
        let Some(recipe) = &self.removed else {
            return Ok(());
        };
        let mut next = self.entries.clone();
        next.push(recipe.clone());
        persist(&next)?;
        self.entries = next;
        self.removed = None;
        Ok(())
    }
}

fn persist(entries: &[Recipe]) -> Result<()> {
    let error = "无法保存灯光预设。";
    let directory = directory().ok_or(error)?;
    let file = directory.join("recipes.json");
    let data = serde_json::to_vec_pretty(&entries[DEFAULTS.len()..]).map_err(|_| error)?;
    if let Ok(previous) = fs::read(&file) {
        write_atomic(&directory.join("recipes.json.bak"), &previous).map_err(|_| error)?;
    }
    write_atomic(Path::new(&file), &data).map_err(|_| error)
}

struct Program {
    label: String,
    stopped: Arc<AtomicBool>,
}

static PROGRAMS: Mutex<BTreeMap<String, Program>> = Mutex::new(BTreeMap::new());

pub fn active(device: &str) -> Option<String> {
    PROGRAMS
        .lock()
        .ok()?
        .get(device)
        .map(|program| program.label.clone())
}

pub fn stop(device: &str) {
    if let Some(previous) = PROGRAMS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(device)
    {
        previous.stopped.store(true, Ordering::Release);
    }
}

pub fn stop_all() {
    let mut programs = PROGRAMS.lock().unwrap_or_else(|e| e.into_inner());
    for previous in programs.values() {
        previous.stopped.store(true, Ordering::Release);
    }
    programs.clear();
}

pub fn start(
    recipe: Recipe,
    snapshot: Snapshot,
    client: Arc<Mutex<Client>>,
) -> Result<Option<Snapshot>> {
    let recipe = recipe.normalize()?;
    let frame = recipe.frame(&snapshot, 0., true)?;
    if recipe.effect == 0 {
        let mut client = client.lock().unwrap_or_else(|error| error.into_inner());
        stop(&snapshot.device.id);
        client.send_batch(&snapshot, &frame)?;
        return client.readback(snapshot, &frame).map(Some);
    }
    let stopped = Arc::new(AtomicBool::new(false));
    {
        let mut programs = PROGRAMS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(previous) = programs.insert(
            snapshot.device.id.clone(),
            Program {
                label: recipe.name.clone(),
                stopped: stopped.clone(),
            },
        ) {
            previous.stopped.store(true, Ordering::Release);
        }
    }
    thread::spawn(move || {
        let clock = Instant::now();
        let mut first = true;
        let mut last = Vec::new();
        let mut local = false;
        while !stopped.load(Ordering::Acquire) {
            let frame_at = Instant::now();
            let Ok(frame) = recipe.frame(&snapshot, clock.elapsed().as_secs_f64(), first) else {
                break;
            };
            if last != frame {
                let mut client = client.lock().unwrap_or_else(|error| error.into_inner());
                if stopped.load(Ordering::Acquire) {
                    break;
                }
                let Ok(sent_local) = client.send_batch(&snapshot, &frame) else {
                    break;
                };
                local = sent_local;
                last = frame;
            }
            first = false;
            let interval = Duration::from_millis(if local { 160 } else { 1000 });
            thread::sleep(
                interval
                    .saturating_sub(frame_at.elapsed())
                    .max(Duration::from_millis(10)),
            );
        }
        if let Ok(mut programs) = PROGRAMS.lock()
            && programs
                .get(&snapshot.device.id)
                .is_some_and(|program| Arc::ptr_eq(&program.stopped, &stopped))
        {
            programs.remove(&snapshot.device.id);
        }
    });
    Ok(None)
}
