use super::*;
use windows::{
    Win32::UI::{
        Controls::{EM_SETLIMITTEXT, EM_SETSEL},
        Input::KeyboardAndMouse::{GetFocus, VK_CONTROL},
    },
    core::HSTRING,
};

// Only the focused field needs a native edit control. It keeps the system IME,
// selection, scrolling, undo and paste behavior inside the main window.
pub(super) struct Input {
    window: Window,
    field: Field,
    font: HFONT,
    scale: f32,
    bounds: [i32; 4],
}

impl Drop for Input {
    fn drop(&mut self) {
        unsafe {
            SendMessageW(self.window.0, WM_SETFONT, Some(WPARAM(0)), None);
            let _ = DeleteObject(self.font.into());
        }
    }
}

impl AppWindow {
    pub fn input_shortcut(&self, msg: &MSG) -> bool {
        self.form_input.as_ref().is_some_and(|input| {
            msg.hwnd == input.window.0
                && msg.message == WM_KEYDOWN
                && match msg.wParam.0 {
                    86 => self.paste_image_key(msg),
                    9 | 27 => true,
                    13 => {
                        !input.field.multiline()
                            || input.field == Field::Source
                                && (unsafe { GetKeyState(VK_SHIFT.0.into()) }) >= 0
                            || (unsafe { GetKeyState(VK_CONTROL.0.into()) }) < 0
                    }
                    83 => (unsafe { GetKeyState(VK_CONTROL.0.into()) }) < 0,
                    _ => false,
                }
        })
    }

    pub(super) fn input_key(&mut self, key: u32, model: &Model<'_>) -> Result<Option<Action>> {
        let field = self.state.input;
        self.blur_input();
        self.invalidate();
        if key == 9 {
            let fields: Vec<_> = self
                .areas
                .iter()
                .filter_map(|a| match a.hit {
                    Hit::Input(f) if a.enabled => Some(f),
                    _ => None,
                })
                .collect();
            if let Some(i) = fields.iter().position(|&f| Some(f) == field) {
                let step = if unsafe { GetKeyState(VK_SHIFT.0.into()) } < 0 {
                    fields.len() - 1
                } else {
                    1
                };
                self.state.input = Some(fields[(i + step) % fields.len()]);
            }
        } else if key != 27 {
            if field == Some(Field::DockDateFormat) {
                return self.action(Hit::ApplyDateFormat, model);
            }
            let cmd = if field == Some(Field::City) && key == 13 {
                FormAction::SearchCity
            } else if field == Some(Field::Filter) {
                return Ok(None);
            } else {
                FormAction::Save(false)
            };
            return self.action(Hit::Form(cmd), model);
        }
        Ok(None)
    }

    pub(super) fn read_input(&mut self) {
        let Some(input) = &self.form_input else {
            return;
        };
        let hwnd = input.window.0;
        let mut buf = vec![0; unsafe { GetWindowTextLengthW(hwnd) }.max(0) as usize + 1];
        let n = unsafe { GetWindowTextW(hwnd, &mut buf) }.max(0) as usize;
        let value = String::from_utf16_lossy(&buf[..n]).replace("\r\n", "\n");
        let f = input.field;
        if f == Field::DockDateFormat {
            if self.state.date_format_draft.as_deref() != Some(value.as_str()) {
                self.state.date_format_draft = Some(value);
                self.invalidate();
            }
        } else if f == Field::Filter {
            if self.state.widget_search != value {
                self.state.widget_search = value;
                if !self.state.in_category(self.state.selected_card)
                    && let Some(kind) = crate::desktop_clock::layout::GALLERY
                        .into_iter()
                        .find(|&k| self.state.in_category(k))
                {
                    self.state.selected_card = kind;
                }
                self.state.scroll = 0.;
                self.invalidate();
            }
        } else if let Some(editor) = &mut self.state.editor
            && editor.value(f) != value
        {
            editor.update(f, value);
            self.invalidate();
        }
    }

    pub(super) fn blur_input(&mut self) {
        self.read_input();
        self.state.input = None;
        if let Some(input) = self.form_input.take() {
            if unsafe { GetFocus() } == input.window.0 {
                let _ = unsafe { SetFocus(Some(self.hwnd())) };
            }
            self.invalidate();
        }
    }

