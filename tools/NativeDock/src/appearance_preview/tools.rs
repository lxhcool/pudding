use super::*;
use crate::workspace::{Module, Tool, info::Details};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};

#[derive(Default)]
pub(super) struct Shortcut {
    bound: Option<(HWND, u16)>,
    attempted: u16,
}
impl Shortcut {
    pub fn sync(&mut self, hwnd: HWND, key: u16) -> bool {
        if self.attempted == key {
            return true;
        }
        self.attempted = key;
        if let Some((old, _)) = self.bound.take() {
            let _ = unsafe { UnregisterHotKey(Some(old), 0x5044) };
        }
        if key == 0 {
            return true;
        }
        let (mods, code) = (HOT_KEY_MODIFIERS(u32::from(key >> 8)), u32::from(key & 255));
        if unsafe { RegisterHotKey(Some(hwnd), 0x5044, mods | MOD_NOREPEAT, code) }.is_err() {
            return false;
        }
        self.bound = Some((hwnd, key));
        true
    }
}
impl Drop for Shortcut {
    fn drop(&mut self) {
        if let Some((hwnd, _)) = self.bound.take() {
            let _ = unsafe { UnregisterHotKey(Some(hwnd), 0x5044) };
        }
    }
}

impl Dock {
    pub(super) fn open_module(&mut self, module: Module) -> Result<()> {
        match module {
            Module::Search => self.toggle_launcher(true),
            Module::Load => {
                if !shell_actions::task_manager() {
                    self.tip("任务管理器不可用");
                }
                Ok(())
            }
            Module::Clipboard => self.tool(Tool::Clipboard),
            Module::Shelf => self.tool(Tool::Shelf),
            Module::Text if self.settings.preferences.workspace.text == 1 => self.tool(Tool::Configure(crate::desktop_clock::layout::Widget::Task)),
            Module::Scene => self.tool(Tool::ShowScenes),
            Module::Text => self.tool(Tool::ShowModules),
        }
    }
    pub(super) fn add_files(&mut self, files: &[PathBuf]) {
        if !self.editable {
            return;
        }
        match store_files(&self.settings, files) {
            Ok(n) => self.tip(&format!("已暂存 {n} 项")),
            Err(_) => self.tip("文件暂存失败"),
        }
    }
    pub(super) fn tool(&mut self, tool: Tool) -> Result<()> {
        if let Some(mirror) = &self.mirror
            && !matches!(tool, Tool::Clipboard | Tool::Output | Tool::Shelf)
        {
            mirror.send(screens::Request::Tool(tool));
            return Ok(());
        }
        let p = self.settings.preferences;
        let mut c = p.workspace;
        self.settings_message = None;
        let mut follow = p.follow_cursor_monitor;
        let owner = self
            .main_window
            .as_ref()
            .map_or(self.surface.0, AppWindow::hwnd);
        match tool {
            Tool::ShowScenes | Tool::ShowModules => {
                self.open_main(Feature::Dock)?;
                if let Some(w) = &mut self.main_window {
                    w.section_open(if tool == Tool::ShowScenes {
                        app_window::Section::Tools
                    } else {
                        app_window::Section::Modules
                    });
                }
                return Ok(());
            }
            Tool::Auto | Tool::Smart => {
                self.menu_action(if tool == Tool::Auto {
                    MenuAction::AutoHide
                } else {
                    MenuAction::SmartHide
                })?;
                return Ok(());
            }
            Tool::Welcome(hide) => {
                if self.taskbar(hide)?
                    && self
                        .settings
                        .set_preference("WelcomeCompleted", true.into())
                        .is_ok()
                {
                    self.settings.welcome = false;
                }
                return Ok(());
            }
            Tool::SetKey(code) => {
                if !self.fixture && self.enabled && !self.hotkey.sync(self.surface.0, code) {
                    self.hotkey.sync(self.surface.0, c.hotkey);
                    self.settings_message = Some(("快捷键已被占用，请换一个组合。", true));
                    return Ok(());
                }
                c.change(tool);
            }
            Tool::Follow => {
                follow = !follow;
                c.mirrors = false;
            }
            Tool::Monitor => c.monitor = screens::next(c.monitor),
            Tool::Mirrors => {
                follow = false;
                c.change(tool);
            }
            Tool::Configure(kind) => {
                self.open_main(Feature::Widgets)?;
                if let Some(window) = &mut self.main_window {
                    window.edit_widget(kind);
                }
                return Ok(());
            }
            Tool::Clipboard | Tool::Shelf | Tool::Output => {
                if crate::workspace::dialog::open(
                    tool,
                    &self.settings.root,
                    self.dock_anchor(),
                    self.work,
                    self.monitor_scale,
                )
                .is_err()
                {
                    self.tip("无法打开工具");
                    self.settings_message =
                        Some(("无法打开工具，请检查 Windows PowerShell。", true));
                }
                return Ok(());
            }
            Tool::Scene(mode) => {
                if mode > 0 && c.scene_lights && !p.lighting_enabled {
                    self.settings_message =
                        Some(("请先在概览启用米家灯光，或关闭灯光联动。", true));
                    return Ok(());
                }
                let player = self
                    .all_tiles
                    .iter()
                    .filter_map(|t| t.app.image_path.as_ref())
                    .find(|p| {
                        matches!(
                            std::path::Path::new(p)
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("")
                                .to_ascii_lowercase()
                                .as_str(),
                            "wallpaper32.exe" | "wallpaper64.exe"
                        )
                    })
                    .cloned();
                self.settings_message = Some(self.scene.set(
                    mode,
                    c,
                    &Details::load(&self.settings.root).output,
                    player,
                ));
                self.reflow()?;
                return Ok(());
            }
            Tool::Backup
            | Tool::Restore
            | Tool::ExportTheme
            | Tool::ImportTheme
            | Tool::Diagnostics
            | Tool::Reset => {
                self.save_appearance()?;
                let report = serde_json::json!({
                    "version":crate::updates::VERSION,"scale":self.monitor_scale,
                    "screen":[self.screen.right-self.screen.left,self.screen.bottom-self.screen.top],
                    "pins":self.settings.pins.len(),"dock":self.enabled,"taskbar_guard":self.taskbar_guard.is_some(),
                    "taskbar_error":self.taskbar_error,"settings_write_failed":self.settings_error.is_some(),
                    "shortcut_registered":self.hotkey.bound.is_some(),"scene":self.scene.active,
                    "private_memory_bytes":crate::counters().0,
                });
                self.settings_message =
                    match crate::workspace::backup::run(&mut self.settings, owner, tool, report) {
                        Ok(Some(msg)) => {
                            self.light = light_theme(self.settings.preferences.theme);
                            self.queue_window_scan();
                            self.reflow()?;
                            self.sample_backdrop();
                            Some((msg, false))
                        }
                        Ok(None) => None,
                        Err(_) => Some(("操作失败，请检查文件格式、大小或目录写入权限。", true)),
                    };
                return Ok(());
            }
            _ => {
                c.change(tool);
            }
        }
        if self
            .settings
            .set_preferences(&[
                ("Workspace", serde_json::json!(c)),
                ("FollowCursorMonitor", follow.into()),
            ])
            .is_err()
        {
            self.settings_message = Some(("无法保存设置。", true));
        } else {
            if tool == Tool::Everything
                && c.everything
                && crate::start_panel::everything::executable().is_none()
            {
                self.settings_message = Some((
                    "未找到 es.exe，请放入 Pudding 或 Everything 安装目录。当前使用 Windows 索引。",
                    true,
                ));
            }
            self.reflow()?;
        }
        Ok(())
    }
}

