use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Globalization::{GetLocaleInfoW, LOCALE_SLOCALIZEDDISPLAYNAME},
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::{
            Input::{
                Ime::{
                    IMC_SETCONVERSIONMODE, IMC_SETOPENSTATUS, IME_CMODE_NATIVE,
                    ImmGetDefaultIMEWnd, ImmGetDescriptionW,
                },
                KeyboardAndMouse::{GetKeyboardLayout, HKL},
            },
            TextServices::*,
            WindowsAndMessaging::*,
        },
    },
    core::{Interface, Result},
};

// GET counterparts of the two IMC_SET commands in the Windows IME protocol.
const IMC_GETCONVERSIONMODE: u32 = 1;
const IMC_GETOPENSTATUS: u32 = 5;

#[derive(Clone, Copy, PartialEq)]
pub struct Target {
    foreground: HWND,
    focus: HWND,
    thread: u32,
}

impl Target {
    pub fn current() -> Option<Self> {
        unsafe {
            let foreground = GetForegroundWindow();
            if foreground.is_invalid() {
                return None;
            }
            let thread = GetWindowThreadProcessId(foreground, None);
            let mut info = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            let focus = if GetGUIThreadInfo(thread, &mut info).is_ok()
                && !info.hwndFocus.is_invalid()
                && GetAncestor(info.hwndFocus, GA_ROOT) == foreground
            {
                info.hwndFocus
            } else {
                foreground
            };
            Some(Self {
                foreground,
                focus,
                thread: GetWindowThreadProcessId(focus, None),
            })
        }
    }

    fn language(self) -> u16 {
        unsafe { GetKeyboardLayout(self.thread).0 as usize as u16 }
    }

    fn mode(self) -> Option<(HWND, bool, usize)> {
        if self.language() & 0x3ff != 4 {
            return None;
        }
        let ime = unsafe { ImmGetDefaultIMEWnd(self.focus) };
        let open = ime_command(ime, IMC_GETOPENSTATUS, 0)? != 0;
        let conversion = if open {
            ime_command(ime, IMC_GETCONVERSIONMODE, 0)?
        } else {
            0
        };
        Some((ime, open, conversion))
    }

    pub fn chinese(self) -> Option<bool> {
        self.mode()
            .map(|(_, open, conversion)| open && conversion & IME_CMODE_NATIVE.0 as usize != 0)
    }

    pub fn badge(self) -> &'static str {
        match self.language() & 0x3ff {
            4 => match self.chinese() {
                Some(true) => "中",
                Some(false) => "英",
                None => "",
            },
            9 => "英",
            17 => "日",
            18 => "한",
            _ => "",
        }
    }

    pub fn set_chinese(self, chinese: bool) -> bool {
        if Self::current() != Some(self) {
            return false;
        }
        let Some((ime, open, conversion)) = self.mode() else {
            return false;
        };
        let native = IME_CMODE_NATIVE.0 as usize;
        if (open && conversion & native != 0) == chinese {
            return true;
        }
        // Some IMEs (including WeType) use open status, while others (Pinyin)
        // keep it open and switch the native conversion bit.
        if open != chinese {
            ime_command(ime, IMC_SETOPENSTATUS, chinese as usize);
        }
        let Some((_, open, current)) = self.mode() else {
            return false;
        };
        if (open && current & native != 0) != chinese && open && Self::current() == Some(self) {
            let value = if chinese {
                current | native
            } else {
                current & !native
            };
            ime_command(ime, IMC_SETCONVERSIONMODE, value);
        }
        self.chinese() == Some(chinese)
    }
}

fn ime_command(ime: HWND, command: u32, value: usize) -> Option<usize> {
    if ime.is_invalid() {
        return None;
    }
    let mut result = 0;
    let sent = unsafe {
        SendMessageTimeoutW(
            ime,
            WM_IME_CONTROL,
            WPARAM(command as usize),
            LPARAM(value as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
            32,
            Some(&mut result),
        )
    };
    (sent.0 != 0).then_some(result)
}

fn profiles() -> Result<ITfInputProcessorProfiles> {
    unsafe { CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER) }
}

