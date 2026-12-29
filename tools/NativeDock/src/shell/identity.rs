//! Runtime identity is never used as a command line or as a process termination target.
use super::{App, OpenWindow, absolute_executable, pin_launch_image, resident};
use crate::tray_overflow::PIN_PREFIX;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum LaunchEntry<'a> {
    Command(&'a str),
    Registered(&'a str),
    Packaged(&'a str),
}

impl<'a> LaunchEntry<'a> {
    pub(super) fn parse(item: &'a str) -> Self {
        const PREFIX: &str = "shell:AppsFolder\\";
        let item = item.trim();
        if !item
            .get(..PREFIX.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(PREFIX))
        {
            return Self::Command(item);
        }
        let id = &item[PREFIX.len()..];
        if Path::new(id).is_absolute() {
            Self::Command(id)
        } else if id.contains('!') {
            Self::Packaged(id)
        } else {
            Self::Registered(id)
        }
    }
}

// Shortcut pins without an unambiguous target can carry a URL, profile or
// document. A shared host process is not sufficient reason to skip their command.
pub(crate) fn independent_command(app: &App, pins: &[App]) -> bool {
    if app.id.starts_with("shortcut:") {
        return true;
    }
    let Some(path) = image(app).and_then(executable_key) else {
        return false;
    };
    !app.id.starts_with(PIN_PREFIX)
        && pins.iter().any(|pin| {
            !pin.id.eq_ignore_ascii_case(&app.id)
                && image(pin)
                    .and_then(executable_key)
                    .is_some_and(|other| other == path)
        })
}

pub(crate) fn executable_key(path: &str) -> Option<String> {
    let path = path.trim().replace('/', "\\").to_lowercase();
    let path = path.strip_prefix("shell:appsfolder\\").unwrap_or(&path);
    let normalized = if let Some(unc) = path.strip_prefix(r"\\?\unc\") {
        format!(r"\\{unc}")
    } else {
        path.strip_prefix(r"\\?\")
            .filter(|absolute| absolute.as_bytes().get(1) == Some(&b':'))
            .unwrap_or(path)
            .to_owned()
    };
    let path = Path::new(&normalized);
    (path.is_absolute() && path.extension().is_some_and(|extension| extension == "exe"))
        .then_some(normalized)
}

pub(crate) fn image(app: &App) -> Option<&str> {
    app.image_path
        .as_deref()
        .filter(|p| absolute_executable(p))
        .or_else(|| pin_launch_image(app))
}

pub(crate) fn is_resident(app: &App) -> bool {
    app.background || app.id.starts_with(PIN_PREFIX)
}

// A launcher can exit before the UI process creates its first window. Use the
// install root for recognition only. Never synthesize a path to launch or exit.
const DINGTALK_IMAGES: [&str; 2] = ["dingtalklauncher.exe", "dingtalk.exe"];

pub(super) fn dingtalk_root(image: &str) -> Option<&str> {
    let path = Path::new(image);
    let exe = path.file_name()?;
    if !DINGTALK_IMAGES
        .iter()
        .any(|name| exe.eq_ignore_ascii_case(name))
        || !path.is_absolute()
    {
        return None;
    }
    let mut dir = path.parent()?;
    let folder = dir.file_name()?.to_str()?;
    if exe.eq_ignore_ascii_case("dingtalk.exe") {
        // Only strip known release directories, never arbitrary descendants.
        if ["current", "current_new"]
            .iter()
            .any(|s| folder.eq_ignore_ascii_case(s))
            && dir.parent()?.file_name()?.eq_ignore_ascii_case("main")
        {
            dir = dir.parent()?.parent()?;
        } else if folder.contains('.')
            && folder
                .split('.')
                .all(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
        {
            dir = dir.parent()?;
        }
    }
    dir.file_name()?;
    dir.to_str()
}

// The file name is only a shortlist for the process scan. A generic FooLauncher
// and Foo pairing must also pass the directory, product and publisher checks.
fn client_name(name: &str) -> Option<String> {
    let stem = name
        .strip_suffix("launcher.exe")?
        .trim_end_matches(['-', '_', ' ']);
    (!stem.is_empty()).then(|| format!("{stem}.exe"))
}

pub(super) fn candidate(names: &HashSet<String>, name: &str) -> bool {
    names.contains(name) || client_name(name).is_some_and(|client| names.contains(&client))
}

fn image_names(path: &str) -> impl Iterator<Item = String> {
    let name = super::file_name(path).map(str::to_lowercase);
    let client = name.as_deref().and_then(client_name);
    name.into_iter().chain(client)
}

pub(super) fn process_names<'a>(images: impl IntoIterator<Item = &'a str>) -> HashSet<String> {
    images.into_iter().flat_map(image_names).collect()
}

fn launcher_pair(launcher: &str, client: &str) -> bool {
    let (Some(name), Some(other)) = (super::file_name(launcher), super::file_name(client)) else {
        return false;
    };
    if !client_name(name).is_some_and(|expected| expected == other) {
        return false;
    }
    let Some(root) = Path::new(launcher).parent() else {
        return false;
    };
    let Some(dir) = Path::new(client).parent() else {
        return false;
    };
    let release = dir
        .file_name()
        .and_then(|part| part.to_str())
        .is_some_and(|part| {
            part == "bin"
                || part.strip_prefix("app-").is_some_and(|version| {
                    version.contains('.')
                        && version
                            .split('.')
                            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                })
        });
    dir == root || (release && dir.parent() == Some(root))
}

// These arguments are normalized absolute executable paths.
fn aliases(left: &str, right: &str) -> bool {
    match (dingtalk_root(left), dingtalk_root(right)) {
        (Some(a), Some(b)) => a == b,
        (None, None) => {
            (launcher_pair(left, right) || launcher_pair(right, left))
                && resident::same_product(left, right)
        }
        _ => false,
    }
}

pub(crate) fn runtime_alias(a: &str, b: &str) -> bool {
    if ![a, b].iter().any(|path| {
        ["launcher.exe", "dingtalk.exe"].iter().any(|suffix| {
            path.get(path.len().saturating_sub(suffix.len())..)
                .is_some_and(|end| end.eq_ignore_ascii_case(suffix))
        })
    }) {
        return false;
    }
    executable_key(a)
        .zip(executable_key(b))
        .is_some_and(|(left, right)| aliases(&left, &right))
}

pub(crate) fn same_image(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
        || executable_key(a)
            .zip(executable_key(b))
            .is_some_and(|(left, right)| left == right || aliases(&left, &right))
}

pub(super) fn contains_image(images: &HashSet<String>, path: &str) -> bool {
    let Some(path) = executable_key(path) else {
        return false;
    };
    images.contains(&path) || images.iter().any(|image| aliases(&path, image))
}

// Preserve a conflict at a given priority instead of choosing by enumeration order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Owner {
    #[default]
    Missing,
    Unique(usize),
    Ambiguous,
}

impl Owner {
    fn add(&mut self, index: usize) {
        match *self {
            Self::Missing => *self = Self::Unique(index),
            Self::Unique(existing) if existing != index => *self = Self::Ambiguous,
            _ => {}
        }
    }
}

// Rebuilt for each scan. Keys are identities, values are slots in the current
// snapshot, never persisted PIDs, handles, or rewritten launch commands.
#[derive(Default)]
pub(super) struct Owners {
    ids: HashMap<String, Owner>,
    images: HashMap<String, Owner>,
    by_name: HashMap<String, Vec<(String, usize)>>,
}

impl Owners {
    pub(super) fn insert(&mut self, index: usize, app: &App) {
        self.ids
            .entry(app.id.to_lowercase())
            .or_default()
            .add(index);
        let Some(path) = image(app).and_then(executable_key) else {
            return;
        };
        if let Some(launch) = pin_launch_image(app)
            && let Some(physical) = executable_key(&super::process_launch::physical_path(launch))
        {
            self.images.entry(physical).or_default().add(index);
        }
        self.images.entry(path.clone()).or_default().add(index);
        for name in image_names(&path) {
            self.by_name
                .entry(name)
                .or_default()
                .push((path.clone(), index));
        }
    }

    pub(super) fn running_slots(&self, paths: &HashSet<String>) -> HashSet<usize> {
        paths
            .iter()
            .filter_map(|path| match self.for_image(path) {
                Owner::Unique(index) => Some(index),
                _ => None,
            })
            .collect()
    }

    pub(super) fn for_image(&self, path: &str) -> Owner {
        let Some(path) = executable_key(path) else {
            return Owner::Missing;
        };
        if let Some(&owner) = self.images.get(&path) {
            return owner;
        }
        let mut owner = Owner::Missing;
        let Some(name) = super::file_name(&path) else {
            return owner;
        };
        let client = client_name(name);
        for (pin, index) in [Some(name), client.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(|name| self.by_name.get(name))
            .flatten()
        {
            if aliases(pin, &path) {
                owner.add(*index);
            }
        }
        owner
    }

    pub(super) fn for_window(&self, window: &OpenWindow) -> Owner {
        if let Some(owner) = window
            .app_id
            .as_ref()
            .and_then(|id| self.ids.get(&id.to_lowercase()))
        {
            return *owner;
        }
        if let Some(host) = window.host_image.as_deref() {
            let owner = self.for_image(host);
            if owner != Owner::Missing {
                return owner;
            }
        }
        if let Some(path) = window.image.as_deref() {
            if super::file_name(path).is_some_and(|name| name.eq_ignore_ascii_case("explorer.exe"))
                && let Some(owner) = self.ids.get("microsoft.windows.explorer")
            {
                return *owner;
            }
            return self.for_image(path);
        }
        Owner::Missing
    }
}

pub(crate) fn same_app_pin(a: &App, b: &App) -> bool {
    if a.id.eq_ignore_ascii_case(&b.id) {
        return true;
    }
    let Some((left, right)) = image(a).zip(image(b)) else {
        return false;
    };
    if left.eq_ignore_ascii_case(right) || !runtime_alias(left, right) {
        return false;
    }
    // Keep explicit shortcut arguments and account-specific tray commands independent.
    [a, b].iter().all(|app| {
        !app.id.starts_with(PIN_PREFIX)
            && match LaunchEntry::parse(&app.launch_item) {
                LaunchEntry::Registered(_) => true,
                LaunchEntry::Command(path) => absolute_executable(path),
                LaunchEntry::Packaged(_) => false,
            }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{Background, Indicator, tiles_from_snapshot};
    use windows::Win32::{
        Foundation::HWND,
        System::{
            Com::CoCreateGuid,
            WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
        },
    };

    fn pin(id: &str, path: &str) -> App {
        let mut app = App::new(id, "Example", &format!(r"shell:AppsFolder\{id}"));
        app.image_path = Some(path.into());
        app
    }

    fn window(id: Option<&str>, path: &str) -> OpenWindow {
        OpenWindow {
            handle: HWND::default(),
            owner: 12,
            app_process: 12,
            title: "Example".into(),
            app_id: id.map(str::to_owned),
            image: Some(path.into()),
            host_image: None,
        }
    }

    #[test]
    fn explicit_ids_win_over_shared_images_in_either_pin_order() {
        let exe = r"C:\Apps\Browser\browser.exe";
        let a = pin("Profile.A", exe);
        let b = pin("Profile.B", exe);
        let background = Background {
            paths: HashSet::from([exe.to_lowercase()]),
            wallpaper: None,
        };
        for pins in [[a.clone(), b.clone()], [b.clone(), a.clone()]] {
            assert!(independent_command(&a, &pins));
            let tiles =
                tiles_from_snapshot(&pins, vec![window(Some("profile.b"), exe)], &background);
            assert_eq!(tiles.len(), 4);
            let find = |id: &str| tiles.iter().find(|tile| tile.app.id == id).unwrap();
            assert_eq!(find("Profile.B").windows.len(), 1);
            assert_eq!(find("Profile.A").indicator, Indicator::Closed);
            let unknown = tiles_from_snapshot(&pins, vec![window(None, exe)], &background);
            assert!(
                unknown[1..=2]
                    .iter()
                    .all(|tile| tile.indicator == Indicator::Closed)
            );
            assert_eq!(unknown[3].windows.len(), 1);
        }
    }

    #[test]
    fn command_identity_survives_shared_shortcuts_and_legacy_pins() {
        assert_eq!(
            LaunchEntry::parse(r"shell:appsfolder\C:\Foo.exe"),
            LaunchEntry::Command(r"C:\Foo.exe")
        );
        assert_eq!(
            LaunchEntry::parse(r"shell:AppsFolder\Foo.App"),
            LaunchEntry::Registered("Foo.App")
        );
        assert_eq!(
            LaunchEntry::parse(r"shell:AppsFolder\Foo_123!App"),
            LaunchEntry::Packaged("Foo_123!App")
        );
        let shortcut = App::new("shortcut:work", "Work", r"C:\Work.lnk");
        assert!(independent_command(&shortcut, &[]));
        assert!(!independent_command(&pin("App", r"C:\App.exe"), &[]));
        assert!(same_image(r"\\?\C:\Apps\Foo.exe", "c:/apps/foo.EXE"));
        assert!(same_image(
            r"\\?\UNC\Server\App\Foo.exe",
            r"\\server\app\foo.exe"
        ));
        assert!(!same_image(r"C:\Apps\Foo.exe", r"D:\Apps\Foo.exe"));
    }

    #[test]
    fn verified_launcher_handoff_works_without_a_product_specific_rule() {
        let tmp = std::env::temp_dir().join(format!(
            "pudding-identity-{:x}",
            unsafe { CoCreateGuid() }.unwrap().to_u128()
        ));
        let source = Path::new(&std::env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe");
        let fixture = |name: &str| {
            let path = tmp.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::copy(&source, &path).unwrap();
            path.to_string_lossy().into_owned()
        };
        let launcher = fixture(r"Example\ExampleLauncher.exe");
        let client = fixture(r"Example\app-1.2.3\Example.exe");
        let helper = fixture(r"Example\bin\ExampleHelper.exe");
        let other = fixture(r"Other\Example.exe");
        let unverified = tmp.join(r"Example\Example.exe");
        std::fs::write(&unverified, b"no version metadata").unwrap();
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.unwrap();
        let pin = pin("Example.Starter", &launcher);
        let mut owners = Owners::default();
        owners.insert(1, &pin);
        let visible = tiles_from_snapshot(
            std::slice::from_ref(&pin),
            vec![window(Some("Example.Client"), &client)],
            &Background::default(),
        );
        let hidden = tiles_from_snapshot(
            std::slice::from_ref(&pin),
            vec![],
            &Background {
                paths: HashSet::from([client.clone()]),
                wallpaper: None,
            },
        );
        assert_eq!(visible.len(), 3);
        assert_eq!(visible[1].app.launch_item, pin.launch_item);
        assert_eq!(hidden[1].indicator, Indicator::Background);
        assert!(super::super::matches_window(&pin, &visible[1].windows[0]));
        assert!(candidate(
            &process_names([launcher.as_str()]),
            "example.exe"
        ));
        for unrelated in [
            helper.as_str(),
            other.as_str(),
            unverified.to_str().unwrap(),
        ] {
            assert_eq!(owners.for_image(unrelated), Owner::Missing);
        }
        unsafe { RoUninitialize() };
        std::fs::remove_dir_all(tmp).unwrap();
    }
}
