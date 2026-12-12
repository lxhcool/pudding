use crate::{appearance::App, shell};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use std::{collections::HashSet, os::windows::process::CommandExt, path::Path, process::Command};
use windows::{
    Foundation::IPropertyValue,
    System::{KnownUserProperties, User},
    Win32::{
        Foundation::{CloseHandle, ERROR_SUCCESS, GetLastError, HANDLE, LUID},
        Security::{
            AdjustTokenPrivileges, GetTokenInformation, LUID_AND_ATTRIBUTES,
            LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SID, TOKEN_ADJUST_PRIVILEGES,
            TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CLSIDFromProgID, CoCreateInstance, CoTaskMemFree,
                DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPPARAMS, IDispatch,
            },
            Environment::ExpandEnvironmentStringsW,
            Power::{IsPwrSuspendAllowed, SetSuspendState},
            Registry::{
                HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, RRF_RT_REG_SZ, RegCloseKey,
                RegGetValueW, RegOpenKeyExW,
            },
            RemoteDesktop::{WTS_CURRENT_SESSION, WTSDisconnectSession},
            Shutdown::{
                EWX_HYBRID_SHUTDOWN, EWX_LOGOFF, EWX_REBOOT, EWX_SHUTDOWN, ExitWindowsEx,
                LockWorkStation, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
            },
            Threading::{CREATE_NO_WINDOW, GetCurrentProcess, OpenProcessToken},
            Variant::VARIANT,
            WindowsProgramming::GetUserNameW,
        },
        UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY},
    },
    core::{BSTR, Error, GUID, HSTRING, Interface, PCWSTR, PWSTR, Result, w},
};

#[derive(Clone)]
pub struct Catalog {
    pub all: Vec<App>,
    pub pinned: Option<Vec<App>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartLayout {
    #[serde(default)]
    pinned_list: Vec<StartPin>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartPin {
    packaged_app_id: Option<String>,
    desktop_app_id: Option<String>,
    desktop_app_link: Option<String>,
}

pub fn catalog(snapshot: &Path) -> Catalog {
    let mut all = shell::installed_apps(|_, _| true);
    all.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    let layout = std::fs::read(snapshot)
        .ok()
        .and_then(|bytes| parse_layout(&bytes))
        .or_else(export_start_layout);
    let pinned = layout.map(|layout| {
        let mut used = HashSet::new();
        layout
            .pinned_list
            .into_iter()
            .filter_map(|pin| {
                let app = if let Some(id) = pin.packaged_app_id.or(pin.desktop_app_id) {
                    all.iter()
                        .find(|app| app.id.eq_ignore_ascii_case(&id))
                        .cloned()
                } else {
                    let link = expand_path(&pin.desktop_app_link?)?;
                    let name = display_name(&link)?;
                    Some(App::new(&link, &name, &link))
                }?;
                used.insert(app.launch_item.to_lowercase()).then_some(app)
            })
            .collect()
    });
    Catalog { all, pinned }
}

fn export_start_layout() -> Option<StartLayout> {
    // Export-StartLayout is the supported way to read the current Start pin order.
    const EXPORT: &str = "$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue';         $f=[IO.Path]::Combine([IO.Path]::GetTempPath(),[guid]::NewGuid().ToString()+'.json');         try { Export-StartLayout -Path $f;         [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false);         [Console]::Write([IO.File]::ReadAllText($f)) }         finally { if ([IO.File]::Exists($f)) { [IO.File]::Delete($f) } }";
    let powershell = expand_path(r"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe")?;
    let output = Command::new(&powershell)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            &encoded(EXPORT),
        ])
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
        .ok();
    output
        .filter(|output| output.status.success())
        .and_then(|output| parse_layout(&output.stdout))
}

fn encoded(script: &str) -> String {
    STANDARD.encode(
        script
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    )
}

fn parse_layout(bytes: &[u8]) -> Option<StartLayout> {
    serde_json::from_slice(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)).ok()
}

