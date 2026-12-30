use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs,
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::SYSTEMTIME,
    System::{Com::CoCreateGuid, SystemInformation::GetLocalTime},
};

pub const DEFAULT_DATE_FORMAT: &str = "M月d日 周W";
pub const DATE_FORMAT_PRESETS: [&str; 6] = [
    "M月d日 周W",
    "YYYY/MM/DD",
    "YYYY-MM-DD",
    "MM/DD 周W",
    "M.d 周W",
    "MM-DD EEE",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateFormat {
    buf: [u8; 48],
    len: u8,
}

impl Default for DateFormat {
    fn default() -> Self {
        Self {
            buf: [0; 48],
            len: 0,
        }
    }
}

impl DateFormat {
    pub fn from_str_trunc(value: &str) -> Self {
        let trimmed = value.trim();
        let mut end = trimmed.len().min(48);
        while end > 0 && !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        let mut buf = [0u8; 48];
        buf[..end].copy_from_slice(&trimmed.as_bytes()[..end]);
        Self {
            buf,
            len: end as u8,
        }
    }

    pub fn as_str(&self) -> &str {
        let raw = std::str::from_utf8(&self.buf[..usize::from(self.len)]).unwrap_or("");
        if raw.trim().is_empty() {
            DEFAULT_DATE_FORMAT
        } else {
            raw
        }
    }
}

impl Serialize for DateFormat {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let raw = std::str::from_utf8(&self.buf[..usize::from(self.len)]).unwrap_or("");
        serializer.serialize_str(raw)
    }
}

impl<'de> Deserialize<'de> for DateFormat {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self::from_str_trunc(&s))
    }
}

pub fn format_dock_date(pattern: &str, time: SYSTEMTIME) -> String {
    let pattern = pattern.trim();
    let pattern = if pattern.is_empty() {
        DEFAULT_DATE_FORMAT
    } else {
        pattern
    };
    const CN_WEEK: [&str; 7] = ["日", "一", "二", "三", "四", "五", "六"];
    const EN_WEEK: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let dow = (time.wDayOfWeek as usize).min(6);
    let mut out = String::with_capacity(pattern.len() + 12);
    let mut rest = pattern;
    while !rest.is_empty() {
        if rest.starts_with("YYYY") || rest.starts_with("yyyy") {
            out.push_str(&format!("{:04}", time.wYear));
            rest = &rest[4..];
        } else if rest.starts_with("YY") || rest.starts_with("yy") {
            out.push_str(&format!("{:02}", time.wYear % 100));
            rest = &rest[2..];
        } else if rest.starts_with("WWWW") || rest.starts_with("dddd") {
            out.push_str("星期");
            out.push_str(CN_WEEK[dow]);
            rest = &rest[4..];
        } else if rest.starts_with("WWW") || rest.starts_with("ddd") {
            out.push('周');
            out.push_str(CN_WEEK[dow]);
            rest = &rest[3..];
        } else if rest.starts_with("EEE") {
            out.push_str(EN_WEEK[dow]);
            rest = &rest[3..];
        } else if rest.starts_with("MM") {
            out.push_str(&format!("{:02}", time.wMonth));
            rest = &rest[2..];
        } else if rest.starts_with('M') {
            out.push_str(&time.wMonth.to_string());
            rest = &rest[1..];
        } else if rest.starts_with("DD") || rest.starts_with("dd") {
            out.push_str(&format!("{:02}", time.wDay));
            rest = &rest[2..];
        } else if rest.starts_with('D') || rest.starts_with('d') {
            out.push_str(&time.wDay.to_string());
            rest = &rest[1..];
        } else if rest.starts_with('W') {
            out.push_str(CN_WEEK[dow]);
            rest = &rest[1..];
        } else if let Some(ch) = rest.chars().next() {
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    out
}

pub const BASE_ICON_SIZE: f64 = 32.;
const MAX_DOCK_SCALE: f64 = 1.5;
const MAX_HOVER_SCALE: f64 = 1.75;

pub fn max_icon_pixels(monitor_scale: f64) -> u32 {
    (BASE_ICON_SIZE * MAX_DOCK_SCALE * MAX_HOVER_SCALE * monitor_scale).ceil() as u32
}
pub const DOCK_LOWER_PADDING: f64 = 2.;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Appearance {
    pub height: f64,
    pub corner_radius: f64,
    pub horizontal_padding: f64,
    pub background: String,
    #[serde(flatten)]
    pub controls: Controls,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            height: 58.,
            corner_radius: 16.,
            horizontal_padding: 18.,
            background: "#C41A1C20".into(),
            controls: Controls {
                dock_scale: 1.,
                hover_scale: 1.1,
                bottom_gap: 10.,
            },
        }
    }
}