pub struct Profile {
    pub name: String,
    pub checked: bool,
    pub native: TF_INPUTPROCESSORPROFILE,
}

fn same_profile(a: &TF_INPUTPROCESSORPROFILE, b: &TF_INPUTPROCESSORPROFILE) -> bool {
    a.dwProfileType == b.dwProfileType
        && a.langid == b.langid
        && a.clsid == b.clsid
        && a.guidProfile == b.guidProfile
        && (a.dwProfileType != TF_PROFILETYPE_KEYBOARDLAYOUT || a.hkl == b.hkl)
}

pub fn list() -> Result<Vec<Profile>> {
    let profiles = profiles()?;
    let manager: ITfInputProcessorProfileMgr = profiles.cast()?;
    unsafe {
        let mut active = TF_INPUTPROCESSORPROFILE::default();
        let has_active = manager
            .GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut active)
            .is_ok();
        let enumerator = manager.EnumProfiles(0)?;
        let mut rows = Vec::new();
        loop {
            let mut p = TF_INPUTPROCESSORPROFILE::default();
            let mut fetched = 0;
            enumerator.Next(std::slice::from_mut(&mut p), &mut fetched)?;
            if fetched == 0 {
                break;
            }
            if p.dwFlags & TF_IPP_FLAG_ENABLED == 0 {
                continue;
            }
            let mut buffer = [0u16; 128];
            let name = match p.dwProfileType {
                TF_PROFILETYPE_INPUTPROCESSOR if p.catid == GUID_TFCAT_TIP_KEYBOARD => profiles
                    .GetLanguageProfileDescription(&p.clsid, p.langid, &p.guidProfile)
                    .ok()
                    .map(|s| s.to_string())
                    .and_then(crate::jump_list::resolve_name),
                TF_PROFILETYPE_KEYBOARDLAYOUT
                    if p.dwFlags & TF_IPP_FLAG_SUBSTITUTEDBYINPUTPROCESSOR == 0 =>
                {
                    let len = ImmGetDescriptionW(p.hkl, Some(&mut buffer)) as usize;
                    (len > 0).then(|| String::from_utf16_lossy(&buffer[..len]))
                }
                _ => continue,
            };
            let name = name.filter(|s| !s.is_empty()).unwrap_or_else(|| {
                let len = GetLocaleInfoW(
                    p.langid.into(),
                    LOCALE_SLOCALIZEDDISPLAYNAME,
                    Some(&mut buffer),
                );
                let language = if len > 1 {
                    String::from_utf16_lossy(&buffer[..len as usize - 1])
                } else {
                    format!("{:04X}", p.langid)
                };
                if p.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT {
                    format!("{language} · {:08X}", p.hkl.0 as usize as u32)
                } else {
                    language
                }
            });
            rows.push(Profile {
                name,
                checked: has_active && same_profile(&active, &p),
                native: p,
            });
        }
        Ok(rows)
    }
}

pub fn activate(target: Target, p: &TF_INPUTPROCESSORPROFILE) -> Result<bool> {
    if Target::current() != Some(target) {
        return Ok(false);
    }
    let profiles = profiles()?;
    let manager: ITfInputProcessorProfileMgr = profiles.cast()?;
    unsafe {
        let hkl = if p.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT {
            p.hkl
        } else {
            HKL::default()
        };
        let activate = || {
            manager.ActivateProfile(
                p.dwProfileType,
                p.langid,
                &p.clsid,
                &p.guidProfile,
                hkl,
                TF_IPPMF_FORSESSION,
            )
        };
        if let Err(err) = activate() {
            let original = profiles.GetCurrentLanguage()?;
            if original == p.langid {
                return Err(err);
            }
            profiles.ChangeCurrentLanguage(p.langid)?;
            if let Err(err) = activate() {
                let _ = profiles.ChangeCurrentLanguage(original);
                return Err(err);
            }
        }
        let mut active = TF_INPUTPROCESSORPROFILE::default();
        manager.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut active)?;
        Ok(same_profile(p, &active))
    }
}
