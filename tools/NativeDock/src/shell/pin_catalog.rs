use super::{APP_ID, App, background_apps, installed_apps, shell_item_string};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, PROPERTYKEY},
        Storage::Packaging::Appx::{
            GetStagedPackageOrigin, GetStagedPackagePathByFullName, PackageOrigin,
            PackageOrigin_Inbox,
        },
        System::{
            ApplicationInstallationAndServicing::SfcIsFileProtected,
            Com::{
                CoTaskMemFree, IBindCtx,
                StructuredStorage::{
                    PropVariantClear, PropVariantGetElementCount, PropVariantToBuffer,
                },
            },
        },
        UI::Shell::{
            FOLDERID_CommonStartup, FOLDERID_Desktop, FOLDERID_PublicDesktop, FOLDERID_Startup,
            IShellItem2, KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderPath,
            SHGetNameFromIDList, SIGDN_FILESYSPATH,
        },
    },
    core::{GUID, HSTRING, PWSTR},
};

const PACKAGE_FULL_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: APP_ID.fmtid,
    pid: 21,
};

const LINK_ARGUMENTS: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x436f2667_14e2_4feb_b30a_146c53b5b674),
    pid: 100,
};

fn application_shortcut(app: &App, item: Option<&IShellItem2>) -> bool {
    let path = app.image_path.as_deref().unwrap_or(&app.id);
    let args = || {
        item.and_then(|i| shell_item_string(i, &LINK_ARGUMENTS))
            .unwrap_or_default()
    };
    is_app_launcher(path, &app.name, args)
}

fn is_app_launcher(path: &str, name: &str, arguments: impl FnOnce() -> String) -> bool {
    let lower = path.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return false;
    }
    let path = Path::new(&lower);
    if matches!(
        path.extension().and_then(|s| s.to_str()),
        Some("chm" | "hlp" | "txt" | "md" | "pdf" | "htm" | "html" | "rtf" | "url")
    ) {
        return false;
    }
    let file = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let label = name.to_lowercase();
    if [
        ("bugreporttool", " bug report tool"),
        ("installmanager", " install manager"),
        ("crashreporter", " crash reporter"),
    ]
    .iter()
    .any(|(file_suffix, title_suffix)| stem.ends_with(file_suffix) && label.ends_with(title_suffix))
    {
        return false;
    }
    if matches!(file, "uninstall.exe" | "uninst.exe")
        || stem.starts_with("uninstall_")
        || stem.ends_with("卸载")
        || stem
            .strip_prefix("unins")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
    {
        return false;
    }
    if path.extension().is_none_or(|e| e != "exe") {
        return true;
    }
    // A launcher can share its executable with an updater or other feature.
    // Inspect its shortcut arguments before rejecting the user-facing entry.
    let args = arguments().to_lowercase();
    let internal = args.split_whitespace().any(|arg| {
        let arg = arg.trim_matches('"');
        matches!(
            arg,
            "--uninstall"
                | "/uninstall"
                | "-uninstall"
                | "--check-for-updates"
                | "--squirrel-updated"
                | "--type=renderer"
                | "--type=gpu-process"
                | "--type=utility"
                | "--show-help"
                | "--release-notes"
        ) || (matches!(file, "repair.exe" | "msiexec.exe") && matches!(arg, "-u" | "/x"))
            || (file == "wetype_update.exe"
                && (arg == "-showfiletransfer" || arg.starts_with("wetype://voicerecorder")))
    });
    !internal
        && !(args.is_empty() && name.eq_ignore_ascii_case(stem) && is_component_executable(stem))
}

pub fn background_choices() -> Vec<App> {
    background_apps(&PinCatalog::read(&[]).apps)
}

pub(super) fn background_entries(
    registered: &[App],
    running: &HashSet<String>,
) -> Vec<App> {
    let mut owners = super::identity::Owners::default();
    for (index, app) in registered.iter().enumerate() {
        owners.insert(index, app);
    }
    let slots = owners.running_slots(running);
    registered
        .iter()
        .enumerate()
        .filter_map(|(index, app)| slots.contains(&index).then_some(app))
        .cloned()
        .map(|mut app| {
            app.background = true;
            app
        })
        .collect()
}

