use crate::{
    glyphs::Glyph,
    graphics::rgba_color,
    popup::{self, Popup},
};
use std::time::Instant;
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, POINT, RECT, WPARAM},
        Globalization::{GetLocaleInfoW, LOCALE_SLOCALIZEDDISPLAYNAME},
        Graphics::DirectWrite::{
            DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER, IDWriteTextFormat,
        },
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
    core::{Interface, Result, w},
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

#[derive(Clone)]
pub enum Action {
    Mode(Target, bool),
    Profile(Target, TF_INPUTPROCESSORPROFILE),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Mode(bool),
    Profile(usize),
}

const PANEL_WIDTH: f32 = 204.;
const PAD: f32 = 8.;
const SEG_HEIGHT: f32 = 32.;
const DIVIDER_GAP: f32 = 10.;
const ROW_HEIGHT: f32 = 34.;
const ROW_GAP: f32 = 2.;

fn panel_height(has_mode: bool, profiles: usize) -> f32 {
    let mut height = PAD * 2.;
    if has_mode {
        height += SEG_HEIGHT;
    }
    if profiles > 0 {
        if has_mode {
            height += DIVIDER_GAP;
        }
        height += profiles as f32 * ROW_HEIGHT + (profiles - 1) as f32 * ROW_GAP;
    }
    height
}

pub struct Panel {
    popup: Popup,
    target: Target,
    chinese: Option<bool>,
    profiles: Vec<Profile>,
    areas: Vec<([f32; 4], Hit)>,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    item_font: IDWriteTextFormat,
    seg_font: IDWriteTextFormat,
    check_glyph: Glyph,
}