fn expand_path(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    unsafe {
        let len = ExpandEnvironmentStringsW(&path, None);
        if len == 0 || len > 32768 {
            return None;
        }
        let mut output = vec![0; len as usize];
        if ExpandEnvironmentStringsW(&path, Some(&mut output)) != len {
            return None;
        }
        String::from_utf16(&output[..output.len() - 1]).ok()
    }
}

fn display_name(path: &str) -> Option<String> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let name = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let value = name.to_string().ok();
        CoTaskMemFree(Some(name.0.cast()));
        value
    }
}

fn invoke(
    object: &IDispatch,
    member: PCWSTR,
    kind: DISPATCH_FLAGS,
    args: &mut [VARIANT],
) -> Result<VARIANT> {
    unsafe {
        let mut id = 0;
        object.GetIDsOfNames(&GUID::zeroed(), &member, 1, 0, &mut id)?;
        let params = DISPPARAMS {
            rgvarg: args.as_mut_ptr(),
            cArgs: args.len() as u32,
            ..Default::default()
        };
        let mut result = VARIANT::default();
        object.Invoke(
            id,
            &GUID::zeroed(),
            0,
            kind,
            &params,
            Some(&mut result),
            None,
            None,
        )?;
        Ok(result)
    }
}

pub fn files(query: &str) -> Result<Vec<App>> {
    let connection: IDispatch = unsafe {
        CoCreateInstance(
            &CLSIDFromProgID(w!("ADODB.Connection"))?,
            None,
            CLSCTX_INPROC_SERVER,
        )?
    };
    invoke(
        &connection,
        w!("Open"),
        DISPATCH_METHOD,
        &mut [VARIANT::from(
            "Provider=Search.CollatorDSO.1;Extended Properties=\"Application=Windows\"",
        )],
    )?;
    let result = query_index(&connection, query);
    let _ = invoke(&connection, w!("Close"), DISPATCH_METHOD, &mut []);
    result
}

fn build_file_query_sql(scopes: &str, query: &str) -> Option<String> {
    let clauses: Vec<String> = query
        .split_whitespace()
        .filter(|word| !word.is_empty())
        .map(|word| {
            let escaped = word
                .replace('\'', "''")
                .replace('[', "[[]")
                .replace('%', "[%]")
                .replace('_', "[_]");
            format!("System.FileName LIKE '%{escaped}%'")
        })
        .collect();
    if scopes.is_empty() || clauses.is_empty() {
        return None;
    }
    let name_filter = clauses.join(" AND ");
    Some(format!(
        "SELECT TOP 36 System.ItemNameDisplay, System.ItemPathDisplay FROM SYSTEMINDEX \
         WHERE ({scopes}) AND System.FileExtension <> '.lnk' AND System.FileExtension <> '.exe' \
         AND ({name_filter}) ORDER BY System.DateModified DESC"
    ))
}

fn query_index(connection: &IDispatch, query: &str) -> Result<Vec<App>> {
    let scopes = user_search_scopes();
    let Some(sql) = build_file_query_sql(&scopes, query) else {
        return Ok(Vec::new());
    };
    let records = IDispatch::try_from(&invoke(
        connection,
        w!("Execute"),
        DISPATCH_METHOD,
        &mut [VARIANT::from(sql.as_str())],
    )?)?;
    let fields = IDispatch::try_from(&invoke(
        &records,
        w!("Fields"),
        DISPATCH_PROPERTYGET,
        &mut [],
    )?)?;
    let mut results = Vec::new();
    let mut seen = HashSet::new();
    while !bool::try_from(&invoke(&records, w!("EOF"), DISPATCH_PROPERTYGET, &mut [])?)? {
        let value = |index: i32| -> Result<String> {
            let field = IDispatch::try_from(&invoke(
                &fields,
                w!("Item"),
                DISPATCH_PROPERTYGET,
                &mut [VARIANT::from(index)],
            )?)?;
            let value = invoke(&field, w!("Value"), DISPATCH_PROPERTYGET, &mut [])?;
            Ok(BSTR::try_from(&value)?.to_string())
        };
        if let (Ok(name), Ok(path)) = (value(0), value(1))
            && Path::new(&path).is_absolute()
            && seen.insert(path.to_lowercase())
        {
            results.push(App::new(&path, &name, &path));
        }
        invoke(&records, w!("MoveNext"), DISPATCH_METHOD, &mut [])?;
    }
    Ok(results)
}

