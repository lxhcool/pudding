use super::*;
use crate::{
    desktop_clock::{
        cards,
        layout::{ALL, Category, Corner, GALLERY, Layout as DesktopLayout, LayoutPreset, Shape, Widget},
    },
    workspace::{
        Tool,
        backup::design::{self, Command, Design},
    },
};
use windows::Win32::System::SystemInformation::GetLocalTime;

impl Paint<'_> {
    pub(super) fn app_picker(&mut self, model: &Model<'_>, loading: bool) -> Placements {
        let picker = self.state.picker.as_ref().unwrap();
        let x = CONTENT;
        let r = self.width - 28.;
        let layout = DesktopLayout::current(&model.settings.preferences);
        let capacity = picker.capacity(&layout);
        let n = picker.items.len();
        let editing = picker.target.is_some();
        self.text(
            if picker.naming {
                "重命名文件夹"
            } else if editing {
                "管理桌面应用"
            } else {
                "添加桌面应用"
            },
            [x, 63., r - 310., 107.],
            4,
            self.c.text,
        );
        if picker.naming {
            self.button(
                "返回",
                [r - 208., 68., r - 114., 102.],
                Hit::CancelApps,
                true,
                false,
            );
            self.button(
                "保存文件夹",
                [r - 106., 68., r, 102.],
                Hit::AddApps(true),
                n >= 2 && capacity > 0,
                true,
            );
        } else if editing {
            self.button(
                "取消",
                [r - 312., 68., r - 236., 102.],
                Hit::CancelApps,
                true,
                false,
            );
            if n >= 2 {
                self.button(
                    "改名",
                    [r - 228., 68., r - 152., 102.],
                    Hit::RenameFolder,
                    true,
                    false,
                );
                self.button(
                    "保存文件夹",
                    [r - 144., 68., r, 102.],
                    Hit::AddApps(true),
                    capacity > 0,
                    true,
                );
            } else if n == 1 {
                self.button(
                    "保存",
                    [r - 106., 68., r, 102.],
                    Hit::AddApps(false),
                    capacity > 0,
                    true,
                );
            } else {
                self.button(
                    "从桌面移除",
                    [r - 114., 68., r, 102.],
                    Hit::DeleteApp,
                    true,
                    true,
                );
            }
        } else {
            self.button(
                "取消",
                [r - 312., 68., r - 236., 102.],
                Hit::CancelApps,
                true,
                false,
            );
            if n >= 2 {
                self.button(
                    "逐个放置",
                    [r - 228., 68., r - 134., 102.],
                    Hit::AddApps(false),
                    n <= capacity,
                    false,
                );
                self.button(
                    "合并为文件夹",
                    [r - 126., 68., r, 102.],
                    Hit::AddApps(true),
                    capacity > 0,
                    true,
                );
            } else {
                self.button(
                    "添加到桌面",
                    [r - 114., 68., r, 102.],
                    Hit::AddApps(false),
                    n == 1 && capacity > 0,
                    true,
                );
            }
        }
        let note = if picker.naming {
            "输入文件夹名称，留空使用「应用文件夹」。".into()
        } else if editing {
            let title = if picker.name.trim().is_empty() {
                "应用文件夹"
            } else {
                picker.name.trim()
            };
            format!("当前已选 {n} / 9 个（{title}）。勾选完直接点保存，删至 1 个自动转为单应用。")
        } else {
            format!("已选 {n} / 9 个，选 1 个直接添加，选 2–9 个可一键合并为文件夹。")
        };
        self.text(
            picker.error.unwrap_or(&note),
            [x, 109., r - 112., 138.],
            0,
            if picker.error.is_some() {
                self.c.danger
            } else {
                self.c.quiet
            },
        );
        if editing && !picker.naming && n > 0 {
            self.button(
                "从桌面移除",
                [r - 106., 109., r, 139.],
                Hit::DeleteApp,
                true,
                false,
            );
        }
        self.box_(
            [x, 148., r, 186.],
            9.,
            self.c.control,
            self.c.control_border,
        );
        self.text(
            if picker.naming { "名称" } else { "搜索" },
            [x + 12., 148., x + 55., 186.],
            0,
            self.c.quiet,
        );
        if !self.state.query.is_empty() {
            self.center("×", [r - 34., 149., r - 4., 185.], 2, self.c.quiet);
            self.hit(Hit::ClearSearch, [r - 34., 149., r - 4., 185.], true);
        }
        let mut list_top = 199.;
        if !picker.naming && n > 0 {
            let mut cx = x;
            let cy = 196.;
            let chip_h = 28.;
            for (i, item) in picker.items.iter().enumerate() {
                let short: String = if item.app.name.chars().count() > 6 {
                    item.app.name.chars().take(5).collect::<String>() + "…"
                } else {
                    item.app.name.clone()
                };
                let chip_w = ((short.chars().count() as f32) * 11. + 32.).clamp(66., 128.);
                if cx + chip_w > r {
                    break;
                }
                let hit = Hit::RemoveChoice(i);
                let rect = [cx, cy, cx + chip_w, cy + chip_h];
                self.box_(
                    rect,
                    7.,
                    if self.active(hit) {
                        self.c.hover
                    } else {
                        self.c.accent_soft
                    },
                    self.c.accent,
                );
                self.text(&short, [cx + 8., cy, cx + chip_w - 22., cy + chip_h], 1, self.c.text);
                self.center("×", [cx + chip_w - 22., cy, cx + chip_w - 4., cy + chip_h], 1, self.c.accent);
                self.hit(hit, rect, true);
                cx += chip_w + 6.;
            }
            list_top = 234.;
        }
        let count = if picker.naming {
            n
        } else {
            self.state.match_indices.len()
        };
        let offset = self.page_scroll(list_top + count.div_ceil(3) as f32 * 59.);
        let w = (r - x - 20.) / 3.;
        self.clip([x, list_top - 6., r, self.height]);
        if count == 0 {
            self.center(
                if loading {
                    "正在读取应用…"
                } else {
                    "没有匹配的应用"
                },
                [x, list_top + 17., r, list_top + 71.],
                2,
                self.c.quiet,
            );
        }
        for i in 0..count {
            let l = x + (i % 3) as f32 * (w + 10.);
            let t = list_top + (i / 3) as f32 * 59. - offset;
            if t + 50. < list_top - 6. || t > self.height {
                continue;
            }
            let (app, hit) = if picker.naming {
                (&picker.items[i].app, Hit::RemoveChoice(i))
            } else {
                let index = self.state.match_indices[i];
                (&self.state.catalog.apps[index], Hit::ChooseApp(index))
            };
            let active = picker.contains(app);
            let existing = if !picker.naming && !active {
                picker.existing_location(app, &layout, &model.info.launchers)
            } else {
                None
            };
            let locked = existing.is_some();
            let rect = [l, t, l + w, t + 50.];
            self.box_(
                rect,
                9.,
                if active {
                    self.c.accent_soft
                } else if locked {
                    self.c.elevated
                } else if self.active(hit) {
                    self.c.hover
                } else {
                    self.c.surface
                },
                if active { self.c.accent } else { self.c.border },
            );
            if t + 11. >= list_top - 6. && t + 39. <= self.height {
                self.icon(app, [l + 11., t + 11., l + 39., t + 39.]);
            }
            let text_right = if locked { l + w - 76. } else { l + w - 30. };
            self.text(
                &app.name,
                [l + 49., t, text_right, t + 50.],
                0,
                if locked { self.c.quiet } else { self.c.text },
            );
            if let Some(badge) = existing {
                self.text(
                    &badge,
                    [l + w - 76., t, l + w - 8., t + 50.],
                    1,
                    self.c.quiet,
                );
            } else if active {
                self.center(
                    if picker.naming { "×" } else { "✓" },
                    [l + w - 30., t, l + w - 4., t + 50.],
                    2,
                    self.c.accent,
                );
            }
            self.hit(hit, rect, !locked);
            if !locked {
                self.focus(hit, rect);
            }
        }
        self.unclip();
        Placements {
            search: Some([x + 59., 156., r - 35., 179.]),
            ..Default::default()
        }
    }
    fn widget_store(&mut self, model: &Model<'_>, layout: DesktopLayout) -> Result<()> {
        let x = CONTENT;
        let r = self.width - 28.;
        let top = 116.;
        let left_w = ((r - x) * 0.36).clamp(206., 252.);
        let split_x = x + left_w;
        let rx = split_x + 16.;
        use crate::app_window::{Field, FormAction};
        let cat = self.state.widget_category;
        let filtered: Vec<Widget> = GALLERY.into_iter().filter(|&k| self.state.in_category(k)).collect();
        let active = self.state.selected_card;
        let clear = !self.state.widget_search.is_empty();
        self.form_field(Field::Filter, "搜索组件或功能…", [x, top, split_x - if clear { 32. } else { 0. }, top + 32.]);
        if clear {
            self.button("×", [split_x-28., top, split_x, top+32.], Hit::Form(FormAction::ClearFilter), true, false);
        }
        let top = top + 39.;
        let pill_w = (left_w - 16.) / Category::ALL.len() as f32;
        for (i, c) in Category::ALL.into_iter().enumerate() {
            let px0 = x + i as f32 * (pill_w + 4.);
            self.segment(
                c.label(),
                [px0, top, px0 + pill_w, top + 28.],
                Hit::WidgetCategory(c),
                cat == c,
            );
        }

        // Left sidebar: scrollable widget list
        let list_top = top + 36.;
        let row_h = 56.;
        let row_gap = 6.;
        let content_bottom = list_top + filtered.len() as f32 * (row_h + row_gap) + 12.;
        let offset = self.page_scroll(content_bottom);
        self.clip([x, list_top, split_x, self.height - 10.]);
        if filtered.is_empty() {
            self.center("没有匹配的组件", [x, list_top, split_x, list_top+48.], 0, self.c.quiet);
        }
        for (i, kind) in filtered.iter().copied().enumerate() {
            let ry = list_top - offset + i as f32 * (row_h + row_gap);
            if ry + row_h < list_top || ry > self.height {
                continue;
            }
            let rect = [x, ry, split_x, ry + row_h];
            let hit = Hit::StoreSelect(kind);
            let selected = kind == active;
            let draft = self.state.drafts.iter().any(|edit| edit.kind == kind);
            let enabled = layout.get(kind).enabled;
            if selected {
                self.box_(rect, 11., self.c.elevated, self.c.control_border);
            } else if self.active(hit) {
                self.tile(rect, 11., self.c.surface);
            }
            self.hit(hit, rect, true);
            self.focus(hit, rect);
            self.widget_badge(kind, x + 27., ry + 28.);
            let ink = if selected { self.c.accent } else { self.c.text };
            let end = if draft || enabled { split_x - 61. } else { split_x - 8. };
            self.text(kind.name(), [x + 55., ry + 6., end, ry + 28.], if selected { 2 } else { 0 }, ink);
            if draft || enabled {
                let badge = [split_x - 58., ry + 8., split_x - 9., ry + 27.];
                let (label, color, bg) = if draft {
                    ("草稿", self.c.accent, self.c.accent_soft)
                } else {
                    ("已添加", rgb(0x6bdbb2), rgb(0x1d3835))
                };
                self.tile(badge, 6., bg);
                self.center(label, badge, 1, color);
            }
            let count = Shape::gallery_options(kind, layout.gallery_shape(kind)).len();
            self.text(
                &format!("{}  ·  {count} 种尺寸", kind.category().label()),
                [x + 55., ry + 28., split_x - 6., ry + 49.],
                1, self.c.muted,
            );
        }
        self.unclip();

        self.widget_editor(model, layout, rx, r)
    }

    pub(super) fn widgets(&mut self, model: &Model<'_>) -> Result<()> {
        let x = CONTENT;
        let r = self.width - 28.;
        let design = self
            .state
            .pending
            .unwrap_or_else(|| Design::current(model.settings));
        let preview = self.state.pending.is_some();
        let mut layout = design.layout.with_launchers(&model.info.launchers);
        layout.arrangement.custom = true;
        let selected = self.state.selected_card;
        let count = layout.count();
        let group = self.state.selection;
        let multiple = group.len() > 1;
        let expanded = true;
        let drag = self.state.widget_drag.filter(|drag| drag.moving);
        let sample = count == 0 && !preview && drag.is_none();
        let action = |cmd| Hit::Design(cmd);
        if preview {
            self.text("预览搭配", [x, 63., x + 128., 107.], 4, self.c.text);
            self.button(
                "取消",
                [r - 192., 68., r - 110., 102.],
                Hit::CancelDesign,
                true,
                false,
            );
            self.button(
                "应用搭配",
                [r - 100., 68., r, 102.],
                action(Command::Apply),
                true,
                true,
            );
        } else {
            // Clean 2-tab switcher: 桌面排版 | 组件商店
            self.box_([x, 62., x + 206., 96.], 9., self.c.elevated, self.c.border);
            self.segment(
                "桌面排版",
                [x + 3., 65., x + 103., 93.],
                Hit::WidgetTab(0),
                self.state.widget_tab == 0,
            );
            self.segment(
                "组件商店",
                [x + 103., 65., x + 203., 93.],
                Hit::WidgetTab(1),
                self.state.widget_tab == 1,
            );
            if self.state.widget_tab == 0 && design::can_undo(model.settings) {
                self.button(
                    "撤销",
                    [r - 166., 64., r - 108., 96.],
                    action(Command::Undo),
                    true,
                    false,
                );
            }
            self.button(
                "添加应用",
                [r - 100., 64., r, 96.],
                Hit::PickApps(None),
                true,
                false,
            );
            if self.state.widget_tab == 1 {
                return self.widget_store(model, layout);
            }
        }
        let custom = true;
        if !preview {
            // Single clean toolbar row: 4 layout presets on left, show-names switch on right
            let presets = [
                ("居中画廊", LayoutPreset::Station),
                ("左侧专注", LayoutPreset::LeftDock),
                ("右侧边栏", LayoutPreset::RightDock),
                ("左右双翼", LayoutPreset::SplitSides),
            ];
            let mut px = x;
            let pw = ((r - x - 134.) / 4.).clamp(70., 88.);
            for (label, preset) in presets {
                self.button(
                    label,
                    [px, 104., px + pw, 134.],
                    Hit::Preset(preset),
                    count > 0,
                    false,
                );
                px += pw + 8.;
            }
            self.text("显示名称", [r - 104., 104., r - 44., 134.], 1, self.c.quiet);
            self.switch(r - 42., 119., layout.arrangement.names, Hit::Names, true);
        }
        let display = crate::desktop_clock::layout::desktop_display();
        let screen = display.1;
        let sw = (screen.right - screen.left).max(1) as f32;
        let sh = (screen.bottom - screen.top).max(1) as f32;
        let top = if preview { 110. } else { 144. };
        let expanded_h = if preview {
            (self.height - 240.).max(220.)
        } else {
            ((r - x) * sh / sw).min((self.height - 294.).max(230.))
        };
        let stage_h = expanded_h;
        let has_sizes = !preview && !(multiple || group.len() == 0);
        let footer = if !preview { 132. } else { 0. };
        let bottom = top + stage_h + footer + 14.;
        let offset = self.page_scroll(bottom);
        self.clip([x, top, r, self.height - 1.]);
        let y = top - offset;
        let time = unsafe { GetLocalTime() };
        let canvas = &self.frame.canvas;
        let end = y + stage_h + footer;
        // Keep the unscrolled drop rectangle available even before the
        // first repaint after a gallery drag expands the editor.
        let scale = ((r - x) / sw).min(expanded_h / sh);
        let l = x + (r - x - sw * scale) * 0.5;
        let inset = (expanded_h - sh * scale) * 0.5;
        let t = y + inset;
        let stage = [l, t, l + sw * scale, t + sh * scale];
        if !preview {
            self.frame.widget_stage.set(Some(stage));
            self.frame.gallery_stage.set(Some([
                l,
                top + inset,
                l + sw * scale,
                top + inset + sh * scale,
            ]));
        }
        if expanded {
            let split = r;
            let px = self.scale([x, y, split, y + stage_h]);
            let bg = canvas.gradient_between(
                [px[0], px[3]],
                [px[2], px[1]],
                &[
                    (0., rgb(0x493d51)),
                    (0.65, rgb(0x212232)),
                    (1., rgb(0x171822)),
                ],
            )?;
            canvas.fill_gradient(px, 12. * self.scale, &bg);
            if (stage[0] - x).abs() > 20. || (stage[1] - y).abs() > 20. {
                canvas.stroke(
                    self.scale(stage),
                    3. * self.scale,
                    self.scale,
                    rgba_color([255, 255, 255, 45]),
                );
            }
            let mid = (l + stage[2]) * 0.5;
            let baseline = stage[3] - scale * 10.;
            let du = (scale * design.dock_scale() * display.2 as f32).min((stage[2] - l) / 400.);
            self.tile(
                [
                    mid - 159. * du,
                    baseline - 52. * du,
                    mid + 159. * du,
                    baseline,
                ],
                15. * du,
                if design.theme() == 2 || (design.theme() == 0 && model.light) {
                    [235, 239, 244, 210]
                } else {
                    [10, 11, 14, 219]
                },
            );
            for (i, c) in [
                0x8b94ab, 0x3799f4, 0x33b591, 0xf6bc53, 0xe56574, 0x7194e4, 0x989cae,
            ]
            .into_iter()
            .enumerate()
            {
                let cx = mid + (i as f32 - 3.) * 42. * du;
                self.tile(
                    [
                        cx - 14. * du,
                        baseline - 40. * du,
                        cx + 14. * du,
                        baseline - 12. * du,
                    ],
                    8. * du,
                    rgb(c),
                );
            }
            let mut shown = if sample {
                DesktopLayout::starter()
            } else {
                layout
            };
            if sample {
                shown.arrangement = layout.arrangement;
            }
            let candidate = drag.and_then(|d| d.proposal(layout, display, stage));
            let grid = candidate.map_or_else(|| shown.arrange(display), |(_, grid, _)| grid);
            let conflict = candidate.is_some_and(|(_, _, ok)| !ok);
            let floating = !custom && candidate.is_some();
            let space = grid.space;
            let unit = scale * space.dpi;

            if custom && !preview && grid.editable {
                let sx = l + space.x * scale;
                let sy = t + space.y * scale;
                let ex = sx + space.w * unit;
                let ey = sy + space.h * unit;
                let pitch = unit * space.step;
                let grid_color = rgba_color([224, 232, 255, if drag.is_some() { 44 } else { 22 }]);
                let line = |a, b, c, d| {
                    let [a, b, c, d] = self.scale([a, b, c, d]);
                    canvas.line([a, b], [c, d], 1., grid_color);
                };
                for ix in 0..=(space.w / space.step) as usize {
                    let u = sx + ix as f32 * pitch;
                    line(u, sy, u, ey);
                }
                for iy in 0..=(space.h / space.step) as usize {
                    let v = sy + iy as f32 * pitch;
                    line(sx, v, ex, v);
                }
            } else if !custom
                && let Some(drag) = drag
                && let Some(zone) = Corner::at(stage, drag.point)
            {
                let center = zone == Corner::Center;
                let fraction = if center { 1. / 3. } else { 0.5 };
                let a = if center {
                    l + sw * scale / 3.
                } else if matches!(zone, Corner::TopLeft | Corner::BottomLeft) {
                    l
                } else {
                    mid
                };
                let b = if center {
                    t + sh * scale / 3.
                } else if matches!(zone, Corner::TopLeft | Corner::TopRight) {
                    t
                } else {
                    (t + stage[3]) * 0.5
                };
                self.tile(
                    [
                        a + 2.,
                        b + 2.,
                        a + sw * scale * fraction - 2.,
                        b + sh * scale * fraction - 2.,
                    ],
                    8.,
                    [50, 211, 153, 38],
                );
            }
            if custom && !preview && !sample && grid.editable {
                self.hit(Hit::Canvas, stage, true);
            }
            let radius = grid.radius * scale;
            let mut outline = None;
            let mut hover_handle = None;
            let mut ghost = None;
            for kind in ALL {
                let Some([a, b, c, d]) = grid.get(kind) else {
                    continue;
                };
                let bounds = [l + a * scale, t + b * scale, l + c * scale, t + d * scale];
                let info = (!sample
                    && (!preview
                        || DesktopLayout::current(&model.settings.preferences)
                            .get(kind)
                            .enabled))
                    .then_some(model.info);
                let content = if kind.app() {
                    let id = shown.arrangement.app_id(kind);
                    let folder = model
                        .info
                        .launchers
                        .get(id)
                        .is_some_and(|entry| entry.folder);
                    cards::Content::Launcher(id, grid.icon_ratio(kind, folder))
                } else {
                    cards::Content::read(kind, time, info, model.track)
                };
                if floating && kind == selected {
                    self.tile(bounds, radius, [38, 210, 153, 76]);
                    ghost = Some((content, bounds));
                } else if !(conflict && group.contains(kind)) {
                    cards::draw_widget(
                        canvas,
                        &model.info.launchers,
                        grid.caption() * scale * self.scale,
                        kind,
                        &content,
                        grid.shape(kind),
                        radius * self.scale,
                        self.scale(bounds),
                        model.info.details.widget_font(kind),
                    )?;
                }
                if !preview && !sample {
                    let hit = Hit::Place(kind);
                    // The transparent edges of a folder can cover a neighboring
                    // slot. Selection, resize handles and outlines follow its face.
                    let [x1, y1, x2, y2] = grid.body(kind).unwrap();
                    let bounds = [l + x1 * scale, t + y1 * scale, l + x2 * scale, t + y2 * scale];
                    if multiple && group.contains(kind) {
                        let color = if conflict {
                            [255, 100, 105, 255]
                        } else {
                            [67, 230, 173, 255]
                        };
                        if conflict {
                            self.tile(bounds, radius, [240, 65, 83, 80]);
                        }
                        canvas.stroke(
                            self.scale(bounds),
                            radius * self.scale,
                            2. * self.scale,
                            rgba_color(color),
                        );
                    } else if kind == selected && (!custom || group.contains(kind)) {
                        outline = Some(bounds);
                    } else if self.active(hit) {
                        canvas.stroke(
                            self.scale(bounds),
                            radius * self.scale,
                            self.scale,
                            rgba_color(self.c.accent),
                        );
                    }
                    if !custom {
                        self.focus(hit, bounds);
                    }
                    self.hit(hit, bounds, true);
                    if custom && !multiple && grid.editable && drag.is_none() {
                        let [_, _, u, v] = bounds;
                        self.hit(Hit::Resize(kind), [u - 6., v - 6., u + 2., v + 2.], true);
                        if kind != selected
                            && matches!(self.state.hover,Some(Hit::Place(k)|Hit::Resize(k)) if k==kind)
                        {
                            hover_handle = Some((u, v));
                        }
                    }
                }
            }
            if let Some(m) = self.state.marquee {
                let bounds = m.bounds();
                self.tile(bounds, 2., [38, 210, 153, 48]);
                canvas.stroke(
                    self.scale(bounds),
                    2. * self.scale,
                    self.scale,
                    rgba_color([67, 230, 173, 255]),
                );
            }
            if let Some((u, v)) = hover_handle {
                self.box_(
                    [u - 5., v - 5., u + 3., v + 3.],
                    3.,
                    [67, 230, 173, 255],
                    rgb(0xffffff),
                );
            }
            if let Some([a, b, c, d]) = outline {
                let color = if conflict {
                    [255, 100, 105, 255]
                } else {
                    [67, 230, 173, 255]
                };
                if conflict {
                    self.tile([a, b, c, d], radius, [240, 65, 83, 80]);
                }
                canvas.stroke(
                    self.scale([a - 1., b - 1., c + 1., d + 1.]),
                    (radius + 1.) * self.scale,
                    1.6 * self.scale,
                    rgba_color(color),
                );
                if custom && grid.editable {
                    self.box_([c - 5., d - 5., c + 4., d + 4.], 3., color, rgb(0xffffff));
                    self.hit(
                        Hit::Resize(selected),
                        [c - 7., d - 7., c + 3., d + 3.],
                        true,
                    );
                }
            }
            if let (Some((content, [a, b, c, d])), Some(drag)) = (ghost, drag) {
                let [mx, my] = drag.point;
                let w = (c - a) * 0.53;
                let h = (d - b) * 0.53;
                let u = mx.clamp(stage[0] + w, stage[2] - w);
                let v = my.clamp(stage[1] + h, stage[3] - h);
                self.tile(
                    [u - w - 2., v - h - 1., u + w + 2., v + h + 4.],
                    radius * 1.06 + 2.,
                    [0, 0, 0, 120],
                );
                cards::draw_widget(
                    canvas,
                    &model.info.launchers,
                    grid.caption() * scale * self.scale * 1.06,
                    selected,
                    &content,
                    grid.shape(selected),
                    radius * 1.06 * self.scale,
                    self.scale([u - w, v - h, u + w, v + h]),
                    model.info.details.widget_font(selected),
                )?;
            }
            if preview {
                let names = ALL
                    .iter()
                    .filter(|&&k| shown.get(k).enabled)
                    .map(|k| k.name())
                    .collect::<Vec<_>>()
                    .join("、");
                self.text(
                    &format!(
                        "{} 个组件  ·  Dock 缩放 {:.0}%  ·  {}",
                        count,
                        design.dock_scale() * 100.,
                        ["跟随系统", "深色", "浅色"][design.theme().min(2) as usize]
                    ),
                    [x, end + 10., r, end + 42.],
                    3,
                    self.c.text,
                );
                self.text(&names, [x, end + 42., r, end + 69.], 0, self.c.quiet);
                let foot = if shown.get(Widget::Weather).enabled {
                    "应用后将开启天气，使用本机填写的城市查询 Open-Meteo。"
                } else {
                    "应用前会自动备份当前搭配，之后可点「撤销」恢复。"
                };
                self.text(foot, [x, end + 74., r, end + 102.], 0, self.c.quiet);
                self.unclip();
                return Ok(());
            }
            let config = layout.get(selected);
            let base = y + stage_h;
            if has_sizes {
                let entry = model
                    .info
                    .launchers
                    .get(layout.arrangement.app_id(selected));
                let folder = entry.is_some_and(|e| e.folder);
                let options: &[Shape] = if folder && entry.is_some_and(|e| e.items.len() > 3) {
                    &[Shape::Square]
                } else if !selected.app() {
                    Shape::gallery_options(selected, layout.shape(selected))
                } else {
                    Shape::options(selected, folder)
                };
                let current = grid
                    .shape(selected)
                    .or_else(|| (selected != Widget::Clock).then(|| layout.shape(selected)));
                self.text(
                    if folder {
                        "文件夹形态"
                    } else {
                        "组件尺寸"
                    },
                    [x, base + 53., x + 118., base + 89.],
                    0,
                    self.c.quiet,
                );
                let step =
                    ((r - x - 132.) / options.len() as f32).min(if folder { 112. } else { 76. });
                let start = r - 3. - step * options.len() as f32;
                self.box_(
                    [start - 3., base + 53., r, base + 89.],
                    8.,
                    self.c.elevated,
                    self.c.border,
                );
                for (i, &shape) in options.iter().enumerate() {
                    let [w, h] = shape.span();
                    let name = if folder {
                        match shape {
                            Shape::Wide => "横向",
                            Shape::Tall => "竖向",
                            _ => "方形",
                        }
                    } else {
                        ""
                    };
                    let a = start + i as f32 * step;
                    self.segment(
                        &format!("{name} {w}×{h}"),
                        [a, base + 56., a + step, base + 86.],
                        Hit::Template(shape),
                        current == Some(shape),
                    );
                }
            }
            if custom && (multiple || group.len() == 0) {
                let label = if multiple {
                    format!("已选 {} 个组件", group.len())
                } else {
                    "点击或框选组件".to_owned()
                };
                self.text(
                    &label,
                    [x, base + 10., x + 150., base + 46.],
                    3,
                    self.c.text,
                );
                let can_merge = multiple
                    && group.members().all(|k| k.app() && layout.get(k).enabled)
                    && {
                        let mut ids = std::collections::HashSet::new();
                        for k in group.members() {
                            if let Some(entry) =
                                model.info.launchers.get(layout.arrangement.app_id(k))
                            {
                                for item in &entry.items {
                                    ids.insert(&item.app.id);
                                }
                            }
                        }
                        (2..=crate::desktop_clock::launcher::MAX_FOLDER_ITEMS).contains(&ids.len())
                    };
                let right_end = if multiple {
                    let mut edge = r;
                    self.button(
                        "移除所选",
                        [edge - 92., base + 11., edge, base + 45.],
                        Hit::DeleteSelected,
                        true,
                        false,
                    );
                    edge -= 100.;
                    if can_merge {
                        self.button(
                            "合并为文件夹",
                            [edge - 110., base + 11., edge, base + 45.],
                            Hit::MergeSelected,
                            true,
                            true,
                        );
                        edge -= 118.;
                    }
                    edge
                } else {
                    r
                };
                if right_end > x + 165. {
                    self.text(
                        if conflict {
                            "位置冲突，松开回到原位"
                        } else if multiple {
                            "Delete 移除    Esc 取消"
                        } else {
                            "Ctrl+A 全选    Delete 移除    Esc 取消"
                        },
                        [x + 152., base + 10., right_end, base + 46.],
                        0,
                        if conflict {
                            self.c.danger
                        } else {
                            self.c.quiet
                        },
                    );
                }
            } else {
                if selected.app() {
                    self.button(
                        "管理",
                        [x, base + 11., x + 54., base + 45.],
                        Hit::PickApps(Some(selected)),
                        true,
                        false,
                    );
                } else {
                    self.switch(
                        x + 2.,
                        base + 28.,
                        config.enabled,
                        Hit::ToggleCard(selected),
                        true,
                    );
                }
                self.text(
                    model
                        .info
                        .launchers
                        .get(layout.arrangement.app_id(selected))
                        .map_or(selected.name(), |e| &e.name),
                    [x + 60., base + 10., x + 148., base + 46.],
                    2,
                    self.c.text,
                );
                if custom {
                    let mut left_x = x + 154.;
                    if selected.configurable() {
                        self.button(
                            "设置",
                            [left_x, base + 11., left_x + 56., base + 45.],
                            Hit::Tool(Tool::Configure(selected)),
                            true,
                            false,
                        );
                        left_x += 62.;
                    }
                    if config.enabled {
                        self.button(
                            "移除",
                            [left_x, base + 11., left_x + 56., base + 45.],
                            Hit::DeleteSelected,
                            true,
                            false,
                        );
                    }
                    if !grid.editable {
                        self.text(
                            "空间不足，请先缩小或整理组件。",
                            [x + 280., base + 10., r, base + 46.],
                            0,
                            self.c.danger,
                        );
                    } else if conflict {
                        self.text(
                            "位置冲突，松开回到原位",
                            [r - 170., base + 10., r, base + 46.],
                            0,
                            self.c.danger,
                        );
                    }
                }
            }
            // Quiet secondary utility bar below the selected controls (keeps all low-frequency actions intact)
            let util_y = base + if has_sizes { 92. } else { 52. };
            self.tile([x, util_y - 6., r, util_y - 5.], 0., self.c.divider);
            self.text("网格密度", [x, util_y, x + 56., util_y + 28.], 1, self.c.muted);
            self.box_([x + 58., util_y, x + 214., util_y + 28.], 7., self.c.elevated, self.c.border);
            for (i, label) in ["细密", "适中", "宽松"].into_iter().enumerate() {
                let a = x + 61. + i as f32 * 50.;
                self.segment(
                    label,
                    [a, util_y + 2., a + 50., util_y + 26.],
                    Hit::Density(i as u8),
                    layout.arrangement.density == i as u8,
                );
            }
            let mut rx = r;
            for (label, cmd) in [
                ("分享搭配", Command::Export),
                ("导入搭配", Command::Import),
                ("重置示例", Command::Starter),
            ] {
                let bw = 68.;
                self.button(
                    label,
                    [rx - bw, util_y, rx, util_y + 28.],
                    action(cmd),
                    cmd != Command::Export || count > 0,
                    false,
                );
                rx -= bw + 6.;
            }
        }
        self.unclip();
        Ok(())
    }
}
