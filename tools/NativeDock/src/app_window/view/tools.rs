use super::*;
use crate::workspace::{SCENE, TEXT, Tool, key_label};

impl Paint<'_> {
    pub(super) fn setting_row(
        &mut self,
        x: f32,
        r: f32,
        y: f32,
        label: &str,
        tool: Tool,
        on: bool,
    ) {
        self.text(label, [x + 20., y, r - 78., y + 48.], 0, self.c.text);
        self.switch(r - 62., y + 24., on, Hit::Tool(tool), true);
    }
    pub(super) fn pair(&mut self, x: f32, r: f32, y: f32, label: &str, options: [(&str, Tool); 2]) {
        self.text(label, [x + 20., y, r - 230., y + 54.], 0, self.c.text);
        for (i, (title, action)) in options.into_iter().enumerate() {
            let l = r - 224. + i as f32 * 106.;
            self.button(
                title,
                [l, y + 11., l + 98., y + 43.],
                Hit::Tool(action),
                true,
                false,
            );
        }
    }
    pub(super) fn behavior(&mut self, x: f32, r: f32, y: f32, model: &Model<'_>) {
        let p = model.settings.preferences;
        let c = p.workspace;
        let welcome = model.settings.welcome;
        let h = if welcome { 126. } else { 0. };
        let mut y = y - self.page_scroll(y + 599. + h);
        if welcome {
            self.card([x, y, r, y + 112.]);
            self.text(
                "欢迎使用 Pudding",
                [x + 20., y + 9., r - 18., y + 37.],
                3,
                self.c.text,
            );
            self.text(
                "可以保留原任务栏，也可让 Dock 接替它。退出 Pudding 会恢复任务栏。",
                [x + 20., y + 36., r - 10., y + 59.],
                1,
                self.c.quiet,
            );
            self.button(
                "保留任务栏",
                [x + 20., y + 66., x + 124., y + 98.],
                Hit::Tool(Tool::Welcome(false)),
                true,
                true,
            );
            self.button(
                "使用 Dock 隐藏任务栏",
                [x + 134., y + 66., x + 304., y + 98.],
                Hit::Tool(Tool::Welcome(true)),
                model.enabled,
                false,
            );
            y += h;
        }
        self.text("桌面集成", [x + 2., y, r, y + 22.], 6, self.c.quiet);
        self.card([x, y + 29., r, y + 341.]);
        self.text(
            "隐藏 Windows 任务栏",
            [x + 20., y + 38., r - 80., y + 64.],
            0,
            self.c.text,
        );
        self.text(
            "恢复快捷键 Ctrl + Alt + Shift + F10",
            [x + 20., y + 63., r - 80., y + 84.],
            1,
            self.c.quiet,
        );
        self.switch(r - 62., y + 61., model.taskbar, Hit::Taskbar, model.enabled);
        self.tile([x + 20., y + 92., r - 20., y + 93.], 0., self.c.divider);
        self.text(
            "显示通知图标",
            [x + 20., y + 94., r - 80., y + 142.],
            0,
            self.c.text,
        );
        self.switch(r - 62., y + 118., p.show_notification_bell, Hit::Bell, true);
        self.text(
            "显示回收站",
            [x + 20., y + 142., r - 80., y + 190.],
            0,
            self.c.text,
        );
        self.switch(r - 62., y + 166., p.show_recycle_bin, Hit::RecycleBin, true);
        self.text(
            "显示音乐播放器",
            [x + 20., y + 190., r - 80., y + 238.],
            0,
            self.c.text,
        );
        self.switch(r - 62., y + 214., p.show_music_player, Hit::MusicPlayer, true);
        self.setting_row(
            x,
            r,
            y + 238.,
            "自动隐藏 Dock",
            Tool::Auto,
            p.auto_hide_dock,
        );
        self.setting_row(
            x,
            r,
            y + 286.,
            "窗口遮挡时智能隐藏",
            Tool::Smart,
            p.smart_hide_dock,
        );
        self.text("多显示器", [x + 2., y + 358., r, y + 380.], 6, self.c.quiet);
        self.card([x, y + 388., r, y + 538.]);
        self.setting_row(
            x,
            r,
            y + 390.,
            "跟随鼠标所在屏幕",
            Tool::Follow,
            p.follow_cursor_monitor,
        );
        self.setting_row(
            x,
            r,
            y + 438.,
            "每块屏幕都显示 Dock",
            Tool::Mirrors,
            c.mirrors,
        );
        self.text(
            "固定到显示器",
            [x + 20., y + 486., r - 182., y + 534.],
            0,
            self.c.text,
        );
        let label = if c.monitor == 0 {
            "主屏幕".to_owned()
        } else {
            format!("显示器 {}", c.monitor)
        };
        self.button(
            &label,
            [r - 160., y + 494., r - 20., y + 526.],
            Hit::Tool(Tool::Monitor),
            !p.follow_cursor_monitor && !c.mirrors,
            false,
        );
        self.card([x, y + 554., r, y + 606.]);
        self.text(
            "随 Windows 登录启动",
            [x + 20., y + 554., r - 80., y + 606.],
            0,
            self.c.text,
        );
        self.switch(r - 62., y + 580., model.startup, Hit::Startup, true);
    }

    pub(super) fn modules(&mut self, x: f32, r: f32, y: f32, model: &Model<'_>) {
        let c = model.settings.preferences.workspace;
        let start = y - self.page_scroll(y + 340.);
        self.card([x, start, r, start + 54.]);
        self.setting_row(
            x,
            r,
            start + 3.,
            "在开始按钮旁显示搜索",
            Tool::SearchButton,
            c.contains(crate::workspace::Module::Search),
        );
        let y = start + 74.;
        self.text(
            "搜索与内容",
            [x + 2., y, r, y + 22.],
            6,
            self.c.quiet,
        );
        self.card([x, y + 30., r, y + 254.]);
        self.text(
            "全局搜索快捷键",
            [x + 20., y + 36., r - 220., y + 84.],
            0,
            self.c.text,
        );
        let key = key_label(c.hotkey).unwrap_or_default();
        self.button(
            if self.state.recording {
                "请按组合键"
            } else {
                &key
            },
            [r - 210., y + 44., r - 20., y + 76.],
            Hit::Tool(Tool::Hotkey),
            true,
            self.state.recording,
        );
        if self.state.recording {
            self.text(
                "Esc 取消 · 退格清除",
                [x + 170., y + 36., r - 220., y + 84.],
                1,
                self.c.quiet,
            );
        }
        self.setting_row(
            x,
            r,
            y + 85.,
            "优先使用 Everything（需要 es.exe）",
            Tool::Everything,
            c.everything,
        );
        self.setting_row(
            x,
            r,
            y + 134.,
            "性能监控显示 NVIDIA 显卡温度",
            Tool::Gpu,
            c.gpu,
        );
        self.pair(
            x,
            r,
            y + 184.,
            "文字区内容",
            [
                (TEXT[c.text as usize], Tool::Text),
                ("编辑待办", Tool::Configure(crate::desktop_clock::layout::Widget::Task)),
            ],
        );
    }

    pub(super) fn tools(&mut self, x: f32, r: f32, y: f32, model: &Model<'_>) {
        let c = model.settings.preferences.workspace;
        let y = y - self.page_scroll(y + 570.);
        self.text("场景模式", [x + 2., y, r, y + 22.], 6, self.c.quiet);
        self.card([x, y + 30., r, y + 326.]);
        let w = (r - x - 32.) / 5.;
        for (i, name) in SCENE.iter().enumerate() {
            let l = x + 16. + i as f32 * w;
            self.button(
                name,
                [l + 3., y + 46., l + w - 3., y + 80.],
                Hit::Tool(Tool::Scene(i as u8)),
                model.enabled,
                model.scene == i as u8,
            );
        }
        self.text(
            "场景会调整 Dock 隐藏方式。下列联动在下次切换时生效。",
            [x + 20., y + 86., r - 12., y + 110.],
            1,
            self.c.quiet,
        );
        self.setting_row(
            x,
            r,
            y + 115.,
            "联动音量与自选输出设备",
            Tool::Audio,
            c.scene_audio,
        );
        self.setting_row(x, r, y + 163., "联动米家灯光", Tool::Lights, c.scene_lights);
        self.setting_row(
            x,
            r,
            y + 211.,
            "暂停动态壁纸，恢复时继续播放",
            Tool::Wallpaper,
            c.scene_wallpaper,
        );
        self.setting_row(
            x,
            r,
            y + 259.,
            "联动 Windows 专注，静音 Pudding 更新通知",
            Tool::Quiet,
            c.scene_quiet,
        );
        self.card([x, y + 342., r, y + 566.]);
        self.pair(
            x,
            r,
            y + 346.,
            "场景与内容",
            [("输出设备", Tool::Output), ("快捷工具", Tool::ShowModules)],
        );
        self.pair(
            x,
            r,
            y + 399.,
            "配置与灯光预设",
            [("备份配置", Tool::Backup), ("恢复配置", Tool::Restore)],
        );
        self.pair(
            x,
            r,
            y + 452.,
            "外观主题",
            [
                ("导出主题", Tool::ExportTheme),
                ("导入主题", Tool::ImportTheme),
            ],
        );
        self.pair(
            x,
            r,
            y + 505.,
            "故障排查",
            [("导出诊断", Tool::Diagnostics), ("恢复默认", Tool::Reset)],
        );
    }
}
