use crate::shell_actions;
use std::collections::HashSet;
use windows::{
    Win32::{
        Foundation::HWND,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            Variant::VARIANT,
        },
        UI::{Accessibility::*, WindowsAndMessaging::FindWindowW},
    },
    core::{Interface, w},
};

fn with_automation<T>(f: impl FnOnce(&IUIAutomation) -> Option<T>) -> Option<T> {
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = (|| {
        let automation: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok()?;
        if let Ok(timed) = automation.cast::<IUIAutomation2>() {
            let _ = unsafe { timed.SetConnectionTimeout(200) };
            let _ = unsafe { timed.SetTransactionTimeout(200) };
        }
        f(&automation)
    })();
    if initialized {
        unsafe { CoUninitialize() };
    }
    result
}

fn tray_roots() -> Vec<HWND> {
    let mut roots = Vec::new();
    for class in [
        w!("Shell_TrayWnd"),
        w!("TopLevelWindowForOverflowXamlIsland"),
        w!("NotifyIconOverflowWindow"),
    ] {
        if let Ok(hwnd) = unsafe { FindWindowW(class, None) }
            && !hwnd.0.is_null()
        {
            roots.push(hwnd);
        }
    }
    roots
}

pub fn list_icons() -> Vec<String> {
    with_automation(|automation| {
        let condition = unsafe {
            automation.CreatePropertyCondition(
                UIA_AutomationIdPropertyId,
                &VARIANT::from("NotifyItemIcon"),
            )
        }
        .ok()?;
        let mut seen = HashSet::new();
        let mut names = Vec::new();
        for hwnd in tray_roots() {
            let Ok(root) = (unsafe { automation.ElementFromHandle(hwnd) }) else {
                continue;
            };
            let Ok(elements) = (unsafe { root.FindAll(TreeScope_Descendants, &condition) }) else {
                continue;
            };
            let count = unsafe { elements.Length() }.unwrap_or(0);
            for index in 0..count {
                let Ok(item) = (unsafe { elements.GetElement(index) }) else {
                    continue;
                };
                if unsafe { item.CurrentIsEnabled() }.is_ok_and(|enabled| !enabled.as_bool()) {
                    continue;
                }
                let Ok(name) = (unsafe { item.CurrentName() }) else {
                    continue;
                };
                let label = name.to_string();
                let trimmed = label.trim();
                if !trimmed.is_empty() && seen.insert(trimmed.to_lowercase()) {
                    names.push(trimmed.to_string());
                }
            }
        }
        Some(names)
    })
    .unwrap_or_default()
}

pub fn invoke_icon(target: &str) -> bool {
    with_automation(|automation| {
        let condition = unsafe {
            automation.CreatePropertyCondition(
                UIA_AutomationIdPropertyId,
                &VARIANT::from("NotifyItemIcon"),
            )
        }
        .ok()?;
        for hwnd in tray_roots() {
            let Ok(root) = (unsafe { automation.ElementFromHandle(hwnd) }) else {
                continue;
            };
            let Ok(elements) = (unsafe { root.FindAll(TreeScope_Descendants, &condition) }) else {
                continue;
            };
            let count = unsafe { elements.Length() }.unwrap_or(0);
            for index in 0..count {
                let Ok(item) = (unsafe { elements.GetElement(index) }) else {
                    continue;
                };
                let Ok(name) = (unsafe { item.CurrentName() }) else {
                    continue;
                };
                if name.to_string().trim().eq_ignore_ascii_case(target) {
                    if let Ok(pattern) =
                        unsafe { item.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) }
                    {
                        return Some(unsafe { pattern.Invoke() }.is_ok());
                    }
                }
            }
        }
        Some(false)
    })
    .unwrap_or(false)
}

pub fn open_native_overflow() -> bool {
    let invoked = with_automation(|automation| {
        let hwnd = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()?;
        let root = unsafe { automation.ElementFromHandle(hwnd) }.ok()?;
        for id in ["SystemTrayIcon", "NotifyIconOverflowButton"] {
            let Ok(condition) = (unsafe {
                automation.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(id))
            }) else {
                continue;
            };
            let Ok(elements) = (unsafe { root.FindAll(TreeScope_Descendants, &condition) }) else {
                continue;
            };
            let count = unsafe { elements.Length() }.unwrap_or(0);
            for index in 0..count {
                let Ok(item) = (unsafe { elements.GetElement(index) }) else {
                    continue;
                };
                let Ok(name) = (unsafe { item.CurrentName() }) else {
                    continue;
                };
                let label = name.to_string();
                let is_chevron = id == "NotifyIconOverflowButton"
                    || label.contains("隐藏的图标")
                    || label.to_ascii_lowercase().contains("hidden icons");
                if is_chevron
                    && let Ok(pattern) = unsafe {
                        item.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                    }
                {
                    return Some(unsafe { pattern.Invoke() }.is_ok());
                }
            }
        }
        Some(false)
    })
    .unwrap_or(false);
    invoked || shell_actions::windows_shortcut(b'B'.into())
}