impl Panel {
    pub fn open(
        instance: HINSTANCE,
        target: Target,
        anchor: POINT,
        work: RECT,
        scale: f32,
        tint: [u8; 4],
    ) -> Result<Option<Self>> {
        let chinese = target.chinese();
        let profiles = list().unwrap_or_default();
        if chinese.is_none() && profiles.is_empty() {
            return Ok(None);
        }
        let height = panel_height(chinese.is_some(), profiles.len());
        let mut popup = Popup::new(
            instance,
            w!("Pudding Rust Input Method"),
            PANEL_WIDTH,
            height,
            scale,
            Some(tint),
        )?;
        popup.set_radius(16.);
        let mut centered = anchor;
        centered.x -= (PANEL_WIDTH * scale * 0.5).round() as i32;
        popup.place_above(centered, work, false);

        let item_font = popup::ui_font(12.5, scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        let seg_font = popup::ui_font(12., scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        unsafe { seg_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
        let check_glyph = Glyph::new(&popup.canvas, "M 5,12.5 L 10,17.5 L 19,7.5")?;

        let mut panel = Self {
            popup,
            target,
            chinese,
            profiles,
            areas: Vec::new(),
            hover: None,
            pressed: None,
            item_font,
            seg_font,
            check_glyph,
        };
        panel.paint()?;
        Ok(Some(panel))
    }

    pub(crate) fn capture(&self, path: &std::path::Path) -> std::io::Result<()> {
        self.popup.canvas.preview_bmp(path)
    }

    pub fn hwnd(&self) -> HWND {
        self.popup.hwnd()
    }

    pub fn contains(&self, point: POINT) -> bool {
        self.popup.local(point).is_some()
    }

    pub fn tick(&mut self, now: Instant) -> Result<bool> {
        let active = self.popup.tick(now)?;
        if self.hover.is_some() && self.pressed.is_none() {
            let mut cursor = POINT::default();
            if unsafe { GetCursorPos(&mut cursor) }.is_ok() && self.popup.local(cursor).is_none() {
                self.hover = None;
                if !self.popup.is_closed() {
                    self.paint()?;
                }
            }
        }
        Ok(active)
    }

    pub fn begin_close(&mut self) {
        self.popup.begin_close();
    }

    pub fn is_closed(&self) -> bool {
        self.popup.is_closed()
    }

    fn hit(&self, point: POINT) -> Option<Hit> {
        let (x, y) = self.popup.local(point)?;
        self.areas
            .iter()
            .rev()
            .find(|(rect, _)| x >= rect[0] && x <= rect[2] && y >= rect[1] && y <= rect[3])
            .map(|(_, hit)| *hit)
    }

    pub fn hover(&mut self, point: POINT) -> Result<()> {
        let next = self.hit(point);
        if next != self.hover {
            self.hover = next;
            self.paint()?;
        }
        Ok(())
    }

    pub fn down(&mut self, point: POINT) -> Result<()> {
        let hit = self.hit(point);
        self.hover = hit;
        self.pressed = hit;
        self.paint()
    }

    pub fn click(&mut self, point: POINT) -> Result<Option<Action>> {
        let hit = self.hit(point);
        let pressed = self.pressed.take();
        if hit != pressed {
            self.paint()?;
            return Ok(None);
        }
        let Some(hit) = hit else {
            return Ok(None);
        };
        Ok(match hit {
            Hit::Mode(chinese) => Some(Action::Mode(self.target, chinese)),
            Hit::Profile(index) => self
                .profiles
                .get(index)
                .map(|profile| Action::Profile(self.target, profile.native)),
        })
    }

    fn paint(&mut self) -> Result<()> {
        self.areas.clear();
        self.popup.surface()?;
        let p = &self.popup;
        let ink = p.ink();
        let muted = p.muted();
        let shade = if p.light { 0 } else { 255 };
        let soft_ink = if p.light {
            [54, 60, 72, 232]
        } else {
            [226, 230, 238, 224]
        };
        let check_accent = if p.light {
            [24, 152, 114, 255]
        } else {
            [148, 232, 200, 245]
        };
        let mut y = PAD;

        if let Some(is_cn) = self.chinese {
            let trough = [PAD, y, PANEL_WIDTH - PAD, y + SEG_HEIGHT];
            p.tile(trough, 10., if p.light { [0, 0, 0, 14] } else { [0, 0, 0, 52] });
            let mid = PANEL_WIDTH * 0.5;
            let modes = [
                (true, "中文", [PAD + 3., y + 3., mid - 1.5, y + SEG_HEIGHT - 3.]),
                (false, "英文", [mid + 1.5, y + 3., PANEL_WIDTH - PAD - 3., y + SEG_HEIGHT - 3.]),
            ];
            for (cn_mode, label, rect) in modes {
                let hit = Hit::Mode(cn_mode);
                let active = is_cn == cn_mode;
                let hover = self.hover == Some(hit);
                let pressed = self.pressed == Some(hit);
                if active {
                    let px = p.rect(rect);
                    let stops = if p.light {
                        [
                            (0., [255, 255, 255, if pressed { 225 } else { 248 }]),
                            (1., [244, 246, 250, if pressed { 215 } else { 240 }]),
                        ]
                    } else {
                        [
                            (0., [236, 248, 244, if pressed { 30 } else if hover { 46 } else { 38 }]),
                            (1., [236, 248, 244, if pressed { 16 } else if hover { 28 } else { 22 }]),
                        ]
                    };
                    if let Ok(brush) = p.canvas.gradient(px[1], px[3], &stops) {
                        p.canvas.fill_gradient(px, p.pixel(7.5), &brush);
                    } else {
                        p.tile(rect, 7.5, stops[0].1);
                    }
                    p.text(label, rect, ink, &self.seg_font);
                } else {
                    if hover || pressed {
                        p.tile(
                            rect,
                            7.5,
                            [shade, shade, shade, if pressed { 20 } else { 12 }],
                        );
                    }
                    p.text(
                        label,
                        rect,
                        if hover { ink } else { muted },
                        &self.seg_font,
                    );
                }
                self.areas.push((rect, hit));
            }
            y += SEG_HEIGHT;
            if !self.profiles.is_empty() {
                p.tile(
                    [PAD + 6., y + 4.5, PANEL_WIDTH - PAD - 6., y + 5.5],
                    0.,
                    [shade, shade, shade, if p.light { 12 } else { 18 }],
                );
                y += DIVIDER_GAP;
            }
        }

        if !self.profiles.is_empty() {
            for (idx, profile) in self.profiles.iter().enumerate() {
                let ry = y + idx as f32 * (ROW_HEIGHT + ROW_GAP);
                let row_rect = [PAD, ry, PANEL_WIDTH - PAD, ry + ROW_HEIGHT];
                let hit = Hit::Profile(idx);
                let hover = self.hover == Some(hit);
                let pressed = self.pressed == Some(hit);
                if pressed {
                    p.tile(row_rect, 9., if p.light { [0, 0, 0, 24] } else { [236, 248, 244, 28] });
                } else if hover {
                    p.tile(row_rect, 9., if p.light { [0, 0, 0, 16] } else { [236, 248, 244, 20] });
                } else if profile.checked {
                    p.tile(row_rect, 9., if p.light { [0, 0, 0, 10] } else { [236, 248, 244, 14] });
                }
                let cy = ry + ROW_HEIGHT * 0.5;
                p.text(
                    &profile.name,
                    [row_rect[0] + 12., ry, row_rect[2] - 28., ry + ROW_HEIGHT],
                    if profile.checked || hover { ink } else { soft_ink },
                    &self.item_font,
                );
                if profile.checked {
                    self.check_glyph.draw(
                        &p.canvas,
                        p.point([row_rect[2] - 14., cy]),
                        p.pixel(11.5),
                        rgba_color(check_accent),
                        p.pixel(1.75),
                    );
                }
                self.areas.push((row_rect, hit));
            }
        }

        p.canvas.finish()?;
        self.popup.show()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_height_tracks_mode_and_profile_count() {
        assert_eq!(panel_height(true, 0), PAD * 2. + SEG_HEIGHT);
        assert_eq!(
            panel_height(false, 2),
            PAD * 2. + 2. * ROW_HEIGHT + ROW_GAP
        );
        assert_eq!(
            panel_height(true, 2),
            PAD * 2. + SEG_HEIGHT + DIVIDER_GAP + 2. * ROW_HEIGHT + ROW_GAP
        );
    }
}