// A tray record identifies a notification owner, not an application launcher.
// Portable apps can also expose a real shortcut on the desktop or in Startup.
fn portable_launchers() -> Vec<App> {
    let tray: HashSet<_> = crate::tray_overflow::registry_tray_paths()
        .into_iter()
        .map(|(_, path)| path.to_lowercase())
        .collect();
    let mut result = Vec::new();
    for folder in [
        FOLDERID_Desktop,
        FOLDERID_PublicDesktop,
        FOLDERID_Startup,
        FOLDERID_CommonStartup,
    ] {
        let Ok(path) = (unsafe { SHGetKnownFolderPath(&folder, KF_FLAG_DEFAULT, None) }) else {
            continue;
        };
        let folder = unsafe { path.to_string() };
        unsafe { CoTaskMemFree(Some(path.0.cast())) };
        let Some(files) = folder.ok().and_then(|p| std::fs::read_dir(p).ok()) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            {
                continue;
            }
            let (Some(source), Some(name)) =
                (path.to_str(), path.file_stem().and_then(|s| s.to_str()))
            else {
                continue;
            };
            let Ok(item) = (unsafe {
                SHCreateItemFromParsingName::<_, _, IShellItem2>(
                    &HSTRING::from(source),
                    None::<&IBindCtx>,
                )
            }) else {
                continue;
            };
            let Some(target) = shell_item_string(&item, &super::LINK_TARGET)
                .filter(|p| tray.contains(&p.to_lowercase()))
            else {
                continue;
            };
            let mut app = App::new(&target, name, source);
            app.image_path = Some(target);
            app.background = true;
            if application_shortcut(&app, Some(&item)) {
                result.push(app)
            }
        }
    }
    result
}

// Explorer publishes the actual .lnk or .url as a serialized PIDL.
pub(super) fn best_shortcut(item: &IShellItem2) -> Option<String> {
    let key = PROPERTYKEY {
        fmtid: APP_ID.fmtid,
        pid: 10,
    };
    unsafe {
        let mut value = item.GetProperty(&key).ok()?;
        let count = PropVariantGetElementCount(&value);
        let mut bytes = vec![0u8; count.min(65536) as usize];
        let copied = (2..=65536).contains(&count)
            && PropVariantToBuffer(&value, bytes.as_mut_ptr().cast(), count).is_ok();
        let _ = PropVariantClear(&mut value);
        if !copied {
            return None;
        }
        let mut rest = bytes.as_slice();
        while let [a, b, ..] = rest {
            let n = u16::from_le_bytes([*a, *b]) as usize;
            if n == 0 && rest.len() == 2 {
                let path = SHGetNameFromIDList(bytes.as_ptr().cast(), SIGDN_FILESYSPATH).ok()?;
                let result = path.to_string().ok();
                CoTaskMemFree(Some(path.0.cast()));
                return result;
            }
            if n < 2 {
                break;
            }
            rest = rest.get(n..)?;
        }
        None
    }
}

fn product_folder<'a>(app: &App, shortcut: &'a str) -> Option<(&'a str, PathBuf)> {
    let product = Path::new(shortcut).parent()?.file_name()?.to_str()?;
    let name = app.name.to_lowercase();
    let prefix = product.to_lowercase();
    // A vendor folder alone can contain several independent products.
    let suffix = name.strip_prefix(&prefix)?;
    if !(suffix.is_empty() || suffix.starts_with([' ', '-', '：', ':'])) {
        return None;
    }
    let exe = Path::new(app.image_path.as_deref()?);
    let installation = exe.parent()?.ancestors().find(|dir| {
        dir.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(product))
    })?;
    Some((product, installation.to_path_buf()))
}