    pub(super) fn place_input(&mut self, scale: f32) -> Result<()> {
        let Some(field) = self.state.input else {
            return Ok(());
        };
        let Some(area) = self.areas.iter().find(|a| a.hit == Hit::Input(field)) else {
            self.blur_input();
            return Ok(());
        };
        let [l, t, r, b] = area.rect;
        let height = if field.multiline() { b - t - 12. } else { 20. };
        let inset = if field == Field::Filter { 32. } else { 9. };
        let bounds = [
            l + inset,
            (t + b - height) * 0.5,
            (r - l - inset - 9.).max(1.),
            height.max(1.),
        ]
        .map(|v| (v * scale).round() as i32);
        if self
            .form_input
            .as_ref()
            .is_none_or(|i| i.field != field || i.scale != scale)
        {
            let text = if field == Field::Filter {
                self.state.widget_search.as_str()
            } else if field == Field::DockDateFormat {
                self.state
                    .date_format_draft
                    .as_deref()
                    .unwrap_or(crate::appearance::DEFAULT_DATE_FORMAT)
            } else {
                self.state.editor.as_ref().unwrap().value(field)
            };
            let initial = HSTRING::from(text.replace('\n', "\r\n"));
            let style = if field.multiline() {
                ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN
            } else {
                ES_AUTOHSCROLL
            };
            unsafe {
                let window = Window(CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("Edit"),
                    &initial,
                    WS_CHILD | WS_TABSTOP | WINDOW_STYLE(style as u32),
                    0,
                    0,
                    0,
                    0,
                    Some(self.hwnd()),
                    Some(HMENU(101usize as *mut _)),
                    Some(self.instance),
                    None,
                )?);
                let font = CreateFontW(
                    -(14. * scale).round() as i32,
                    0,
                    0,
                    0,
                    400,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    windows::Win32::Graphics::Gdi::ANTIALIASED_QUALITY,
                    0,
                    w!("Microsoft YaHei UI"),
                );
                SendMessageW(window.0, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
                SendMessageW(window.0, EM_SETLIMITTEXT, Some(WPARAM(field.limit())), None);
                self.form_input = Some(Input {
                    window,
                    field,
                    font,
                    scale,
                    bounds: [0; 4],
                });
            }
        }
        let input = self.form_input.as_mut().unwrap();
        if input.bounds != bounds {
            let [x, y, w, h] = bounds;
            unsafe {
                SetWindowPos(
                    input.window.0,
                    None,
                    x,
                    y,
                    w,
                    h,
                    SWP_NOZORDER | SWP_SHOWWINDOW | SWP_NOACTIVATE,
                )?;
                if input.bounds == [0; 4] {
                    let _ = SetFocus(Some(input.window.0));
                    SendMessageW(
                        input.window.0,
                        EM_SETSEL,
                        Some(WPARAM(if field.multiline() { usize::MAX } else { 0 })),
                        Some(LPARAM(-1)),
                    );
                }
            }
            input.bounds = bounds;
        }
        Ok(())
    }
}

pub(super) fn families() -> &'static [String] {
    static FONTS: OnceLock<Vec<String>> = OnceLock::new();
    FONTS.get_or_init(|| {
        unsafe extern "system" fn collect(
            font: *const LOGFONTW,
            _: *const TEXTMETRICW,
            _: u32,
            data: LPARAM,
        ) -> i32 {
            let name = unsafe { &(*font).lfFaceName };
            let name = String::from_utf16_lossy(
                &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())],
            );
            if !name.starts_with('@') && !name.is_empty() {
                unsafe { &mut *(data.0 as *mut Vec<String>) }.push(name);
            }
            1
        }
        let mut names: Vec<String> = Vec::new();
        unsafe {
            let dc = GetDC(None);
            let filter = LOGFONTW {
                lfCharSet: DEFAULT_CHARSET,
                ..Default::default()
            };
            EnumFontFamiliesExW(
                dc,
                &filter,
                Some(collect),
                LPARAM(&mut names as *mut _ as isize),
                0,
            );
            ReleaseDC(None, dc);
        }
        names.sort_unstable();
        names.dedup();
        names
    })
}
