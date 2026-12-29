use super::{Dock, Duration, Instant, shell, shell_actions};
use crate::{
    desktop_clock::{cards::station::Action, layout::Widget},
    workspace::info::{self, CopyItem, Details},
};
use windows::Win32::{
    Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom},
    System::Com::CoCreateGuid,
};

impl Dock {
    /// Return false to let the common widget route reveal the right-hand editor.
    pub(super) fn station_action(&mut self, kind: Widget, action: Action) -> bool {
        match action {
            Action::Edit => return false,
            Action::Refresh => self.info.refresh(kind),
            Action::OpenItem(index) => {
                if let Some(item) = self.info.hotboard.get(index)
                    && shell::open_target(&item.url).is_err()
                {
                    self.tip("无法打开热榜链接");
                }
            }
            Action::OpenGithub => {
                let user = self.info.details.github_user.trim();
                let user = if user.is_empty() { "torvalds" } else { user };
                if shell::open_target(&format!("https://github.com/{user}")).is_err() {
                    self.tip("无法打开 GitHub 主页");
                }
            }
            Action::OpenTranslation => {
                let d = &self.info.details;
                let text: String = d
                    .translate_source
                    .trim()
                    .bytes()
                    .map(|b| format!("%{b:02X}"))
                    .collect();
                let target = if d.translate_direction == "zh2en"
                    || d.translate_direction != "en2zh"
                        && d.translate_source
                            .chars()
                            .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
                {
                    "en"
                } else {
                    "zh-CN"
                };
                if shell::open_target(&format!(
                    "https://translate.google.com/?sl=auto&tl={target}&text={text}"
                ))
                .is_err()
                {
                    self.tip("无法打开网页翻译");
                }
            }
            Action::Copy(item) => {
                let Some(value) = self.copy_value(item) else {
                    self.tip("无法生成或读取内容");
                    return true;
                };
                if value.is_empty() {
                    return false;
                }
                if shell_actions::clipboard(self.surface.0, &value).is_ok() {
                    self.info.toast = Some((item, Instant::now() + Duration::from_millis(1400)));
                } else {
                    self.tip("复制失败，请重试");
                }
            }
            edit => {
                if !self.editable {
                    return true;
                }
                let mut next = self.info.details.clone();
                if !update(&mut next, edit) {
                    return false;
                }
                if next.try_save(&self.settings.root).is_err() {
                    self.tip("组件更改未能保存");
                    return true;
                }
                self.info.details = next;
                if matches!(edit, Action::Platform(_)) {
                    self.info.refresh(Widget::Hotboard);
                } else if matches!(edit, Action::Direction(_)) {
                    self.info.refresh(Widget::Translate);
                }
            }
        }
        self.sync_main();
        true
    }

    fn copy_value(&self, item: CopyItem) -> Option<String> {
        match item {
            CopyItem::Note => Some(self.info.details.note.clone()),
            CopyItem::Snippet(i) => self.info.details.snippets.get(i).map(|s| s.value.clone()),
            CopyItem::Translation => Some(self.info.translated_text().to_owned()),
            CopyItem::Seconds => Some(self.info.unix_now.to_string()),
            CopyItem::Milliseconds => Some(self.info.unix_ms.to_string()),
            CopyItem::Uuid => unsafe { CoCreateGuid() }
                .ok()
                .map(|id| format!("{id:?}").to_lowercase()),
            CopyItem::Password => password(),
            CopyItem::Quote => Some(self.info.quote.clone()),
        }
    }
}

fn update(details: &mut Details, action: Action) -> bool {
    match action {
        Action::Todo(i) | Action::RemoveTodo(i) => {
            if i >= details.todos.len() {
                return false;
            }
            if action == Action::RemoveTodo(i) {
                details.todos.remove(i);
            } else {
                details.todos[i].done = !details.todos[i].done;
            }
            details.todo_updated_at = info::updated_at();
        }
        Action::Platform(id) => details.hotboard_platform = id.into(),
        Action::Direction(id) => {
            details.translate_direction = id.into();
            details.translate_result.clear();
        }
        Action::Like => details.toggle_moment_like(),
        Action::ShowMoment(index) => {
            details.moment_index = index.min(details.moment_history.len());
            details.moment_image_index = 0;
        }
        Action::RemoveMoment if !details.moment_history.is_empty() => details.delete_moment(),
        Action::NextImage => {
            let n = details
                .current_moment()
                .image
                .lines()
                .filter(|s| !s.trim().is_empty())
                .take(9)
                .count();
            if n < 2 {
                return false;
            }
            details.moment_image_index = (details.moment_image_index % n + 1) % n;
        }
        _ => return false,
    }
    true
}

// Reject the partial final range rather than biasing a non-power-of-two alphabet.
fn password() -> Option<String> {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%^&*";
    let mut result = String::with_capacity(16);
    let max = 256 / ALPHABET.len() * ALPHABET.len();
    loop {
        let mut bytes = [0u8; 32];
        unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
            .ok()
            .ok()?;
        for n in bytes {
            if usize::from(n) < max {
                result.push(char::from(ALPHABET[usize::from(n) % ALPHABET.len()]));
                if result.len() == 16 {
                    return Some(result);
                }
            }
        }
    }
}
