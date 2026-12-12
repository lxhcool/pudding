use std::{borrow::Cow, mem::size_of, path::Path};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ},
            Threading::*,
        },
        UI::{
            Shell::{IShellLinkDataList, IShellLinkW, SLDF_RUNAS_USER, SLGP_RAWPATH, ShellLink},
            WindowsAndMessaging::{AllowSetForegroundWindow, GetShellWindow, SW_SHOWNORMAL},
        },
    },
    core::{Error, Interface, PCWSTR, PWSTR, Result},
};

pub struct Target {
    path: String,
    arguments: String,
    directory: String,
    show: i32,
    requires_shell: bool,
}

impl Target {
    pub fn executable(path: &str) -> Option<Self> {
        let image = Path::new(path);
        (image.is_absolute()
            && image
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            && image.is_file())
        .then(|| Self {
            path: physical_path(path).into_owned(),
            arguments: String::new(),
            directory: image
                .parent()
                .and_then(Path::to_str)
                .unwrap_or_default()
                .into(),
            show: SW_SHOWNORMAL.0,
            requires_shell: shell_checks_file(path),
        })
    }

    pub fn shortcut(path: &str) -> Option<Self> {
        if !Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
        {
            return None;
        }
        let shortcut = wide(path);
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let file: IPersistFile = link.cast().ok()?;
            file.Load(PCWSTR(shortcut.as_ptr()), STGM_READ).ok()?;
            let mut text = vec![0u16; 32768];
            let direct_target = link
                .GetPath(&mut text, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
                .ok()
                .and_then(|()| Self::executable(&string(&text)));
            let Some(mut target) = direct_target else {
                text.fill(0);
                link.GetPath(&mut text, std::ptr::null_mut(), 0).ok()?;
                let mut target = Self::executable(&string(&text))?;
                target.requires_shell = true;
                return Some(target);
            };
            let flags = link
                .cast::<IShellLinkDataList>()
                .and_then(|data| data.GetFlags());
            if target.requires_shell || shell_checks_file(path)
                || !flags.is_ok_and(|flags| flags & SLDF_RUNAS_USER.0 as u32 == 0)
            {
                target.requires_shell = true;
                return Some(target);
            }
            text.fill(0);
            if link.GetArguments(&mut text).is_err() {
                target.requires_shell = true;
                return Some(target);
            }
            target.arguments = string(&text);
            text.fill(0);
            if link.GetWorkingDirectory(&mut text).is_err() {
                target.requires_shell = true;
                return Some(target);
            }
            let directory = string(&text);
            if !directory.is_empty() {
                target.directory = directory;
            }
            target.show = link.GetShowCmd().map_or(SW_SHOWNORMAL.0, |value| value.0);
            Some(target)
        }
    }

    pub fn image(&self) -> &str {
        &self.path
    }

    pub fn try_start(&self) -> Option<u32> {
        if self.requires_shell {
            return None;
        }
        let desktop = unsafe { GetShellWindow() };
        let explorer = super::owner(desktop);
        if explorer == 0 {
            return None;
        }
        let parent = unsafe { OpenProcess(PROCESS_CREATE_PROCESS, false, explorer).ok()? };
        let result = self.start_with_parent(parent);
        let _ = unsafe { CloseHandle(parent) };
        result.ok()
    }

    fn start_with_parent(&self, parent: HANDLE) -> Result<u32> {
        let path = self.path.as_str();
        let image = wide(path);
        let mut command = wide(&format!("\"{path}\" {}", self.arguments));
        let directory = wide(&physical_path(&self.directory));
        let directory = if self.directory.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(directory.as_ptr())
        };
        unsafe {
            let mut bytes = 0;
            let _ = InitializeProcThreadAttributeList(None, 1, None, &mut bytes);
            if bytes == 0 {
                return Err(Error::from_thread());
            }
            let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast());
            InitializeProcThreadAttributeList(Some(list), 1, None, &mut bytes)?;
            let started = (|| {
                // Match a launch from Explorer so app processes have independent task groups.
                UpdateProcThreadAttribute(
                    list,
                    0,
                    PROC_THREAD_ATTRIBUTE_PARENT_PROCESS as usize,
                    Some(std::ptr::from_ref(&parent).cast()),
                    size_of::<HANDLE>(),
                    None,
                    None,
                )?;
                let startup = STARTUPINFOEXW {
                    StartupInfo: STARTUPINFOW {
                        cb: size_of::<STARTUPINFOEXW>() as u32,
                        dwFlags: STARTF_USESHOWWINDOW,
                        wShowWindow: self.show as u16,
                        ..Default::default()
                    },
                    lpAttributeList: list,
                };
                let mut process = PROCESS_INFORMATION::default();
                CreateProcessW(
                    PCWSTR(image.as_ptr()),
                    Some(PWSTR(command.as_mut_ptr())),
                    None,
                    None,
                    false,
                    EXTENDED_STARTUPINFO_PRESENT,
                    None,
                    directory,
                    &startup.StartupInfo,
                    &mut process,
                )?;
                let _ = AllowSetForegroundWindow(process.dwProcessId);
                let _ = CloseHandle(process.hProcess);
                let _ = CloseHandle(process.hThread);
                Ok(process.dwProcessId)
            })();
            DeleteProcThreadAttributeList(list);
            started
        }
    }
}

// Explorer owns attachment warnings and elevation prompts. Preserve both the
// original shortcut and its target when either needs the shell's launch checks.
fn shell_checks_file(path: &str) -> bool {
    path.starts_with(r"\\") || match std::fs::File::open(format!("{path}:Zone.Identifier")) {
        Ok(_) => true,
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_downloaded_launcher_is_handed_to_explorer_for_security_ui() {
        let file = std::env::temp_dir().join(format!("pudding-zone-{}.exe", std::process::id()));
        std::fs::write(&file, []).unwrap();
        let path = file.to_str().unwrap();
        assert!(!Target::executable(path).unwrap().requires_shell);
        std::fs::write(format!("{path}:Zone.Identifier"), b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        assert!(Target::executable(path).unwrap().requires_shell);
        std::fs::remove_file(file).unwrap();
    }
}

pub(super) fn physical_path(path: &str) -> Cow<'_, str> {
    if let Ok(resolved) = std::fs::canonicalize(path)
        && let Some(resolved) = resolved.to_str()
    {
        // The desktop shell can have a different view of virtualized AppData.
        let path = resolved
            .strip_prefix(r"\\?\")
            .filter(|p| p.as_bytes().get(1) == Some(&b':'))
            .unwrap_or(resolved);
        return Cow::Owned(path.into());
    }
    Cow::Borrowed(path)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn string(text: &[u16]) -> String {
    let end = text.iter().position(|&ch| ch == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}
