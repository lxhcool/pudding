use crate::shell::{self, Tile};
use std::collections::HashSet;
use windows::{
    Win32::{
        Foundation::PROPERTYKEY,
        System::Com::{
            CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree,
            StructuredStorage::{PropVariantClear, PropVariantToString},
        },
        UI::{
            Shell::{Common::IObjectArray, PropertiesSystem::IPropertyStore, *},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, PWSTR, interface},
};

const DESTINATIONS: GUID = GUID::from_u128(0x77f10cf0_3db5_4966_b520_b7c54fd35ed6);
const OBJECT_COLLECTION: GUID = GUID::from_u128(0x5632b1a4_e38a_400a_928a_d4cd63230295);
const TITLE: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9),
    pid: 2,
};

#[repr(C)]
struct Category {
    kind: i32,
    name: PWSTR,
    reserved: [u8; 48],
}

#[interface("507101cd-f6ad-46c8-8e20-eeb9e6bac47f")]
unsafe trait IDestinations: IUnknown {
    fn reserved0(&self) -> HRESULT;
    fn set_app_id(&self, app: PCWSTR) -> HRESULT;
    fn reserved2(&self) -> HRESULT;
    fn get_category_count(&self, count: *mut u32) -> HRESULT;
    fn get_category(&self, index: u32, flags: i32, category: *mut Category) -> HRESULT;
    fn reserved5(&self) -> HRESULT;
    fn get_destinations(
        &self,
        index: u32,
        iid: *const GUID,
        result: *mut *mut core::ffi::c_void,
    ) -> HRESULT;
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub title: String,
    pub target: String,
    pub args: String,
    pub directory: String,
    pub icon: Option<(String, i32)>,
}

impl Entry {
    pub fn open(&self) -> windows::core::Result<()> {
        shell::launch(
            &self.target,
            &self.args,
            &self.directory,
            "",
            SW_SHOWNORMAL.0,
        )
    }
}

pub type Group = (String, Vec<Entry>);

pub fn read(tile: &Tile) -> Vec<Group> {
    let mut tried = HashSet::new();
    let ids = tile
        .windows
        .iter()
        .filter_map(|window| window.app_id.as_deref())
        .chain([tile.app.id.as_str()]);
    for id in ids.filter(|id| !id.is_empty() && !id.contains(':')) {
        if tried.insert(id.to_lowercase()) {
            let groups = for_application(id);
            if !groups.is_empty() {
                return groups;
            }
        }
    }
    Vec::new()
}

fn for_application(id: &str) -> Vec<Group> {
    let id: Vec<_> = id.encode_utf16().chain([0]).collect();
    let mut groups = Vec::new();
    let mut tasks = Vec::new();
    unsafe {
        if let Ok(list) =
            CoCreateInstance::<_, IDestinations>(&DESTINATIONS, None, CLSCTX_INPROC_SERVER)
        {
            let mut count = 0;
            if list.set_app_id(PCWSTR(id.as_ptr())).is_ok()
                && list.get_category_count(&mut count).is_ok()
            {
                for index in 0..count.min(24) {
                    let mut category = Category {
                        kind: 0,
                        name: PWSTR::null(),
                        reserved: [0; 48],
                    };
                    let read = list.get_category(index, 1, &mut category);
                    if read.is_err() || !matches!(category.kind, 0 | 2) {
                        continue;
                    }
                    let name = if category.kind == 0 {
                        owned(category.name).and_then(resolve_name)
                    } else {
                        None
                    };
                    let mut raw = std::ptr::null_mut();
                    if list
                        .get_destinations(index, &OBJECT_COLLECTION, &mut raw)
                        .is_ok()
                        && !raw.is_null()
                    {
                        let object = IUnknown::from_raw(raw);
                        if let Ok(array) = object.cast::<IObjectArray>() {
                            let entries = read_entries(&array, category.kind == 2);
                            if category.kind == 2 {
                                tasks.extend(entries);
                            } else if !entries.is_empty()
                                && let Some(name) = name
                            {
                                groups.push((name, entries));
                            }
                        }
                    }
                }
            }
        }
        if !groups
            .iter()
            .any(|(name, _)| matches!(name.as_str(), "最近" | "常用"))
            && let Ok(list) = CoCreateInstance::<_, IApplicationDocumentLists>(
                &ApplicationDocumentLists,
                None,
                CLSCTX_INPROC_SERVER,
            )
            && list.SetAppID(PCWSTR(id.as_ptr())).is_ok()
        {
            for (kind, label) in [(ADLT_RECENT, "最近"), (ADLT_FREQUENT, "常用")] {
                if let Ok(array) = list.GetList::<IObjectArray>(kind, 12) {
                    let entries = read_entries(&array, false);
                    if !entries.is_empty() {
                        groups.insert(0, (label.into(), entries));
                        break;
                    }
                }
            }
        }
    }
    if !tasks.is_empty() {
        groups.push(("任务".into(), tasks));
    }
    groups
}