fn known_folder_path(folder: &GUID) -> Option<String> {
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let raw = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None).ok()?;
        let path = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast()));
        path
    }
}

pub fn quick_folder_path(kind: QuickFolder) -> Option<String> {
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Pictures,
    };
    let folder = match kind {
        QuickFolder::Desktop => &FOLDERID_Desktop,
        QuickFolder::Documents => &FOLDERID_Documents,
        QuickFolder::Downloads => &FOLDERID_Downloads,
        QuickFolder::Pictures => &FOLDERID_Pictures,
    };
    known_folder_path(folder)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum QuickFolder {
    Desktop,
    Documents,
    Downloads,
    Pictures,
}

fn user_search_scopes() -> String {
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
        FOLDERID_Pictures, FOLDERID_Videos,
    };
    let paths: HashSet<_> = [
        FOLDERID_Desktop,
        FOLDERID_Documents,
        FOLDERID_Downloads,
        FOLDERID_Music,
        FOLDERID_Pictures,
        FOLDERID_Videos,
    ]
    .iter()
    .filter_map(known_folder_path)
    .collect();
    paths
        .into_iter()
        .map(|path| format!("SCOPE='file:{}'", path.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(" OR ")
}

pub fn search_uri(query: &str) -> String {
    use std::fmt::Write;
    let mut uri = "search-ms:query=".to_owned();
    for byte in query.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

#[derive(Clone)]
pub struct UserProfile {
    pub name: String,
    pub account: Option<String>,
    pub avatar: Option<Vec<u8>>,
}

pub fn user_profile() -> UserProfile {
    let fallback = user_name();
    let (display, account) = winrt_user_info();
    let name = display.unwrap_or_else(|| fallback.clone());
    let account = account.or_else(|| (fallback != name).then_some(fallback));
    let avatar = current_user_sid().and_then(|sid| account_picture_bytes(&sid));
    UserProfile {
        name,
        account,
        avatar,
    }
}

fn winrt_user_info() -> (Option<String>, Option<String>) {
    let Some(users) = User::FindAllAsync().ok().and_then(|op| op.join().ok()) else {
        return (None, None);
    };
    let display_prop = KnownUserProperties::DisplayName().ok();
    let account_prop = KnownUserProperties::AccountName().ok();
    let read_prop = |user: &User, key: Option<&HSTRING>| -> Option<String> {
        let key = key?;
        let value = user.GetPropertyAsync(key).ok()?.join().ok()?;
        let text = value.cast::<IPropertyValue>().ok()?.GetString().ok()?;
        let trimmed = text.to_string().trim().to_owned();
        (!trimmed.is_empty()).then_some(trimmed)
    };
    for user in users {
        let display = read_prop(&user, display_prop.as_ref());
        let account = read_prop(&user, account_prop.as_ref());
        if display.is_some() || account.is_some() {
            return (display, account);
        }
    }
    (None, None)
}

fn current_user_sid() -> Option<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        let result = if needed > 0 {
            let mut buffer = vec![0u8; needed as usize];
            if GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                needed,
                &mut needed,
            )
            .is_ok()
            {
                let token_user = &*(buffer.as_ptr() as *const TOKEN_USER);
                let sid_ptr = token_user.User.Sid.0 as *const SID;
                if !sid_ptr.is_null() {
                    let sid = &*sid_ptr;
                    let auth = &sid.IdentifierAuthority.Value;
                    let authority = ((auth[0] as u64) << 40)
                        | ((auth[1] as u64) << 32)
                        | ((auth[2] as u64) << 24)
                        | ((auth[3] as u64) << 16)
                        | ((auth[4] as u64) << 8)
                        | (auth[5] as u64);
                    let mut out = format!("S-{}-{authority}", sid.Revision);
                    let count = sid.SubAuthorityCount as usize;
                    let subs = std::slice::from_raw_parts(sid.SubAuthority.as_ptr(), count);
                    for sub in subs {
                        out.push('-');
                        out.push_str(&sub.to_string());
                    }
                    Some(out)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        let _ = CloseHandle(token);
        result
    }
}

fn account_picture_bytes(sid: &str) -> Option<Vec<u8>> {
    let subkey = HSTRING::from(format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\{sid}"
    ));
    let mut key = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &subkey, Some(0), KEY_READ, &mut key) }
        != ERROR_SUCCESS
    {
        return None;
    }
    let result = [
        w!("Image192"),
        w!("Image96"),
        w!("Image208"),
        w!("Image64"),
        w!("Image240"),
        w!("Image448"),
    ]
    .into_iter()
    .find_map(|value| {
        let mut buf = [0u16; 520];
        let mut bytes = (buf.len() * 2) as u32;
        let mut kind = REG_SZ;
        if unsafe {
            RegGetValueW(
                key,
                None,
                value,
                RRF_RT_REG_SZ,
                Some(&mut kind),
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        } == ERROR_SUCCESS
            && bytes >= 2
        {
            let chars = (bytes as usize / 2).saturating_sub(1);
            let path = String::from_utf16_lossy(&buf[..chars]);
            std::fs::read(path.trim()).ok().filter(|data| !data.is_empty())
        } else {
            None
        }
    });
    let _ = unsafe { RegCloseKey(key) };
    result
}