fn store_files(settings: &Settings, files: &[PathBuf]) -> std::io::Result<usize> {
    let mut all: Vec<PathBuf> = match std::fs::read(settings.root.join("shelf.json")) {
        Ok(raw) => serde_json::from_slice(&raw)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    let before = all.len();
    for file in files {
        if all.len() >= 512 {
            break;
        }
        if file.is_absolute() && !all.contains(file) {
            all.push(file.clone());
        }
    }
    if all.len() != before {
        settings.save_json("shelf.json", &all)?;
    }
    Ok(all.len() - before)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shelf_stores_unique_references_and_preserves_the_source() {
        use std::fs;
        let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }
            .unwrap()
            .to_u128();
        let root = std::env::temp_dir().join(format!("pudding-shelf-{id}"));
        let settings = Settings::new(root.clone(), root.join("no-style"));
        fs::create_dir_all(&root).unwrap();
        let file = root.join("示例 文档.txt");
        fs::write(&file, "source").unwrap();
        assert_eq!(
            store_files(
                &settings,
                &[file.clone(), file.clone(), PathBuf::from("relative")]
            )
            .unwrap(),
            1
        );
        assert_eq!(
            store_files(&settings, std::slice::from_ref(&file)).unwrap(),
            0
        );
        let shelf = root.join("shelf.json");
        let saved: Vec<PathBuf> = serde_json::from_slice(&fs::read(&shelf).unwrap()).unwrap();
        assert_eq!(saved, vec![file.clone()]);
        fs::write(&shelf, "invalid").unwrap();
        assert!(store_files(&settings, &[root.clone()]).is_err());
        assert_eq!(fs::read_to_string(&shelf).unwrap(), "invalid");
        fs::remove_file(&shelf).unwrap();
        assert_eq!(fs::read_to_string(file).unwrap(), "source");
        fs::remove_dir_all(root).unwrap();
    }
}