fn read_entries(array: &IObjectArray, task: bool) -> Vec<Entry> {
    (0..unsafe { array.GetCount() }.unwrap_or(0).min(32))
        .filter_map(|index| unsafe { array.GetAt::<IUnknown>(index) }.ok())
        .filter_map(|item| read_entry(&item, task))
        .collect()
}

fn read_entry(item: &IUnknown, task: bool) -> Option<Entry> {
    unsafe {
        if let Ok(item) = item.cast::<IShellItem>() {
            return Some(Entry {
                title: display_title(owned(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?)?),
                target: owned(item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING).ok()?)?,
                args: String::new(),
                directory: String::new(),
                icon: None,
            });
        }
        let link = item.cast::<IShellLinkW>().ok()?;
        let mut buffer = vec![0u16; 32768];
        let mut title = item
            .cast::<IPropertyStore>()
            .ok()
            .and_then(|store| property(&store))
            .and_then(resolve_name)
            .or_else(|| {
                link.GetDescription(&mut buffer)
                    .ok()
                    .and_then(|()| string(&buffer))
                    .and_then(resolve_name)
            })
            .or_else(|| pidl_name(&link, SIGDN_NORMALDISPLAY))?;
        if task {
            title = strip_mnemonics(&title);
        } else {
            title = display_title(title);
        }
        buffer.fill(0);
        let target = link
            .GetPath(&mut buffer, std::ptr::null_mut(), 0)
            .ok()
            .and_then(|()| string(&buffer))
            .or_else(|| pidl_name(&link, SIGDN_DESKTOPABSOLUTEPARSING))?;
        buffer.fill(0);
        let args = link
            .GetArguments(&mut buffer)
            .ok()
            .and_then(|()| string(&buffer))
            .unwrap_or_default();
        buffer.fill(0);
        let directory = link
            .GetWorkingDirectory(&mut buffer)
            .ok()
            .and_then(|()| string(&buffer))
            .unwrap_or_default();
        buffer.fill(0);
        let mut icon_index = 0;
        let icon = link
            .GetIconLocation(&mut buffer, &mut icon_index)
            .ok()
            .and_then(|()| string(&buffer))
            .map(|path| (path, icon_index));
        Some(Entry {
            title,
            target,
            args,
            directory,
            icon,
        })
    }
}

fn pidl_name(link: &IShellLinkW, mode: SIGDN) -> Option<String> {
    unsafe {
        let id = link.GetIDList().ok()?;
        if id.is_null() {
            return None;
        }
        let value = SHGetNameFromIDList(id, mode).ok().and_then(owned);
        CoTaskMemFree(Some(id.cast()));
        value
    }
}

fn property(store: &IPropertyStore) -> Option<String> {
    let mut buffer = [0u16; 1024];
    unsafe {
        let mut value = store.GetValue(&TITLE).ok()?;
        let result = PropVariantToString(&value, &mut buffer);
        let _ = PropVariantClear(&mut value);
        result.ok()?;
    }
    string(&buffer)
}

fn owned(value: PWSTR) -> Option<String> {
    if value.is_null() {
        return None;
    }
    unsafe {
        let text = value
            .to_string()
            .ok()
            .filter(|text| !text.trim().is_empty());
        CoTaskMemFree(Some(value.0.cast()));
        text
    }
}

fn string(buffer: &[u16]) -> Option<String> {
    let text = String::from_utf16_lossy(
        &buffer[..buffer
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(buffer.len())],
    );
    (!text.trim().is_empty()).then_some(text)
}

pub(crate) fn resolve_name(name: String) -> Option<String> {
    if !name.starts_with('@') {
        return Some(name);
    }
    let source: Vec<_> = name.encode_utf16().chain([0]).collect();
    let mut buffer = [0u16; 1024];
    unsafe { SHLoadIndirectString(PCWSTR(source.as_ptr()), &mut buffer, None) }.ok()?;
    string(&buffer)
}

fn strip_mnemonics(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '&' && chars.peek().is_some_and(|next| !next.is_whitespace()) {
            out.push(chars.next().unwrap());
        } else {
            out.push(ch);
        }
    }
    out
}

fn display_title(title: String) -> String {
    let Some((scheme, address)) = title.split_once("://") else {
        return title;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return title;
    }
    let address = address
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('/');
    let friendly = address.rsplit('/').next().unwrap_or_default();
    if friendly.is_empty() {
        "网页".into()
    } else {
        friendly.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn web_destinations_use_a_display_title_without_query_data() {
        assert_eq!(
            display_title("https://example.com/help/authorize?session=example#section".into()),
            "authorize"
        );
        assert_eq!(
            display_title("https://example.com/?query=example".into()),
            "example.com"
        );
        assert_eq!(display_title("我的文档".into()), "我的文档");
    }
}
