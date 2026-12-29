use super::*;
use crate::desktop_clock::{
    launcher::{self, Entry, Shortcut},
    layout::APPS,
};
use windows::core::HSTRING;

#[derive(Default)]
pub(super) struct Picker {
    pub target: Option<Widget>,
    pub items: Vec<Shortcut>,
    pub naming: bool,
    pub name: String,
    pub error: Option<&'static str>,
}

impl Picker {
    pub fn contains(&self, app: &App) -> bool {
        self.items.iter().any(|s| s.app.id == app.id)
    }
    pub fn existing_location(
        &self,
        app: &App,
        layout: &DesktopLayout,
        launchers: &launcher::Library,
    ) -> Option<String> {
        for k in APPS {
            if Some(k) == self.target || !layout.get(k).enabled {
                continue;
            }
            let id = layout.arrangement.app_id(k);
            if let Some(entry) = launchers.get(id)
                && entry.items.iter().any(|s| s.app.id == app.id)
            {
                return Some(if entry.folder {
                    format!("已在「{}」", entry.name)
                } else {
                    "已在桌面".into()
                });
            }
        }
        None
    }
    pub fn capacity(&self, layout: &DesktopLayout) -> usize {
        APPS.into_iter().filter(|&k| !layout.get(k).enabled).count()
            + usize::from(self.target.is_some())
    }
}
impl AppWindow {
    pub(super) fn set_search(&mut self, text: &str) {
        self.state.query = text.to_string();
        self.state.scroll = 0.;
        unsafe {
            let _ = SetWindowTextW(self.edit.0, &HSTRING::from(text));
        }
        self.state.focus = None;
        self.invalidate();
    }

    pub(super) fn pick_apps(&mut self, hit: Hit, model: &Model<'_>) -> Option<Action> {
        let mut layout = model.desktop_layout();
        match hit {
            Hit::PickApps(target) => {
                let mut picker = Picker {
                    target,
                    ..Default::default()
                };
                if let Some(k) = target
                    && let Some(entry) = model.info.launchers.get(layout.arrangement.app_id(k))
                {
                    picker.items = entry.items.clone();
                    if entry.folder {
                        picker.name = entry.name.clone();
                    }
                }
                self.state.picker = Some(picker);
                self.state.group = AppGroup::All;
                self.set_search("");
                if self.state.catalog.apps.is_empty() {
                    self.scan_catalog(&model.settings.pins);
                }
                self.filter(model.settings);
            }
            Hit::ChooseApp(index) => {
                let app = self.state.catalog.apps.get(index)?;
                let picker = self.state.picker.as_mut()?;
                picker.error = None;
                if picker.contains(app) {
                    picker.items.retain(|s| s.app.id != app.id);
                } else if picker
                    .existing_location(app, &layout, &model.info.launchers)
                    .is_some()
                {
                    picker.error = Some("该应用已在桌面上，无需重复添加");
                } else if picker.items.len() < launcher::MAX_FOLDER_ITEMS {
                    picker.items.push(Shortcut {
                        app: app.clone(),
                        icon: self.state.catalog.icon_source(app).to_string(),
                    });
                } else {
                    picker.error = Some("每个文件夹最多 9 个应用，桌面直接点击启动");
                }
            }
            Hit::RemoveChoice(index) => {
                let picker = self.state.picker.as_mut()?;
                picker.error = None;
                if index < picker.items.len() {
                    picker.items.remove(index);
                }
            }
            Hit::RenameFolder => {
                let picker = self.state.picker.as_mut()?;
                if !picker.naming {
                    picker.naming = true;
                    let name = picker.name.clone();
                    self.set_search(&name);
                }
                return None;
            }
            Hit::CancelApps => {
                if let Some(picker) = &mut self.state.picker
                    && picker.naming
                {
                    picker.naming = false;
                    picker.name = self.state.query.clone();
                    self.set_search("");
                    self.filter(model.settings);
                } else {
                    self.state.picker = None;
                    self.set_search("");
                }
            }
            Hit::DeleteApp => {
                let k = self.state.picker.take()?.target?;
                layout.arrangement.assign(k, 0);
                layout.arrangement.custom = true;
                layout.remember(&layout.arrange(crate::desktop_clock::layout::desktop_display()));
                self.state.selection = Selection::default();
                self.state.selected_card = Widget::Clock;
                self.set_search("");
                return Some(Action::DesktopApps(layout, Vec::new()));
            }
            Hit::AddApps(folder) => {
                let picker = self.state.picker.as_mut()?;
                if picker.items.is_empty() {
                    return None;
                }
                let make_folder = folder && picker.items.len() >= 2;
                let entries = if make_folder {
                    let raw = if picker.naming {
                        self.state.query.trim()
                    } else {
                        picker.name.trim()
                    };
                    let name = if raw.is_empty() {
                        "应用文件夹".into()
                    } else {
                        raw.chars().take(24).collect()
                    };
                    vec![Entry {
                        name,
                        folder: true,
                        items: picker.items.clone(),
                    }]
                } else {
                    picker
                        .items
                        .iter()
                        .map(|s| Entry {
                            name: s.app.name.clone(),
                            folder: false,
                            items: vec![s.clone()],
                        })
                        .collect()
                };
                let Some(first) = launcher::add(&mut layout, &entries, picker.target) else {
                    picker.error = Some("桌面位置不足，可将多个应用合并到一个文件夹。");
                    return None;
                };
                layout.arrangement.custom = true;
                let grid = layout.arrange(crate::desktop_clock::layout::desktop_display());
                if !grid.editable {
                    picker.error = Some("网格空间不足，请缩小组件或合并为文件夹。");
                    return None;
                }
                layout.remember(&grid);
                self.state.picker = None;
                self.state.layout_open = true;
                self.set_search("");
                let mut selection = Selection::one(first);
                for k in APPS {
                    if !selection.contains(k)
                        && layout.get(k).enabled
                        && model.settings.preferences.workspace.arrangement.app_id(k) == 0
                    {
                        selection.toggle(k);
                    }
                }
                self.state.select(selection, first);
                return Some(Action::DesktopApps(layout, entries));
            }
            _ => {}
        }
        self.invalidate();
        None
    }

    pub fn open_app_picker(&mut self, target: Widget, model: &Model<'_>) {
        self.navigate(Feature::Widgets);
        let _ = self.pick_apps(Hit::PickApps(Some(target)), model);
    }
}