impl Appearance {
    pub fn height(&self) -> f64 {
        self.height + DOCK_LOWER_PADDING
    }

    pub fn tint(&self, light: bool) -> [u8; 4] {
        if light {
            return [236, 249, 242, 12];
        }
        let [r, g, b, _] = self.color().unwrap_or([10, 14, 20, 196]);
        [r.min(12), g.min(16), b.min(18), 54]
    }

    pub fn fallback(&self, light: bool) -> [u8; 4] {
        if light {
            [244, 246, 250, 200]
        } else {
            self.color().unwrap_or([20, 24, 30, 196])
        }
    }

    pub fn status_tint(&self) -> [u8; 4] {
        crate::popup::DARK_SURFACE_TINT
    }

    fn color(&self) -> Option<[u8; 4]> {
        let hex = self.background.strip_prefix('#')?;
        let value = u32::from_str_radix(hex, 16).ok()?;
        let [a, r, g, b] = value.to_be_bytes();
        match hex.len() {
            6 => Some([r, g, b, 255]),
            8 => Some([r, g, b, a]),
            _ => None,
        }
    }

    fn valid(&self) -> bool {
        (40. ..=90.).contains(&self.height)
            && (0. ..=self.height / 2.).contains(&self.corner_radius)
            && (0. ..=80.).contains(&self.horizontal_padding)
            && self.color().is_some()
            && self.controls.valid()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(from = "StoredControls",rename_all="camelCase")]
pub struct Controls {
    pub dock_scale: f64,
    pub hover_scale: f64,
    pub bottom_gap: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredControls {
    dock_scale: Option<f64>,
    icon_size: Option<f64>,
    hover_scale: f64,
    bottom_gap: f64,
}

impl From<StoredControls> for Controls {
    fn from(saved: StoredControls) -> Self {
        Self {
            dock_scale: saved.dock_scale.unwrap_or_else(|| saved.icon_size.unwrap_or(BASE_ICON_SIZE) / BASE_ICON_SIZE),
            hover_scale: saved.hover_scale,
            bottom_gap: saved.bottom_gap,
        }
    }
}

impl Controls {
    pub fn set_size_percent(&mut self, percent: f64) {
        self.dock_scale = percent.round().clamp(50., 150.) / 100.;
    }

