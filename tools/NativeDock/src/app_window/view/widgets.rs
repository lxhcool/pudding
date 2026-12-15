use super::*;
use crate::{
    desktop_clock::{
        self, cards,
        layout::{Corner, GALLERY, Layout as DesktopLayout, Widget},
    },
    workspace::{
        Tool,
        backup::design::{self, Command, Design},
    },
};
use windows::Win32::System::SystemInformation::GetLocalTime;

impl Paint<'_> {
    pub(super) fn widgets(&mut self, model: &Model<'_>) -> Result<()> {
        let x = CONTENT;
        let r = self.width - 28.;
        let design = self
            .state
            .pending
            .unwrap_or_else(|| Design::current(model.settings));
        let preview = self.state.pending.is_some();
        let layout = design.layout;
        let selected = self.state.selected_card;
        let count = layout.count();
        let expanded = self.state.layout_open || preview;
        let drag = self.state.widget_drag.filter(|drag| drag.moving);
        let sample = count == 0 && !preview && expanded && drag.is_none();
        let title = if preview {
            "预览搭配"
        } else {
            "我的桌面"
        };
        self.text(title, [x, 63., x + 128., 107.], 4, self.c.text);
        let action = |cmd| Hit::Design(cmd);
        if preview {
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
            for (i, (label, cmd)) in [
                ("恢复上次", Command::Undo),
                ("示例搭配", Command::Starter),
                ("导入搭配", Command::Import),
                ("分享搭配", Command::Export),
            ]
            .into_iter()
            .enumerate()
            {
                if cmd == Command::Undo && !design::can_undo(model.settings) {
                    continue;
                }
                let l = r - 90. - (3 - i) as f32 * 98.;
                self.button(
                    label,
                    [l, 68., l + 90., 102.],
                    action(cmd),
                    cmd != Command::Export || count > 0,
                    cmd == Command::Export,
                );
            }
        }
        let custom = layout.arrangement.custom;
        let hint = if preview {
            "仅替换布局和 Dock 外观。未启用的组件使用示例内容。"
        } else if sample {
            "下方为示例。直接从组件库拖入卡片即可添加。"
        } else if !expanded {
            "直接拖动组件库里的卡片即可放到桌面，也可点击「编辑布局」。"
        } else if custom {
            "拖动组件移动，拖右下角缩放。红框表示位置冲突，松开会回到原位。"
        } else {
            "直接拖到四角，拖到其他卡片之间可插入排序。绿色位置为松开后的落点。"
        };
        if !preview {
            self.box_(
                [x, 134., x + 196., 170.],
                8.,
                self.c.elevated,
                self.c.border,
            );
            for (i, name) in ["固定", "自由"].into_iter().enumerate() {
                let a = x + 3. + i as f32 * 95.;
                self.segment(
                    name,
                    [a, 137., a + 95., 167.],
                    Hit::LayoutMode(i == 1),
                    custom == (i == 1),
                );
            }
            if custom {
                self.text(
                    "网格密度",
                    [r - 247., 134., r - 176., 170.],
                    0,
                    self.c.quiet,
                );
                self.box_(
                    [r - 174., 134., r, 170.],
                    8.,
                    self.c.elevated,
                    self.c.border,
                );
                for (i, label) in ["细密", "适中", "宽松"].into_iter().enumerate() {
                    let a = r - 171. + i as f32 * 56.;
                    self.segment(
                        label,
                        [a, 137., a + 56., 167.],
                        Hit::Density(i as u8),
                        layout.arrangement.density == i as u8,
                    );
                }
            } else {
                self.text(
                    "组件固定在四角，时钟顶部居中",
                    [r - 211., 134., r, 170.],
                    0,
                    self.c.quiet,
                );
            }
        }
        let (line, err) = model
            .saved
            .filter(|(_, error)| *error || !expanded)
            .unwrap_or((hint, false));
        self.text(
            line,
            [x, 105., r, 130.],
            0,
            if err { self.c.danger } else { self.c.quiet },
        );
        let display = crate::appearance_preview::display_info();
        let screen = display.1;
        let sw = (screen.right - screen.left).max(1) as f32;
        let sh = (screen.bottom - screen.top).max(1) as f32;
        let columns = (((r - x + 12.) / 165.).floor() as usize).clamp(4, 6);
        let gap = 12.;
        let cell = (r - x + gap) / columns as f32 - gap;
        let top = if preview { 134. } else { 178. };
        let rows = GALLERY.len().div_ceil(columns) as f32;
        let pitch = ((self.height - top - 90.) / rows).clamp(132., 188.);
        let tile_h = pitch - gap;
        let expanded_h = if preview {
            (self.height - 310.).max(220.)
        } else {
            ((r - x) * sh / sw).min((self.height - 324.).max(245.))
        };
        let stage_h = if expanded { expanded_h } else { 0. };
        let footer = if expanded && !preview { 56. } else { 0. };
        let bottom = if preview {
            top + stage_h + 120.
        } else {
            top + stage_h + footer + 52. + rows * pitch + 14.
        };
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
                let a = if matches!(zone, Corner::TopLeft | Corner::BottomLeft) {
                    l
                } else {
                    mid
                };
                let b = if matches!(zone, Corner::TopLeft | Corner::TopRight) {
                    t
                } else {
                    (t + stage[3]) * 0.5
                };
                self.tile(
                    [
                        a + 2.,
                        b + 2.,
                        a + sw * scale * 0.5 - 2.,
                        b + sh * scale * 0.5 - 2.,
                    ],
                    8.,
                    [50, 211, 153, 38],
                );
            }
            let mut outline = None;
            let mut hover_handle = None;
            let mut ghost = None;
            for kind in GALLERY {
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
                let content = cards::Content::read(kind, time, info, model.track);
                if floating && kind == selected {
                    self.tile(bounds, 5., [38, 210, 153, 76]);
                    ghost = Some((content, bounds));
                } else if !(conflict && kind == selected) {
                    cards::draw_in(
                        canvas,
                        kind,
                        &content,
                        grid.compact(kind),
                        self.scale(bounds),
                    )?;
                }
                if !preview && !sample {
                    let hit = Hit::Place(kind);
                    if kind == selected {
                        outline = Some(bounds);
                    } else if self.active(hit) {
                        canvas.stroke(
                            self.scale(bounds),
                            4. * self.scale,
                            self.scale,
                            rgba_color(self.c.accent),
                        );
                    }
                    self.focus(hit, bounds);
                    self.hit(hit, bounds, true);
                    if custom && grid.editable && drag.is_none() {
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
                    self.tile([a, b, c, d], 5., [240, 65, 83, 80]);
                }
                canvas.stroke(
                    self.scale([a - 1., b - 1., c + 1., d + 1.]),
                    5. * self.scale,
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
                    6.,
                    [0, 0, 0, 120],
                );
                cards::draw_in(
                    canvas,
                    selected,
                    &content,
                    grid.compact(selected),
                    self.scale([u - w, v - h, u + w, v + h]),
                )?;
            }
            if preview {
                let names = GALLERY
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
                    "应用前自动备份当前搭配，之后可在「恢复上次」中找回。"
                };
                self.text(foot, [x, end + 74., r, end + 102.], 0, self.c.quiet);
                self.unclip();
                return Ok(());
            }
            let config = layout.get(selected);
            let base = end - 56.;
            self.switch(
                x + 2.,
                base + 28.,
                config.enabled,
                Hit::ToggleCard(selected),
                true,
            );
            self.text(
                selected.name(),
                [x + 56., base + 10., x + 166., base + 46.],
                3,
                self.c.text,
            );
            if custom {
                if !grid.editable {
                    self.text(
                        "空间不足，已暂时按四角排列。请减少组件。",
                        [x + 158., base + 10., r, base + 46.],
                        0,
                        self.c.danger,
                    );
                } else {
                    let dimensions = if conflict {
                        "位置冲突".to_owned()
                    } else if let Some([a, b, c, d]) = grid.get(selected).filter(|_| config.enabled)
                    {
                        format!("{:.0} × {:.0}", (c - a) / space.dpi, (d - b) / space.dpi)
                    } else {
                        "未启用".to_owned()
                    };
                    let can_resize = |direction: f32| {
                        let mut resized = grid;
                        config.enabled
                            && resized.edit(selected, direction * space.step, 0., true)
                            && resized.get(selected) != grid.get(selected)
                    };
                    self.button(
                        "−",
                        [r - 310., base + 11., r - 275., base + 45.],
                        Hit::SizeStep(-1),
                        can_resize(-1.),
                        false,
                    );
                    self.center(
                        &dimensions,
                        [r - 275., base + 11., r - 174., base + 45.],
                        0,
                        if conflict { self.c.danger } else { self.c.text },
                    );
                    self.button(
                        "+",
                        [r - 174., base + 11., r - 139., base + 45.],
                        Hit::SizeStep(1),
                        can_resize(1.),
                        false,
                    );
                    self.button(
                        "整理网格",
                        [r - 105., base + 11., r, base + 45.],
                        Hit::ResetGrid,
                        count > 0,
                        false,
                    );
                }
            } else if selected == Widget::Clock {
                self.text(
                    "顶部居中   ·   切换到自由模式可移动时钟",
                    [r - 260., base + 10., r, base + 46.],
                    0,
                    self.c.quiet,
                );
            } else {
                let sizes = selected.templates();
                let current = selected.span(config.size);
                let start = x + 151.;
                if sizes.len() > 1 {
                    self.box_(
                        [start, base + 10., start + 118., base + 46.],
                        8.,
                        self.c.elevated,
                        self.c.border,
                    );
                    for (i, &size) in sizes.iter().enumerate() {
                        let a = start + 3. + i as f32 * 56.;
                        let [cols, rows] = selected.span(size);
                        self.segment(
                            &format!("{cols}×{rows}"),
                            [a, base + 13., a + 56., base + 43.],
                            Hit::Template(size),
                            current == [cols, rows],
                        );
                    }
                } else {
                    self.text(
                        &format!("{}×{}", current[0], current[1]),
                        [start, base + 10., start + 108., base + 46.],
                        0,
                        self.c.quiet,
                    );
                }
                if r - start > 430. {
                    self.text(
                        "固定到",
                        [r - 307., base + 10., r - 250., base + 46.],
                        0,
                        self.c.quiet,
                    );
                }
                self.box_(
                    [r - 246., base + 10., r, base + 46.],
                    8.,
                    self.c.elevated,
                    self.c.border,
                );
                for (i, (corner, name)) in [
                    (Corner::TopLeft, "左上"),
                    (Corner::TopRight, "右上"),
                    (Corner::BottomLeft, "左下"),
                    (Corner::BottomRight, "右下"),
                ]
                .into_iter()
                .enumerate()
                {
                    let a = r - 243. + i as f32 * 60.;
                    self.segment(
                        name,
                        [a, base + 13., a + 60., base + 43.],
                        Hit::Corner(corner),
                        layout.arrangement.corner(selected) == corner,
                    );
                }
            }
            self.tile([x, end - 1., r, end], 0., self.c.divider);
        }
        self.text("组件库", [x, end + 2., x + 82., end + 44.], 5, self.c.text);
        self.text(
            &format!("共 {} 个  ·  已启用 {count} 个", GALLERY.len()),
            [x + 78., end + 3., r - 208., end + 45.],
            0,
            self.c.quiet,
        );
        self.button(
            "编辑内容",
            [r - 198., end + 6., r - 104., end + 39.],
            Hit::Tool(Tool::Edit),
            true,
            false,
        );
        self.button(
            if expanded {
                "收起布局"
            } else {
                "编辑布局"
            },
            [r - 94., end + 6., r, end + 39.],
            Hit::ToggleLayout,
            true,
            false,
        );
        for (i, kind) in GALLERY.into_iter().enumerate() {
            let a = x + (i % columns) as f32 * (cell + gap);
            let b = end + 52. + (i / columns) as f32 * pitch;
            if b + tile_h < top || b > self.height {
                continue;
            }
            let area = [a, b, a + cell, b + tile_h];
            let hit = Hit::SelectCard(kind);
            self.box_(
                area,
                12.,
                if self.active(hit) {
                    self.c.hover
                } else {
                    self.c.surface
                },
                if expanded && selected == kind {
                    self.c.accent
                } else {
                    self.c.border
                },
            );
            self.hit(hit, area, true);
            self.focus(hit, area);
            let [w, h] = if custom || kind == Widget::Clock {
                kind.dimensions()
            } else {
                kind.fixed_dimensions(layout.get(kind).size)
            };
            let unit = ((cell - 24.) / w).min((tile_h - 51.) / h);
            let at = [
                (a + (cell - w * unit) * 0.5) * self.scale,
                (b + (tile_h - 32. - h * unit) * 0.5) * self.scale,
            ];
            if kind == Widget::Clock {
                self.tile(
                    [a + 9., b + 10., a + cell - 9., b + tile_h - 42.],
                    13.,
                    rgb(0x212331),
                );
                desktop_clock::draw(canvas, at[0], at[1], unit * self.scale, time)?;
            } else {
                let data = cards::Content::read(kind, time, None, None);
                cards::draw_in(
                    canvas,
                    kind,
                    &data,
                    !custom && kind.compact(w),
                    [
                        at[0],
                        at[1],
                        at[0] + w * unit * self.scale,
                        at[1] + h * unit * self.scale,
                    ],
                )?;
            }
            self.text(
                kind.name(),
                [a + 9., b + tile_h - 36., a + cell - 54., b + tile_h - 6.],
                if cell < 148. { 0 } else { 2 },
                self.c.text,
            );
            self.switch(
                a + cell - 51.,
                b + tile_h - 21.,
                layout.get(kind).enabled,
                Hit::ToggleCard(kind),
                true,
            );
        }
        self.text(
            "天气使用本机填写的城市查询 Open-Meteo。组件库中的内容为示例。",
            [x, bottom - offset - 24., r, bottom - offset + 4.],
            1,
            self.c.quiet,
        );
        self.unclip();
        if let Some(drag) = drag.filter(|d| d.gallery || !custom) {
            let [u, v] = drag.point;
            if self
                .frame
                .widget_stage
                .get()
                .is_none_or(|s| Corner::at(s, drag.point).is_none())
            {
                let a = (u + 12.).min(r - 105.);
                let b = (v - 39.).max(50.);
                self.tile([a, b, a + 105., b + 32.], 8., [27, 30, 43, 237]);
                self.center(
                    drag.kind.name(),
                    [a, b, a + 105., b + 32.],
                    0,
                    rgb(0xffffff),
                );
            }
        }
        Ok(())
    }
}
