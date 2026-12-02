use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs,
    path::{Path, PathBuf},
};
use windows::Win32::System::Com::CoCreateGuid;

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
            horizontal_padding: 20.,
            background: "#C41A1C20".into(),
            controls: Controls {
                icon_size: 28.,
                hover_scale: 1.1,
                bottom_gap: 10.,
            },
        }
    }
}

impl Appearance {
    pub fn height(&self) -> f64 {
        let size = self.controls.icon_size;
        (size + 16.).max(self.height + size - 28.)
    }

    pub fn tint(&self, light: bool) -> [u8; 4] {
        if light {
            return [245, 248, 252, 138];
        }
        let [r, g, b, _] = self.color().unwrap_or([26, 28, 32, 196]);
        // Slightly lifted frosted glass base so the Dock retains tactile presence even on dark wallpapers.
        [
            r.saturating_add(16),
            g.saturating_add(18),
            b.saturating_add(22),
            74,
        ]
    }

    pub fn fallback(&self, light: bool) -> [u8; 4] {
        if light {
            [244, 246, 250, 218]
        } else {
            self.color().unwrap_or([26, 28, 32, 196])
        }
    }

    pub fn status_tint(&self, light: bool) -> [u8; 4] {
        if light {
            return [246, 248, 252, 184];
        }
        let [r, g, b, _] = self.color().unwrap_or([26, 28, 32, 204]);
        [r, g, b, 144]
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

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Controls {
    pub icon_size: f64,
    pub hover_scale: f64,
    pub bottom_gap: f64,
}

impl Controls {
    fn valid(self) -> bool {
        (16. ..=48.).contains(&self.icon_size)
            && (1. ..=1.75).contains(&self.hover_scale)
            && (0. ..=48.).contains(&self.bottom_gap)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Preferences {
    #[serde(alias = "dockEnabled")]
    pub dock_enabled: bool,
    #[serde(alias = "showWallpaperEngine")]
    pub show_wallpaper_engine: bool,
    #[serde(alias = "showNotificationBell")]
    pub show_notification_bell: bool,
    #[serde(alias = "theme")]
    pub theme: u8,
    #[serde(alias = "hideWindowsTaskbar")]
    pub hide_windows_taskbar: bool,
    #[serde(alias = "autoHideDock")]
    pub auto_hide_dock: bool,
    #[serde(alias = "followCursorMonitor")]
    pub follow_cursor_monitor: bool,
    #[serde(alias = "quickControls")]
    pub quick_controls: u32,
    #[serde(alias = "waveStyle")]
    pub wave_style: u8,
    #[serde(alias = "waveColorFromCover")]
    pub wave_color_from_cover: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            dock_enabled: true,
            show_wallpaper_engine: true,
            show_notification_bell: true,
            theme: 0,
            hide_windows_taskbar: false,
            auto_hide_dock: false,
            follow_cursor_monitor: false,
            quick_controls: 203,
            wave_style: 0,
            wave_color_from_cover: false,
        }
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
}

impl App {
    pub fn new(id: &str, name: &str, launch_item: &str) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            launch_item: launch_item.into(),
            image_path: None,
            background: false,
        }
    }
}

pub struct Settings {
    root: PathBuf,
    style: PathBuf,
    defaults: Appearance,
    saved: Option<Controls>,
    pub appearance: Appearance,
    pub preferences: Preferences,
    pub pins: Vec<App>,
}

impl Settings {
    pub fn default_controls(&self) -> Controls {
        self.defaults.controls
    }

    pub fn new(root: PathBuf, style: PathBuf) -> Self {
        let defaults = parse(include_str!("../../../dock-style.json")).unwrap_or_default();
        let mut settings = Self {
            root,
            style,
            appearance: defaults,
            defaults: Appearance::default(),
            saved: None,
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
        if let Some(controls) = self.saved {
            appearance.controls = controls;
        }
        let mut changed = appearance != self.appearance;
        self.appearance = appearance;
        if let Some(preferences) = read::<Preferences>(&self.root.join("preferences.json")) {
            changed |= self.preferences != preferences;
            self.preferences = preferences;
        }
        if let Some(pins) = read::<Vec<Option<App>>>(&self.root.join("pins.json")) {
            let mut unique = std::collections::HashSet::new();
            let pins: Vec<_> = pins
                .into_iter()
                .flatten()
                .filter(|app| {
                    !app.id.trim().is_empty()
                        && !app.name.trim().is_empty()
                        && !app.launch_item.trim().is_empty()
                        && unique.insert(app.id.to_lowercase())
                })
                .collect();
            changed |= self.pins != pins;
            self.pins = pins;
        }
        changed
    }

    pub fn save_pins(&mut self, next: Vec<App>) -> std::io::Result<()> {
        self.save_json("pins.json", &next)?;
        self.pins = next;
        Ok(())
    }

    pub fn set_preference(&mut self, name: &str, value: serde_json::Value) -> std::io::Result<()> {
        let path = self.root.join("preferences.json");
        let mut data =
            read::<serde_json::Map<String, serde_json::Value>>(&path).unwrap_or_default();
        data.retain(|key, _| !key.eq_ignore_ascii_case(name));
        data.insert(name.to_string(), value);
        self.save_json("preferences.json", &data)?;
        self.refresh();
        Ok(())
    }

    fn save_json(&self, name: &str, data: &impl Serialize) -> std::io::Result<()> {
        use std::io::Write;
        fs::create_dir_all(&self.root)?;
        let id = unsafe { CoCreateGuid() }
            .map_err(std::io::Error::other)?
            .to_u128();
        let temporary = self.root.join(format!("pudding-{id:032x}.tmp"));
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
            "iconSize": next.icon_size, "hoverScale": next.hover_scale, "bottomGap": next.bottom_gap
        }))?;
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