    pub(crate) fn valid(self) -> bool {
        (0.5 ..=MAX_DOCK_SCALE).contains(&self.dock_scale)
            && (1. ..=MAX_HOVER_SCALE).contains(&self.hover_scale)
            && (0. ..=48.).contains(&self.bottom_gap)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Season {
    #[default]
    Auto,
    Spring,
    Summer,
    Autumn,
    Winter,
    #[serde(other)]
    Off,
}

impl Season {
    pub fn effective(self) -> Self {
        if self == Self::Auto {
            Self::for_month(unsafe { GetLocalTime() }.wMonth)
        } else {
            self
        }
    }

    fn for_month(month: u16) -> Self {
        match month {
            3..=5 => Self::Spring,
            6..=8 => Self::Summer,
            9..=11 => Self::Autumn,
            _ => Self::Winter,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Preferences {
    pub workspace: crate::workspace::Config,
    pub desktop_clock: crate::desktop_clock::ClockConfig,
    #[serde(alias = "dockEnabled")]
    pub dock_enabled: bool,
    #[serde(alias = "lightingEnabled")]
    pub lighting_enabled: bool,
    #[serde(alias = "showWallpaperEngine")]
    pub show_wallpaper_engine: bool,
    #[serde(alias = "showNotificationBell")]
    pub show_notification_bell: bool,
    #[serde(alias = "showRecycleBin")]
    pub show_recycle_bin: bool,
    #[serde(alias = "showMusicPlayer")]
    pub show_music_player: bool,
    #[serde(alias = "plainSurface")]
    pub plain_surface: bool,
    #[serde(alias = "theme")]
    pub theme: u8,
    #[serde(alias = "dockSeason")]
    dock_season: Option<Season>,
    #[serde(rename = "ChristmasDecorations", alias = "christmasDecorations")]
    legacy_snowfall: Option<bool>,
    #[serde(alias = "hideWindowsTaskbar")]
    pub hide_windows_taskbar: bool,
    #[serde(alias = "autoHideDock")]
    pub auto_hide_dock: bool,
    #[serde(alias = "smartHideDock")]
    pub smart_hide_dock: bool,
    #[serde(alias = "followCursorMonitor")]
    pub follow_cursor_monitor: bool,
    #[serde(alias = "quickControls")]
    pub quick_controls: u32,
    #[serde(alias = "waveStyle")]
    pub wave_style: u8,
    #[serde(alias = "waveColorFromCover")]
    pub wave_color_from_cover: bool,
    #[serde(alias = "dockDateFormat")]
    pub dock_date_format: DateFormat,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            workspace: Default::default(),
            desktop_clock: crate::desktop_clock::ClockConfig::default(),
            dock_enabled: true,
            lighting_enabled: false,
            show_wallpaper_engine: true,
            show_notification_bell: true,
            show_recycle_bin: true,
            show_music_player: true,
            plain_surface: false,
            theme: 0,
            dock_season: None,
            legacy_snowfall: None,
            hide_windows_taskbar: false,
            auto_hide_dock: false,
            smart_hide_dock: false,
            follow_cursor_monitor: false,
            quick_controls: 203,
            wave_style: 0,
            wave_color_from_cover: false,
            dock_date_format: DateFormat::default(),
        }
    }
}

impl Preferences {
    pub fn dock_season(&self) -> Season {
        self.dock_season
            .unwrap_or(if self.legacy_snowfall == Some(false) {
                Season::Off
            } else {
                Season::Auto
            })
    }

    pub fn dock_date_format(&self) -> &str {
        self.dock_date_format.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct App {
    pub id: String,
    pub name: String,
    pub launch_item: String,
    pub image_path: Option<String>,
    #[serde(default)]
    pub background: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_tray: bool,
}

impl App {
    pub fn new(id: &str, name: &str, launch_item: &str) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            launch_item: launch_item.into(),
            image_path: None,
            background: false,
            in_tray: false,
        }
    }
}

fn unique_pins(pins: impl IntoIterator<Item = App>) -> Vec<App> {
    let mut result: Vec<App> = Vec::new();
    for app in pins {
        if app.id.trim().is_empty() || app.name.trim().is_empty() || app.launch_item.trim().is_empty() {
            continue;
        }
        if let Some(index) = result.iter().position(|other| crate::shell::resident::same_pin(other, &app)) {
            // A normal pin keeps its launcher and original position in the fixed section.
            if crate::shell::identity::is_resident(&app) || !crate::shell::identity::is_resident(&result[index]) {
                continue;
            }
            result.remove(index);
        }
        result.push(app);
    }
    result
}

pub struct Settings {
    pub welcome:bool,
    pub(crate) root: PathBuf,
    style: PathBuf,
    defaults: Appearance,
    saved: Option<Controls>,
    pub pending_controls: Option<Controls>,
    pub appearance: Appearance,
    pub preferences: Preferences,
    pub pins: Vec<App>,
}

impl Settings {
    pub fn start_layout_snapshot(&self) -> PathBuf {
        self.root.join("windows-start-layout.json")
    }

    pub fn default_controls(&self) -> Controls {
        self.defaults.controls
    }

    pub fn new(root: PathBuf, style: PathBuf) -> Self {
        let defaults = parse(include_str!("../../../dock-style.json")).unwrap_or_default();
        let mut settings = Self {
            welcome: !root.join("preferences.json").exists() && !root.join("pins.json").exists() && !root.join("dock-settings.json").exists(),
            root,
            style,
            appearance: defaults,
            defaults: Appearance::default(),
            saved: None,
            pending_controls: None,
            preferences: Preferences::default(),
            pins: vec![
                App::new(
                    "Microsoft.Windows.Explorer",
                    "文件资源管理器",
                    "explorer.exe",
                ),
                App::new("MSEdge", "Microsoft Edge", "shell:AppsFolder\\MSEdge"),
                App::new(
                    "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
                    "记事本",
                    "notepad.exe",
                ),
                App::new(
                    "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
                    "计算器",
                    "calc.exe",
                ),
            ],
        };
        settings.defaults = settings.appearance.clone();
        settings.refresh();
        settings
    }

    pub fn refresh(&mut self) -> bool {
        if let Some(next) = read::<Appearance>(&self.style).filter(Appearance::valid) {
            self.defaults = next;
        }
        let mut appearance = self.defaults.clone();
        let path = self.root.join("dock-settings.json");
        match fs::read_to_string(path) {
            Ok(contents) => {
                if let Some(controls) = parse::<Controls>(&contents).filter(|value| value.valid()) {
                    self.saved = Some(controls);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => self.saved = None,
            Err(_) => {}
        }
        if let Some(controls) = self.pending_controls.or(self.saved) {
            appearance.controls = controls;
        }
        let mut changed = appearance != self.appearance;
        self.appearance = appearance;
        if let Some(mut preferences) = read::<Preferences>(&self.root.join("preferences.json")) {
            preferences.workspace.migrate_cards();
            if !preferences.workspace.valid() {preferences.workspace=Default::default();}
            changed |= self.preferences != preferences;
            self.preferences = preferences;
        }
        if let Some(pins) = read::<Vec<Option<App>>>(&self.root.join("pins.json")) {
            let pins = unique_pins(pins.into_iter().flatten());
            changed |= self.pins != pins;
            self.pins = pins;
        }
        changed
    }

    pub fn save_pins(&mut self, next: Vec<App>) -> std::io::Result<()> {
        let next = unique_pins(next);
        self.save_json("pins.json", &next)?;
        self.pins = next;
        Ok(())
    }

    pub fn set_preference(&mut self, name: &str, value: serde_json::Value) -> std::io::Result<()> {
        return self.set_preferences(&[(name,value)]);
    }
    pub fn set_preferences(&mut self, fields:&[(&str,serde_json::Value)]) -> std::io::Result<()> {
        let path = self.root.join("preferences.json");
        let mut data =
            read::<serde_json::Map<String, serde_json::Value>>(&path).unwrap_or_default();
        for (name,value) in fields {
            data.retain(|key, _| !key.eq_ignore_ascii_case(name));
            data.insert(name.to_string(), value.clone());
        }
        self.save_json("preferences.json", &data)?;
        self.refresh();
        Ok(())
    }

    pub(crate) fn save_json(&self, name: &str, data: &impl Serialize) -> std::io::Result<()> {
        Self::save_json_at(&self.root, name, data)
    }

    pub(crate) fn save_json_at(root: &Path, name: &str, data: &impl Serialize) -> std::io::Result<()> {
        use std::io::Write;
        fs::create_dir_all(root)?;
        let id = unsafe { CoCreateGuid() }
            .map_err(std::io::Error::other)?
            .to_u128();
        let temporary = root.join(format!("pudding-{id:032x}.tmp"));
        let result = (|| {
            let mut file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temporary)?;
            serde_json::to_writer(&mut file, data)?;
            file.flush()?;
            file.sync_all()?;
            drop(file);
            // A packaged launcher may read an inherited file on C: while Windows
            // redirects new writes in the very same directory to another volume.
            // Commit in the directory that actually received this write.
            let source = fs::canonicalize(&temporary)?;
            fs::rename(&source, source.with_file_name(name))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }

    pub fn set_controls(&mut self, next: Controls) -> std::io::Result<()> {
        if !next.valid() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid Dock controls",
            ));
        }
        self.save_json("dock-settings.json", &serde_json::json!({
            "dockScale": next.dock_scale,
            "iconSize": next.dock_scale * BASE_ICON_SIZE, "hoverScale": next.hover_scale, "bottomGap": next.bottom_gap
        }))?;
        self.pending_controls = None;
        self.refresh();
        Ok(())
    }

    pub fn copy_shortcut(&self, source: &Path) -> std::io::Result<PathBuf> {
        let folder = self.root.join("Shortcuts");
        fs::create_dir_all(&folder)?;
        let id = unsafe { CoCreateGuid() }
            .map_err(std::io::Error::other)?
            .to_u128();
        let copy = folder
            .join(format!("{id:032x}"))
            .with_extension(source.extension().unwrap_or_default());
        if let Err(error) = fs::copy(source, &copy) {
            let _ = fs::remove_file(copy);
            Err(error)
        } else {
            Ok(copy)
        }
    }
}

fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    parse(&fs::read_to_string(path).ok()?)
}

fn parse<T: DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

#[cfg(test)]
mod tests {
    use super::{App, Preferences, Season, parse, unique_pins};

    #[test]
    fn legacy_icon_size_is_migrated_and_explicit_dock_scale_wins() {
        let old: super::Controls = parse(r#"{"iconSize":24,"hoverScale":1.25,"bottomGap":8}"#).unwrap();
        assert_eq!(old.dock_scale, 0.75);
        let new: super::Controls = parse(r#"{"dockScale":1.2,"iconSize":24,"fullWidth":true,"hoverScale":1.25,"bottomGap":8}"#).unwrap();
        assert_eq!(new.dock_scale, 1.2);
        assert_eq!(new.bottom_gap, 8.);
    }

    #[test]
    fn refreshing_during_a_resize_preserves_the_preview_until_commit() {
        let dir = std::env::temp_dir().join(format!("pudding-resize-{:032x}", unsafe {
            super::CoCreateGuid().unwrap().to_u128()
        }));
        let mut settings = super::Settings::new(dir.clone(), dir.join("style.json"));
        let mut controls = settings.appearance.controls;
        controls.dock_scale = 0.75;
        settings.set_controls(controls).unwrap();
        controls.dock_scale = 1.375;
        settings.pending_controls = Some(controls);
        settings.appearance.controls = controls;
        assert!(!settings.refresh());
        assert_eq!(settings.appearance.controls, controls);
        assert_eq!(settings.saved.unwrap().dock_scale, 0.75);
        settings.set_controls(controls).unwrap();
        assert!(!settings.refresh());
        assert_eq!(settings.appearance.controls, controls);
        std::fs::remove_file(dir.join("dock-settings.json")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn resident_alias_keeps_the_regular_pin_in_its_original_slot() {
        let path = r"C:\Apps\Example\client.exe";
        let mut normal = App::new("Example.Desktop", "Example", "shell:AppsFolder\\Example.Desktop");
        normal.image_path = Some(path.into());
        let mut resident = App::new(path, "Example", path);
        resident.background = true;
        let other = App::new("unrelated", "Example", "another.exe");
        assert_eq!(unique_pins([resident.clone(), other.clone(), normal.clone()]), [other.clone(), normal.clone()]);
        assert_eq!(unique_pins([other.clone(), normal.clone(), resident]), [other, normal]);

        let tray = |id: &str| {
            let mut app = App::new(id, "Example", id);
            app.image_path = Some(path.into());
            app
        };
        assert_eq!(unique_pins([tray("pudding:tray:one"), tray("pudding:tray:two")]).len(), 2);
    }

    #[test]
    fn lighting_is_opt_in_even_with_the_legacy_quick_module_enabled() {
        let old = parse::<Preferences>(r#"{"QuickControls":203}"#).unwrap();
        assert!(!old.lighting_enabled);
        let enabled = parse::<Preferences>(r#"{"LightingEnabled":true,"QuickControls":75}"#).unwrap();
        assert!(enabled.lighting_enabled);
        assert_eq!(enabled.quick_controls, 75);
    }

    #[test]
    fn seasonal_setting_defaults_to_auto_and_respects_an_explicit_choice() {
        assert_eq!(Preferences::default().dock_season(), Season::Auto);
        let legacy = parse::<Preferences>(r#"{"ChristmasDecorations":true}"#).unwrap();
        assert_eq!(legacy.dock_season(), Season::Auto);
        let legacy_off = parse::<Preferences>(r#"{"ChristmasDecorations":false}"#).unwrap();
        assert_eq!(legacy_off.dock_season(), Season::Off);
        let spring =
            parse::<Preferences>(r#"{"ChristmasDecorations":true,"DockSeason":"spring"}"#).unwrap();
        assert_eq!(spring.dock_season(), Season::Spring);
        let off =
            parse::<Preferences>(r#"{"ChristmasDecorations":true,"DockSeason":"off"}"#).unwrap();
        assert_eq!(off.dock_season(), Season::Off);
    }

    #[test]
    fn automatic_season_changes_at_local_month_boundaries() {
        use Season::{Autumn, Spring, Summer, Winter};
        assert_eq!(
            (1..=12).map(Season::for_month).collect::<Vec<_>>(),
            [
                Winter, Winter, Spring, Spring, Spring, Summer, Summer, Summer, Autumn, Autumn,
                Autumn, Winter
            ]
        );
        assert_eq!(Season::Summer.effective(), Summer);
    }

    #[test]
    fn recycle_bin_and_music_player_default_visible_and_parse_preferences() {
        let defaults = parse::<Preferences>("{}").unwrap();
        assert!(defaults.show_recycle_bin);
        assert!(defaults.show_music_player);

        let hidden =
            parse::<Preferences>(r#"{"ShowRecycleBin":false,"ShowMusicPlayer":false}"#).unwrap();
        assert!(!hidden.show_recycle_bin);
        assert!(!hidden.show_music_player);

        let camel =
            parse::<Preferences>(r#"{"showRecycleBin":false,"showMusicPlayer":true}"#).unwrap();
        assert!(!camel.show_recycle_bin);
        assert!(camel.show_music_player);
    }

    #[test]
    fn custom_dock_date_format_renders_tokens_and_roundtrips() {
        let sample = super::SYSTEMTIME {
            wYear: 2026,
            wMonth: 3,
            wDayOfWeek: 1,
            wDay: 5,
            ..Default::default()
        };
        assert_eq!(super::format_dock_date("", sample), "3月5日 周一");
        assert_eq!(super::format_dock_date("M月d日 周W", sample), "3月5日 周一");
        assert_eq!(super::format_dock_date("YYYY/MM/DD", sample), "2026/03/05");
        assert_eq!(super::format_dock_date("YY-M-D EEE", sample), "26-3-5 Mon");
        assert_eq!(super::format_dock_date("MM.DD WWWW", sample), "03.05 星期一");
        assert_eq!(super::format_dock_date("MM/DD WWW", sample), "03/05 周一");

        let parsed = parse::<Preferences>(r#"{"DockDateFormat":"YYYY-MM-DD"}"#).unwrap();
        assert_eq!(parsed.dock_date_format(), "YYYY-MM-DD");
        let defaults = parse::<Preferences>("{}").unwrap();
        assert_eq!(defaults.dock_date_format(), super::DEFAULT_DATE_FORMAT);
    }
}