fn group_launchers(
    apps: Vec<App>,
    shortcuts: &HashMap<String, String>,
    pins: &[App],
    file_product: impl Fn(&str) -> Option<(String, String)>,
) -> Vec<App> {
    let mut groups = HashMap::<(PathBuf, String), (String, Vec<usize>)>::new();
    for (i, app) in apps.iter().enumerate() {
        if let Some((name, root)) = shortcuts
            .get(&app.id)
            .and_then(|path| product_folder(app, path))
            && let Some((product, publisher)) = app.image_path.as_deref().and_then(&file_product)
            && product.eq_ignore_ascii_case(name)
        {
            groups
                .entry((
                    PathBuf::from(root.to_string_lossy().to_lowercase()),
                    publisher.to_lowercase(),
                ))
                .or_insert_with(|| (name.to_string(), Vec::new()))
                .1
                .push(i);
        }
    }
    let mut apps: Vec<_> = apps.into_iter().map(Some).collect();
    for (name, indices) in groups
        .into_values()
        .filter(|(_, entries)| entries.len() > 1)
    {
        // Prefer a user's existing launcher, then the main entry, then a
        // top-level launcher. Original shell order breaks ties (e.g. Git Bash).
        let winner = *indices
            .iter()
            .min_by_key(|&&i| {
                let app = apps[i].as_ref().unwrap();
                (
                    pins.iter()
                        .position(|p| p.id.eq_ignore_ascii_case(&app.id))
                        .unwrap_or(usize::MAX),
                    !app.name.eq_ignore_ascii_case(&name),
                    Path::new(app.image_path.as_deref().unwrap_or(""))
                        .components()
                        .count(),
                )
            })
            .unwrap();
        for i in indices {
            if i == winner {
                apps[i].as_mut().unwrap().name = name.clone();
            } else {
                apps[i] = None;
            }
        }
    }
    apps.into_iter().flatten().collect()
}
fn is_component_executable(stem: &str) -> bool {
    let name = stem.to_ascii_lowercase();
    [
        "renderer",
        "crashpad_handler",
        "crashreporter",
        "miniloader",
        "updater",
        "_update",
        "_service",
        "_helper",
        "webhelper",
    ]
    .iter()
    .any(|suffix| name.ends_with(suffix))
}

pub(super) fn package_logo(item: &IShellItem2) -> Option<String> {
    let root = PathBuf::from(shell_item_string(
        item,
        &PROPERTYKEY {
            fmtid: APP_ID.fmtid,
            pid: 15,
        },
    )?);
    let relative = shell_item_string(
        item,
        &PROPERTYKEY {
            fmtid: GUID::from_u128(0x86d40b4d_9069_443c_819a_2a54090dccec),
            pid: 2,
        },
    )?;
    let relative = Path::new(&relative);
    if !relative
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    let base = root.join(relative);
    let stem = base.file_stem()?.to_str()?;
    [
        "targetsize-256_altform-unplated",
        "targetsize-128_altform-unplated",
        "targetsize-96_altform-unplated",
        "targetsize-80_altform-unplated",
        "targetsize-72_altform-unplated",
        "targetsize-64_altform-unplated",
        "targetsize-48_altform-unplated",
        "targetsize-256",
        "targetsize-128",
        "targetsize-96",
        "targetsize-80",
        "targetsize-72",
        "targetsize-64",
        "scale-400",
        "scale-300",
        "scale-200",
        "targetsize-48",
        "",
        "scale-100",
        "scale-125",
        "scale-150",
    ]
    .into_iter()
    .map(|variant| {
        if variant.is_empty() {
            base.clone()
        } else {
            base.with_file_name(format!("{stem}.{variant}.png"))
        }
    })
    .find(|file| file.is_file())
    .and_then(|file| file.into_os_string().into_string().ok())
}

// Store updates can change an inbox application's reported origin to Store.
// Match the package name and publisher together, never the displayed name.
fn windows_app_id(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    if let Some((family, _)) = id.split_once('!') {
        let Some(name) = family.strip_suffix("_8wekyb3d8bbwe") else {
            return false;
        };
        return matches!(
            name,
            "microsoft.windowscalculator"
                | "microsoft.windowsnotepad"
                | "microsoft.paint"
                | "microsoft.screensketch"
                | "microsoft.windowsterminal"
                | "microsoft.windowsalarms"
                | "microsoft.windowscamera"
                | "microsoft.windowssoundrecorder"
                | "microsoft.windowsstore"
                | "microsoft.sechealthui"
                | "microsoft.windows.photos"
                | "microsoft.zunemusic"
                | "microsoft.zunevideo"
                | "microsoft.windowsfeedbackhub"
                | "microsoft.gethelp"
                | "microsoft.getstarted"
                | "microsoft.yourphone"
                | "microsoft.windowsmaps"
                | "microsoft.microsoftstickynotes"
                | "microsoft.bingweather"
                | "microsoft.bingnews"
                | "microsoft.xboxgamingoverlay"
                | "microsoft.gamingapp"
                | "microsoft.microsoftsolitairecollection"
                | "microsoft.people"
                | "microsoft.windowscommunicationsapps"
                | "microsoft.windowsreadinglist"
                | "microsoft.todos"
                | "microsoft.windows.devhome"
        );
    }
    matches!(
        id.as_str(),
        "microsoft.windows.controlpanel"
            | "microsoft.windows.explorer"
            | "microsoft.windows.shell.rundialog"
            | "microsoft.windows.administrativetools"
            | "msedge"
    )
}

