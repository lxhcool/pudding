use crate::{
    appearance::{App, Settings},
    shell::Tile,
};
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};
use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
};
use windows::{
    Win32::{
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ},
        UI::Shell::{DragFinish, DragQueryFileW, HDROP, IShellLinkW, ShellLink},
    },
    core::{Interface, PCWSTR},
};

pub fn dropped_files(drop: HDROP) -> Vec<PathBuf> {
    let count = unsafe { DragQueryFileW(drop, u32::MAX, None) };
    let mut paths = Vec::new();
    for index in 0..count.min(512) {
        let len = unsafe { DragQueryFileW(drop, index, None) } as usize;
        let mut path = vec![0; len + 1];
        let length = unsafe { DragQueryFileW(drop, index, Some(&mut path)) } as usize;
        if length != 0 {
            paths.push(OsString::from_wide(&path[..length]).into());
        }
    }
    unsafe { DragFinish(drop) };
    paths
}

pub fn reorder(
    settings: &mut Settings,
    id: &str,
    background: bool,
    destination: usize,
) -> io::Result<()> {
    settings.refresh();
    let mut section: Vec<_> = settings
        .pins
        .iter()
        .filter(|pin| pin.background == background)
        .cloned()
        .collect();
    let Some(from) = section
        .iter()
        .position(|pin| pin.id.eq_ignore_ascii_case(id))
    else {
        return Ok(());
    };
    let destination = destination.min(section.len());
    let to = destination - usize::from(from < destination);
    if to == from {
        return Ok(());
    }
    let app = section.remove(from);
    section.insert(to, app);
    save_section(settings, section, background)
}

pub fn pin_files(
    settings: &mut Settings,
    tiles: &[Tile],
    sources: &[PathBuf],
    index: usize,
) -> io::Result<()> {
    settings.refresh();
    let mut destination = index;
    let mut section: Vec<_> = settings
        .pins
        .iter()
        .filter(|pin| !pin.background)
        .cloned()
        .collect();
    let mut inserted = Vec::new();
    let mut copied = Vec::new();
    let mut seen = HashSet::new();
    let result = (|| {
        for source in sources {
            if let Some(mut app) = from_file(source, tiles)
                && seen.insert(app.id.to_lowercase())
                && !settings
                    .pins
                    .iter()
                    .any(|pin| pin.background && crate::shell::identity::same_app_pin(pin, &app))
            {
                if let Some(old) = section
                    .iter()
                    .position(|pin| crate::shell::identity::same_app_pin(pin, &app))
                {
                    app = section.remove(old);
                    app.in_tray = false;
                    destination = destination.saturating_sub(usize::from(old < destination));
                } else if is_shortcut(source) {
                    let copy = settings.copy_shortcut(source)?;
                    app.launch_item = copy.to_string_lossy().into_owned();
                    copied.push(copy);
                }
                inserted.push(app);
            }
        }
        if inserted.is_empty() {
            return Ok(());
        }
        let index = destination.min(section.len());
        section.splice(index..index, inserted);
        save_section(settings, section, false)
    })();
    if result.is_err() {
        for copy in copied {
            let _ = std::fs::remove_file(copy);
        }
    }
    result
}

fn save_section(settings: &mut Settings, section: Vec<App>, background: bool) -> io::Result<()> {
    let others = settings
        .pins
        .iter()
        .filter(|pin| pin.background != background)
        .cloned();
    let updated = if background {
        others.chain(section).collect()
    } else {
        section.into_iter().chain(others).collect()
    };
    settings.save_pins(updated)
}

pub fn pin_tray(settings: &mut Settings, mut app: App, index: usize) -> io::Result<()> {
    settings.refresh();
    let mut pins = settings.pins.clone();
    let mut destination = index;
    if let Some(old) = pins.iter().position(|pin| crate::shell::resident::same_pin(pin, &app)) {
        let old_slot = pins[..old].iter().filter(|p| !p.background).count();
        app = pins.remove(old);
        if !app.background && old_slot < destination {
            destination -= 1;
        }
    }
    app.background = false;
    app.in_tray = false;
    let insert_at = pins.iter().enumerate().filter(|(_, p)| !p.background)
        .nth(destination).map_or(pins.len(), |(i, _)| i);
    pins.insert(insert_at, app);
    settings.save_pins(pins)
}

pub fn set_in_tray(settings: &mut Settings, app: &App, in_tray: bool) -> io::Result<()> {
    settings.refresh();
    let mut pins = settings.pins.clone();
    if let Some(pin) = pins.iter_mut().find(|pin| crate::shell::resident::same_pin(pin, app)) {
        pin.in_tray = in_tray;
    } else if in_tray && !app.launch_item.is_empty() {
        let mut pin = app.clone();
        pin.in_tray = true;
        pins.push(pin);
    } else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "找不到应用入口"));
    }
    settings.save_pins(pins)
}

fn from_file(path: &Path, tiles: &[Tile]) -> Option<App> {
    if !path.is_absolute() || !path.is_file() {
        return None;
    }
    let executable = extension(path).eq_ignore_ascii_case("exe");
    if !executable && !is_shortcut(path) {
        return None;
    }
    let source = path.to_str()?;
    let name = path.file_stem()?.to_str()?.trim();
    if name.is_empty() {
        return None;
    }
    let target = if executable {
        Some(path.to_owned())
    } else if extension(path).eq_ignore_ascii_case("lnk") {
        shortcut_target(path)
    } else {
        None
    };
    if let Some(target) = target {
        let target = target.to_str()?;
        // Several registered profiles can share an executable. Never borrow
        // an arbitrary profile ID when adding an independent launcher.
        let mut owners = tiles.iter().filter(|tile| {
            crate::shell::identity::image(&tile.app)
                .is_some_and(|image| crate::shell::identity::same_image(image, target))
        });
        let id = match (owners.next(), owners.next()) {
            (Some(tile), None) => &tile.app.id,
            _ => target,
        };
        Some(App {
            id: id.into(),
            name: name.into(),
            launch_item: source.into(),
            image_path: Some(target.into()),
            background: false,
            in_tray: false,
        })
    } else {
        let id = format!("shortcut:{source}");
        Some(App::new(&id, name, source))
    }
}

