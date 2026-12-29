pub mod design;
use super::{Tool, info::Details};
use crate::appearance::{App, Controls, Preferences, Settings};
use crate::lighting::recipes::Recipe;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{fs, io, path::PathBuf};
use windows::Win32::{
    Foundation::HWND,
    UI::{Controls::Dialogs::*, WindowsAndMessaging::*},
};
use windows::core::{PCWSTR, PWSTR, w};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Theme {
    controls: Controls,
    theme: u8,
    season: crate::appearance::Season,
    wave: u8,
    cover: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    format: u8,
    style: Theme,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    desktop: Option<Desktop>,
}
#[derive(Serialize, Deserialize)]
struct Desktop {
    preferences: Preferences,
    pins: Vec<App>,
    recipes: Vec<Recipe>,
    details: Details,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid settings")
}
fn file(owner: HWND, save: bool, name: &str) -> Option<PathBuf> {
    let mut buf = vec![0u16; 32768];
    if save {
        for (dest, v) in buf.iter_mut().zip(name.encode_utf16()) {
            *dest = v
        }
    }
    let mut opts = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: w!("Pudding JSON\0*.json\0\0"),
        lpstrDefExt: w!("json"),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | OFN_EXPLORER
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut opts)
        } else {
            GetOpenFileNameW(&mut opts)
        }
    };
    ok.as_bool().then(|| {
        PathBuf::from(String::from_utf16_lossy(
            &buf[..buf.iter().position(|&x| x == 0).unwrap_or(buf.len())],
        ))
    })
}
fn confirm(owner: HWND, text: &str) -> bool {
    let wide: Vec<_> = text.encode_utf16().chain([0]).collect();
    unsafe {
        MessageBoxW(
            Some(owner),
            PCWSTR(wide.as_ptr()),
            w!("Pudding"),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
        ) == IDYES
    }
}
impl Theme {
    fn current(s: &Settings) -> Self {
        let p = s.preferences;
        Self {
            controls: s.appearance.controls,
            theme: p.theme,
            season: p.dock_season(),
            wave: p.wave_style,
            cover: p.wave_color_from_cover,
        }
    }
    fn valid(self) -> bool {
        self.controls.valid() && self.wave <= 7 && self.theme <= 2
    }
}
fn snapshot(s: &Settings, full: bool) -> io::Result<Bundle> {
    let style = Theme::current(s);
    let p = s.preferences;
    let desktop = if full {
        let path = s.root.join("Lighting/recipes.json");
        let recipes = if path.exists() {
            serde_json::from_slice(&fs::read(path)?)?
        } else {
            Vec::new()
        };
        Some(Desktop {
            preferences: p,
            pins: s.pins.clone(),
            recipes,
            details: Details::load(&s.root),
        })
    } else {
        None
    };
    Ok(Bundle {
        format: 1,
        style,
        desktop,
    })
}
fn validate(mut b: Bundle, full: bool) -> io::Result<Bundle> {
    if b.format != 1 || b.desktop.is_some() != full || !b.style.valid() {
        return Err(invalid());
    }
    if let Some(d) = &mut b.desktop {
        d.preferences.workspace.migrate_cards();
        if !d.preferences.workspace.valid()
            || d.pins.len() > 512
            || d.recipes.len() > 512
            || d.pins.iter().any(|a| {
                a.name.trim().is_empty()
                    || a.id.trim().is_empty()
                    || a.launch_item.trim().is_empty()
                    || a.launch_item.contains('\0')
            })
            || d.details.city.len() > 256
            || d.details.task.len() > 1024
            || d.details.player.len() > 512
            || d.details.coordinates.is_some_and(|[lat, lon]| lat.abs() > 90. || lon.abs() > 180.)
        {
            return Err(invalid());
        }
        d.recipes = std::mem::take(&mut d.recipes)
            .into_iter()
            .map(|r| r.normalize().map_err(|_| invalid()))
            .collect::<io::Result<_>>()?;
    }
    Ok(b)
}
fn apply(s: &mut Settings, b: Bundle) -> io::Result<()> {
    let t = b.style;
    if let Some(d) = b.desktop {
        let mut prefs = d.preferences;
        // Never change the current taskbar guard, startup or active device connections on import.
        prefs.hide_windows_taskbar = s.preferences.hide_windows_taskbar;
        prefs.dock_enabled = s.preferences.dock_enabled;
        prefs.lighting_enabled = s.preferences.lighting_enabled;
        if prefs.smart_hide_dock {
            prefs.auto_hide_dock = false;
        }
        if prefs.follow_cursor_monitor {
            prefs.workspace.mirrors = false;
        }
        let fields = serde_json::to_value(prefs)?;
        let pairs: Vec<_> = fields
            .as_object()
            .ok_or_else(invalid)?
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect();
        s.set_preferences(&pairs)?;
        s.save_pins(d.pins)?;
        s.save_json("desktop-info.json", &d.details)?;
        crate::lighting::save_recipes_at(&s.root.join("Lighting"), &d.recipes)?;
    }
    s.set_preferences(&[
        ("Theme", json!(t.theme)),
        ("DockSeason", json!(t.season)),
        ("WaveStyle", json!(t.wave)),
        ("WaveColorFromCover", json!(t.cover)),
    ])?;
    s.set_controls(t.controls)?;
    s.refresh();
    Ok(())
}
pub fn run(
    s: &mut Settings,
    owner: HWND,
    action: Tool,
    diagnostics: Value,
) -> io::Result<Option<&'static str>> {
    use Tool::*;
    let full = matches!(action, Backup | Restore | Reset);
    if matches!(action, Backup | ExportTheme | Diagnostics) {
        let (name, value) = match action {
            Diagnostics => ("Pudding-Diagnostics.json", diagnostics),
            Backup => (
                "Pudding-Backup.json",
                serde_json::to_value(snapshot(s, true)?)?,
            ),
            _ => (
                "Pudding-Theme.json",
                serde_json::to_value(snapshot(s, false)?)?,
            ),
        };
        let Some(path) = file(owner, true, name) else {
            return Ok(None);
        };
        fs::write(path, serde_json::to_vec_pretty(&value)?)?;
        return Ok(Some("已导出到所选位置。"));
    }
    let b = if action == Reset {
        if !confirm(
            owner,
            "恢复 Dock 外观、固定应用和模块的初始设置？将保留灯光预设、桌面内容和当前任务栏状态。",
        ) {
            return Ok(None);
        }
        let fresh = Settings::new(
            s.root.join(format!(
                "defaults-{:x}",
                unsafe { windows::Win32::System::Com::CoCreateGuid() }
                    .map_err(io::Error::other)?
                    .to_u128()
            )),
            s.root.join("unused"),
        );
        let mut clean = snapshot(&fresh, true)?;
        let old = snapshot(s, true)?.desktop.unwrap();
        let d = clean.desktop.as_mut().unwrap();
        d.recipes = old.recipes;
        d.details = old.details;
        clean
    } else {
        let Some(path) = file(owner, false, "") else {
            return Ok(None);
        };
        if fs::metadata(&path)?.len() > 8 * 1024 * 1024 {
            return Err(invalid());
        }
        let b = validate(serde_json::from_slice(&fs::read(path)?)?, full)?;
        if !confirm(
            owner,
            if full {
                "仅导入可信来源的配置。将替换布局、固定应用、桌面内容和自定义灯光预设，原配置会自动备份。"
            } else {
                "应用此主题的尺寸、配色、四季和频谱设置？"
            },
        ) {
            return Ok(None);
        }
        b
    };
    let previous = snapshot(s, full)?;
    s.save_json(
        if full {
            "before-restore.json"
        } else {
            "before-theme.json"
        },
        &previous,
    )?;
    if let Err(e) = apply(s, b) {
        let _ = apply(s, previous);
        return Err(e);
    }
    Ok(Some("已应用。原设置已备份在 Pudding 数据目录。"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn theme_excludes_personal_data_and_roundtrips() {
        let dir = std::env::temp_dir().join(format!(
            "pudding-restore-{}",
            unsafe { windows::Win32::System::Com::CoCreateGuid() }
                .unwrap()
                .to_u128()
        ));
        let mut s = Settings::new(dir.clone(), dir.join("no-style"));
        s.set_preference("Theme", json!(2)).unwrap();
        let exported = serde_json::to_value(snapshot(&s, false).unwrap()).unwrap();
        assert!(exported.get("desktop").is_none());
        assert!(validate(serde_json::from_value(exported.clone()).unwrap(), true).is_err());
        let mut broken = exported.clone();
        broken["style"]["controls"]["dockScale"] = json!(100);
        assert!(validate(serde_json::from_value(broken).unwrap(), false).is_err());
        s.set_preference("Theme", json!(1)).unwrap();
        apply(
            &mut s,
            validate(serde_json::from_value(exported).unwrap(), false).unwrap(),
        )
        .unwrap();
        assert_eq!(s.preferences.theme, 2);
        let full = serde_json::to_value(snapshot(&s, true).unwrap()).unwrap();
        apply(
            &mut s,
            validate(serde_json::from_value(full).unwrap(), true).unwrap(),
        )
        .unwrap();
        assert_eq!(s.pins.len(), 4);
        fs::remove_dir_all(dir).unwrap();
    }
}