fn target(app: &App) -> Option<&str> {
    app.image_path
        .as_deref()
        .or_else(|| super::pin_launch_image(app))
}

fn package_root(full_name: &HSTRING) -> Option<PathBuf> {
    let mut length = 0;
    unsafe {
        if GetStagedPackagePathByFullName(full_name, &mut length, None) != ERROR_INSUFFICIENT_BUFFER
        {
            return None;
        }
        let mut buffer = vec![0; length as usize];
        GetStagedPackagePathByFullName(full_name, &mut length, Some(PWSTR(buffer.as_mut_ptr())))
            .ok()
            .ok()?;
        Some(PathBuf::from(super::string(&buffer).to_lowercase()))
    }
}

#[derive(Clone, Default)]
pub struct PinCatalog {
    pub apps: Vec<App>,
    system_keys: HashSet<String>,
    shortcuts: HashMap<String, String>,
}

impl PinCatalog {
    pub fn read(pins: &[App]) -> Self {
        let mut catalog = Self::default();
        let mut system_roots = HashSet::new();
        let mut package_roots = HashSet::new();
        let apps = installed_apps(|app, item| {
            if !application_shortcut(app, item) {
                return false;
            }
            let package = item
                .filter(|_| app.id.contains('!'))
                .and_then(|i| shell_item_string(i, &PACKAGE_FULL_NAME))
                .map(HSTRING::from);
            let inbox = package.as_ref().is_some_and(|name| {
                let mut origin = PackageOrigin::default();
                unsafe {
                    GetStagedPackageOrigin(name, &mut origin) == ERROR_SUCCESS
                        && origin == PackageOrigin_Inbox
                }
            });
            let system = catalog.classify(app, inbox, &system_roots);
            if let Some(root) = package.as_ref().and_then(package_root) {
                if system {
                    system_roots.insert(root.clone());
                }
                package_roots.insert(root);
            }
            if let Some(source) = item.and_then(|i| {
                if package.is_some() {
                    package_logo(i)
                } else {
                    best_shortcut(i)
                }
            }) {
                catalog.shortcuts.insert(app.id.clone(), source);
            }
            true
        });
        let mut seen: HashSet<_> = apps.iter().map(|app| app.id.to_lowercase()).collect();
        let mut images: HashSet<_> = apps
            .iter()
            .filter_map(target)
            .map(str::to_lowercase)
            .collect();
        let mut apps = group_launchers(apps, &catalog.shortcuts, pins, super::resident::product);
        for app in portable_launchers() {
            let image = app.id.to_lowercase();
            if !Path::new(&image)
                .ancestors()
                .any(|dir| package_roots.contains(dir))
                && images.insert(image.clone())
                && seen.insert(image)
            {
                catalog.classify(&app, false, &system_roots);
                apps.push(app);
            }
        }
        for pin in pins {
            if !seen.contains(&pin.id.to_lowercase()) {
                catalog.classify(pin, false, &system_roots);
            }
        }
        catalog.apps = apps;
        catalog
    }

    pub fn icon_source<'a>(&'a self, app: &'a App) -> &'a str {
        self.shortcuts
            .get(&app.id)
            .map(String::as_str)
            .unwrap_or(&app.launch_item)
    }

    fn classify(&mut self, app: &App, inbox: bool, roots: &HashSet<PathBuf>) -> bool {
        let path = target(app);
        let system = inbox
            || windows_app_id(&app.id)
            || path.is_some_and(|p| {
                Path::new(p).is_absolute()
                    && (Path::new(&p.to_lowercase())
                        .ancestors()
                        .any(|a| roots.contains(a))
                        || unsafe {
                            SfcIsFileProtected(HANDLE::default(), &HSTRING::from(p)).as_bool()
                        })
            });
        if system {
            self.system_keys.insert(app.id.to_lowercase());
            if let Some(path) = path {
                self.system_keys.insert(path.to_lowercase());
            }
        }
        system
    }