pub fn user_name() -> String {
    let mut text = [0u16; 257];
    let mut len = text.len() as u32;
    if unsafe { GetUserNameW(Some(PWSTR(text.as_mut_ptr())), &mut len) }.is_ok() && len > 1 {
        String::from_utf16_lossy(&text[..len as usize - 1])
    } else {
        "当前账户".into()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SessionAction {
    Lock,
    SignOut,
    SwitchUser,
    Sleep,
    Shutdown,
    Restart,
}

pub fn can_sleep() -> bool {
    unsafe { IsPwrSuspendAllowed() }
}

pub fn session(action: SessionAction) -> Result<()> {
    unsafe {
        match action {
            SessionAction::Lock => LockWorkStation(),
            SessionAction::SignOut => ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED),
            SessionAction::SwitchUser => WTSDisconnectSession(None, WTS_CURRENT_SESSION, false),
            SessionAction::Sleep => with_shutdown_privilege(|| {
                if SetSuspendState(false, false, false) {
                    Ok(())
                } else {
                    Err(Error::from_thread())
                }
            }),
            SessionAction::Shutdown | SessionAction::Restart => with_shutdown_privilege(|| {
                let flags = if action == SessionAction::Restart {
                    EWX_REBOOT
                } else {
                    EWX_SHUTDOWN | EWX_HYBRID_SHUTDOWN
                };
                ExitWindowsEx(flags, SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED)
            }),
        }
    }
}

fn with_shutdown_privilege(action: impl FnOnce() -> Result<()>) -> Result<()> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )?;
        let result = (|| {
            let mut luid = LUID::default();
            LookupPrivilegeValueW(PCWSTR::null(), w!("SeShutdownPrivilege"), &mut luid)?;
            let enable = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            let mut prior = TOKEN_PRIVILEGES::default();
            let mut size = 0;
            AdjustTokenPrivileges(
                token,
                false,
                Some(&enable),
                size_of::<TOKEN_PRIVILEGES>() as u32,
                Some(&mut prior),
                Some(&mut size),
            )?;
            if GetLastError() != ERROR_SUCCESS {
                return Err(Error::from_thread());
            }
            let result = action();
            let _ = AdjustTokenPrivileges(token, false, Some(&prior), 0, None, None);
            result
        })();
        let _ = CloseHandle(token);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::build_file_query_sql;

    #[test]
    fn multi_word_file_queries_require_every_term() {
        let sql = build_file_query_sql("SCOPE='file:C:\\Docs'", "pudding 2026_plan").unwrap();
        assert!(sql.contains("System.FileName LIKE '%pudding%'"));
        assert!(sql.contains("System.FileName LIKE '%2026[_]plan%'"));
        assert!(sql.contains(" AND "));
        assert!(build_file_query_sql("", "pudding").is_none());
        assert!(build_file_query_sql("SCOPE='file:C:\\Docs'", "   ").is_none());
    }
}
