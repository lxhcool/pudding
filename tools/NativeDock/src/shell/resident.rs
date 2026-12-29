use super::{
    App,
    identity::{dingtalk_root, image, is_resident, runtime_alias, same_app_pin},
    shell_item_string,
};
use crate::tray_overflow::PIN_PREFIX;
use std::{
    collections::HashMap,
    path::Path,
    sync::{LazyLock, Mutex},
};
use windows::{
    Win32::{
        Foundation::PROPERTYKEY,
        UI::Shell::{IShellItem2, SHCreateItemFromParsingName},
    },
    core::{GUID, HSTRING},
};

// Windows file properties System.Software.ProductName and System.Company.
const PRODUCT: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x0cef7d53_fa64_11d1_a203_0000f81fedee),
    pid: 7,
};
const COMPANY: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xd5cdd502_2e9c_101b_9397_08002b2cf9ae),
    pid: 15,
};
type Product = (String, String);
static PRODUCTS: LazyLock<Mutex<HashMap<String, Option<Product>>>> =
    LazyLock::new(Default::default);

pub(super) fn product(path: &str) -> Option<Product> {
    if let Some(value) = PRODUCTS.lock().ok()?.get(path) {
        return value.clone();
    }
    let item: IShellItem2 = unsafe {
        SHCreateItemFromParsingName(
            &HSTRING::from(path),
            None::<&windows::Win32::System::Com::IBindCtx>,
        )
    }
    .ok()?;
    let value = shell_item_string(&item, &PRODUCT)
        .zip(shell_item_string(&item, &COMPANY))
        .filter(|(p, c)| !p.trim().is_empty() && !c.trim().is_empty());
    let mut cache = PRODUCTS.lock().ok()?;
    if cache.len() >= 256 {
        cache.clear();
    }
    cache.insert(path.to_owned(), value.clone());
    value
}

pub(crate) fn same_install(a: &str, b: &str) -> bool {
    if a.eq_ignore_ascii_case(b) {
        return true;
    }
    // Do not let product metadata override an explicit client boundary.
    if dingtalk_root(a).is_some() || dingtalk_root(b).is_some() {
        return runtime_alias(a, b);
    }
    same_product(a, b)
}

pub(super) fn same_product(a: &str, b: &str) -> bool {
    let a = a.to_lowercase();
    let b = b.to_lowercase();
    let (Some(left), Some(right)) = (Path::new(&a).parent(), Path::new(&b).parent()) else {
        return false;
    };
    let root = if right.starts_with(left) {
        left
    } else if left.starts_with(right) {
        right
    } else {
        return false;
    };
    // Shared system/install directories contain independent programs with identical publisher metadata.
    if root.parent().is_none()
        || [
            "SystemRoot",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "LocalAppData",
            "ProgramData",
        ]
        .iter()
        .any(|&key| {
            std::env::var_os(key).is_some_and(|v| {
                let p = v.to_string_lossy().to_lowercase();
                root == Path::new(&p) || (key == "SystemRoot" && root.starts_with(&p))
            })
        })
    {
        return false;
    }
    product(&a).is_some_and(|p| product(&b).as_ref() == Some(&p))
}

pub(crate) fn same_pin(a: &App, b: &App) -> bool {
    if same_app_pin(a, b) {
        return true;
    }
    // Distinct tray commands can belong to separate accounts in the same executable.
    if !(is_resident(a) || is_resident(b))
        || (a.id.starts_with(PIN_PREFIX) && b.id.starts_with(PIN_PREFIX))
        || [a, b]
            .iter()
            .any(|app| app.launch_item.starts_with(PIN_PREFIX))
    {
        return false;
    }
    image(a)
        .zip(image(b))
        .is_some_and(|(a, b)| same_install(a, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::{
        Com::CoCreateGuid,
        WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
    };

    #[test]
    fn launcher_aliases_require_known_images_and_the_same_installation() {
        let launcher = r"D:\Apps\DingDing\DingtalkLauncher.exe";
        let pin = App::new("launcher", "钉钉", launcher);
        for path in [
            r"d:\apps\dingding\MAIN\Current\DingTalk.exe",
            r"D:\Apps\DingDing\main\current_new\DingTalk.exe",
            r"D:\Apps\DingDing\8.2.13.260209001\DingTalk.exe",
            r"D:\Apps\DingDing\DingTalk.exe",
        ] {
            let client = App::new(path, "DingTalk", path);
            assert!(same_pin(&pin, &client));
            assert!(same_app_pin(&client, &pin));
        }
        for path in [
            r"E:\Apps\DingDing\main\current\DingTalk.exe",
            r"D:\Apps\DingDing\Other\DingTalk.exe",
            r"D:\Apps\DingDing\main\current\DingTalkHelper.exe",
            r"D:\Apps\DingDing\Updater.exe",
            "DingTalk.exe",
        ] {
            assert!(!runtime_alias(launcher, path));
            assert!(!same_pin(&pin, &App::new(path, "钉钉", path)));
        }
        let mut shortcut = App::new("profile", "钉钉", r"D:\Work.lnk");
        shortcut.image_path = Some(r"D:\Apps\DingDing\main\current\DingTalk.exe".into());
        assert!(!same_pin(&pin, &shortcut));
    }

    #[test]
    fn matches_separate_binaries_of_one_product_only_within_its_install() {
        let temp = std::env::temp_dir().join(format!(
            "pudding-resident-{:x}",
            unsafe { CoCreateGuid() }.unwrap().to_u128()
        ));
        let main = temp.join("Example").join("player.exe");
        let ui = temp.join("Example").join("bin").join("settings.exe");
        let separate = temp.join("Other").join("settings.exe");
        let source = Path::new(&std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("cmd.exe");
        for file in [&main, &ui, &separate] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::copy(&source, file).unwrap();
        }
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.unwrap();
        let matched = same_install(main.to_str().unwrap(), ui.to_str().unwrap());
        let unrelated = same_install(main.to_str().unwrap(), separate.to_str().unwrap());
        unsafe { RoUninitialize() };
        std::fs::remove_dir_all(temp).unwrap();
        assert!(matched);
        assert!(!unrelated);
    }
}