    pub fn is_system(&self, app: &App) -> bool {
        self.system_keys.contains(&app.id.to_lowercase())
            || target(app).is_some_and(|p| self.system_keys.contains(&p.to_lowercase()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_process_needs_a_registered_launcher_or_tray_icon() {
        let root = r"C:\WeType\wetype_update.exe";
        let mut main = App::new(
            "WeType.Settings",
            "微信输入法",
            r"shell:AppsFolder\WeType.Settings",
        );
        main.image_path = Some(root.into());
        let tray_path = r"D:\Portable\Snipaste.exe";
        let running = [
            root,
            r"C:\WeType\wetype_renderer.exe",
            r"C:\WeType\wetype_server.exe",
            r"C:\WebExperience\Widgets.exe",
            r"C:\WebExperience\WidgetService.exe",
            tray_path,
        ]
        .into_iter()
        .map(str::to_lowercase)
        .collect();
        let mut portable = App::new(tray_path, "Snipaste", r"D:\Startup\Snipaste.lnk");
        portable.image_path = Some(tray_path.into());
        let result = background_entries(&[main.clone(), portable], &running);
        assert_eq!(result.len(), 2);
        assert!(
            result
                .iter()
                .any(|a| a.id == main.id && a.launch_item == main.launch_item)
        );
        assert!(
            result
                .iter()
                .any(|a| a.name == "Snipaste" && a.image_path.as_deref() == Some(tray_path))
        );
    }

    #[test]
    fn secondary_shortcuts_do_not_hide_the_main_ime_or_independent_apps() {
        let entry = |path, args: &str| is_app_launcher(path, "测试", || args.into());
        let wetype = r"C:\Apps\WeType\wetype_update.exe";
        assert!(entry(wetype, "-showsetting"));
        assert!(!entry(wetype, "-showfiletransfer"));
        assert!(!entry(wetype, r#"-url "wetype://voiceRecorder""#));
        assert!(!entry(r"C:\Apps\Uninstall.exe", ""));
        assert!(!entry(r"C:\Apps\Repair.exe", "-u"));
        assert!(!entry(r"C:\7-Zip\7-zip.chm", ""));
        assert!(entry("steam://rungameid/1296830", ""));
        assert!(entry(r"C:\Tools\DatabaseServer.exe", ""));
        assert!(!entry(r"C:\Suite\Suite.exe", "--uninstall"));
        assert!(!entry(r"C:\Suite\Suite.exe", "--type=renderer"));
        assert!(!entry("https://vendor.example/manual", ""));
        assert!(entry(r"C:\Browser\chrome_proxy.exe", "--app-id=abc"));
    }

    #[test]
    fn product_entries_share_both_menu_folder_and_installation_and_retain_the_launch_id() {
        let make = |name: &str, id: &str, path: &str| {
            let mut app = App::new(id, name, &format!("shell:AppsFolder\\{id}"));
            app.image_path = Some(path.into());
            app
        };
        let apps = vec![
            make("Tool Bash", "bash", r"D:\Apps\Tool\bash.exe"),
            make("Tool CMD", "cmd", r"D:\Apps\Tool\cmd.exe"),
            make("Tool GUI", "gui", r"D:\Apps\Tool\bin\gui.exe"),
            make("Tool Other", "other", r"D:\Other\other.exe"),
            make("Unrelated", "separate", r"D:\Apps\Tool\separate.exe"),
        ];
        let shortcuts = apps
            .iter()
            .map(|a| (a.id.clone(), format!(r"C:\Programs\Tool\{}.lnk", a.name)))
            .collect();
        let product = |_: &str| Some(("Tool".to_string(), "Example Corp".to_string()));
        let grouped = group_launchers(apps.clone(), &shortcuts, &[], product);
        assert_eq!(
            grouped
                .iter()
                .map(|a| (a.name.as_str(), a.id.as_str()))
                .collect::<Vec<_>>(),
            [
                ("Tool", "bash"),
                ("Tool Other", "other"),
                ("Unrelated", "separate")
            ]
        );
        let existing = group_launchers(apps.clone(), &shortcuts, &apps[2..3], product);
        assert_eq!(existing[0].id, "gui");
        assert_eq!(existing[0].launch_item, apps[2].launch_item);
    }

    #[test]
    fn store_updates_keep_windows_tools_separate_from_user_installed_apps() {
        assert!(windows_app_id(
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"
        ));
        assert!(windows_app_id("Microsoft.Windows.Explorer"));
        for id in [
            "Microsoft.AutoGenerated.{123}",
            "Microsoft.VisualStudioCode",
            "OpenAI.Codex_2p2nqsd0c76g0!App",
            "Microsoft.WindowsCalculator_other!App",
            "Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe!App",
        ] {
            assert!(!windows_app_id(id), "{id}");
        }
    }
}