fn shortcut_target(path: &Path) -> Option<PathBuf> {
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(PCWSTR(path.as_ptr()), STGM_READ).ok()?;
        let mut arguments = vec![0u16; 32768];
        link.GetArguments(&mut arguments).ok()?;
        if arguments[0] != 0 {
            return None;
        }
        let mut target = vec![0u16; 32768];
        link.GetPath(&mut target, std::ptr::null_mut(), 0).ok()?;
        let length = target
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(target.len());
        let target = PathBuf::from(OsString::from_wide(&target[..length]));
        (target.is_absolute() && extension(&target).eq_ignore_ascii_case("exe")).then_some(target)
    }
}

fn is_shortcut(path: &Path) -> bool {
    let ext = extension(path);
    ext.eq_ignore_ascii_case("lnk") || ext.eq_ignore_ascii_case("url")
}

fn extension(path: &Path) -> &str {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use windows::Win32::System::Com::CoCreateGuid;

    #[test]
    fn stored_apps_keep_their_launcher_and_can_move_back_after_restart() -> io::Result<()> {
        let id = unsafe { CoCreateGuid() }.map_err(io::Error::other)?.to_u128();
        let root = std::env::temp_dir().join(format!("pudding-tray-pins-{id:x}"));
        let load = || Settings::new(root.clone(), root.join("style.json"));
        let mut settings = load();
        let first = App::new("a", "示例", "first.exe");
        let second = App::new("b", "示例", "second.exe");
        settings.save_pins(vec![first.clone(), second.clone()])?;
        set_in_tray(&mut settings, &first, true)?;
        let mut restarted = load();
        assert!(restarted.pins[0].in_tray);
        assert_eq!(restarted.pins[0].launch_item, first.launch_item);
        assert_eq!(restarted.pins[1], second);
        set_in_tray(&mut restarted, &first, false)?;
        assert_eq!(load().pins, [first.clone(), second.clone()]);

        let running = App::new("c", "第三个", "third.exe");
        set_in_tray(&mut restarted, &running, true)?;
        set_in_tray(&mut restarted, &running, true)?;
        pin_tray(&mut restarted, running.clone(), 1)?;
        assert_eq!(load().pins, [first, running, second]);
        fs::remove_file(root.join("pins.json"))?;
        fs::remove_dir(root)
    }

    #[test]
    fn reorders_pins_and_copies_dropped_shortcut_without_touching_source() -> io::Result<()> {
        let id = unsafe { CoCreateGuid() }
            .map_err(io::Error::other)?
            .to_u128();
        let parent = std::env::temp_dir().join(format!("pudding-pins-{id:032x}"));
        fs::create_dir(&parent)?;
        let source = parent.join("音乐.url");
        let url = "[InternetShortcut]\r\nURL=https://example.com/\r\n";
        fs::write(&source, url)?;
        let configuration = parent.join("config");
        let mut settings = Settings::new(configuration.clone(), parent.join("style.json"));
        let first = App::new("app.one", "一", "first.exe");
        let second = App::new("app.two", "二", "second.exe");
        let mut background = App::new("background", "后台", "third.exe");
        background.background = true;
        settings.save_pins(vec![first, second, background])?;

        reorder(&mut settings, "app.one", false, 2)?;
        pin_files(&mut settings, &[], &[source.clone(), source.clone()], 1)?;
        let stored = Settings::new(configuration.clone(), parent.join("style.json"));
        let ids: Vec<_> = stored.pins.iter().map(|app| app.id.as_str()).collect();
        assert_eq!(ids.len(), 4);
        assert_eq!(ids[0], "app.two");
        assert_eq!(ids[2], "app.one");
        assert_eq!(ids[3], "background");
        let owned = PathBuf::from(&stored.pins[1].launch_item);
        assert_eq!(
            owned.parent(),
            Some(configuration.join("Shortcuts").as_path())
        );
        assert_eq!(fs::read_to_string(&owned)?, url);
        assert_eq!(fs::read_to_string(&source)?, url);

        let mut tray_app = App::new("pudding:tray:tray tool", "Tray Tool", r"C:\Tools\tray.exe");
        tray_app.image_path = Some(tray_app.launch_item.clone());
        pin_tray(&mut settings, tray_app.clone(), 0)?;
        pin_tray(&mut settings, tray_app.clone(), 3)?;
        let reopened = Settings::new(configuration.clone(), parent.join("style.json"));
        assert_eq!(reopened.pins.iter().filter(|p| p.id == tray_app.id).count(), 1);
        assert_eq!(reopened.pins[2].id, tray_app.id);

        fs::remove_file(owned)?;
        fs::remove_file(source)?;
        fs::remove_dir(configuration.join("Shortcuts"))?;
        fs::remove_file(configuration.join("pins.json"))?;
        fs::remove_dir(configuration)?;
        fs::remove_dir(parent)?;
        Ok(())
    }
}
