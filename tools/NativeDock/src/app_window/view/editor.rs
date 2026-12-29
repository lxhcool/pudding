use super::*;
use crate::app_window::{
    Editor, Field, FormAction as Cmd,
    editor::{CITIES, EVENTS, ROWS, WORDS, players},
};
use crate::desktop_clock::{
    cards,
    layout::{CARD_RADIUS, Layout as DesktopLayout, Shape, Widget, desktop_display},
};
use windows::Win32::System::SystemInformation::GetLocalTime;

impl Paint<'_> {
    pub(super) fn form_field(&mut self, field: Field, hint: &str, rect: Rect) {
        let [l, t, r, b] = rect;
        let hit = Hit::Input(field);
        let active = self.state.input == Some(field);
        self.box_(
            rect,
            8.,
            self.c.control,
            if active {
                self.c.accent
            } else if self.active(hit) {
                self.c.muted
            } else {
                self.c.control_border
            },
        );
        let value = if field == Field::Filter {
            self.state.widget_search.as_str()
        } else {
            self.state.editor.as_ref().map_or("", |e| e.value(field))
        };
        let text = if value.is_empty() { hint } else { value };
        let color = if value.is_empty() {
            self.c.muted
        } else {
            self.c.text
        };
        if field.multiline() {
            let font = &self.frame.fonts[0];
            unsafe {
                let _ = font.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
                let _ = font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
            }
            self.text(text, [l + 9., t + 6., r - 9., b - 5.], 0, color);
            unsafe {
                let _ = font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let _ = font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            }
        } else {
            let inset = if field == Field::Filter {
                self.mark(Mark::Search, l + 16., (t + b) * 0.5, 13., self.c.muted);
                32.
            } else {
                9.
            };
            self.text(text, [l + inset, t, r - 9., b], 0, color);
        }
        self.focus(hit, rect);
        self.hit(hit, rect, true);
    }

    fn option_row(&mut self, x: f32, r: f32, y: f32, options: &[(&str, Cmd, bool)]) {
        let step = (r - x + 4.) / options.len().max(1) as f32;
        for (i, &(label, cmd, selected)) in options.iter().enumerate() {
            let l = x + i as f32 * step;
            let rect = [l, y, l + step - 4., y + 29.];
            self.tile(rect, 8., self.c.surface);
            self.segment(label, rect, Hit::Form(cmd), selected);
        }
    }
    fn pager(&mut self, r: f32, y: f32, page: usize, pages: usize) {
        if pages <= 1 {
            return;
        }
        self.button(
            "‹",
            [r - 102., y, r - 74., y + 28.],
            Hit::Form(Cmd::Page(page.saturating_sub(1))),
            page > 0,
            false,
        );
        self.center(
            &format!("{}/{}", page + 1, pages),
            [r - 74., y, r - 28., y + 28.],
            1,
            self.c.quiet,
        );
        self.button(
            "›",
            [r - 28., y, r, y + 28.],
            Hit::Form(Cmd::Page(page + 1)),
            page + 1 < pages,
            false,
        );
    }
    fn size_options(&mut self, kind: Widget, shape: Shape, x: f32, r: f32, y: f32) {
        let options = Shape::gallery_options(kind, shape);
        let step = ((r - x + 5.) / options.len() as f32).min(90.);
        for (i, &opt) in options.iter().enumerate() {
            let [cols, rows] = opt.span();
            let l = x + i as f32 * step;
            let bounds = [l, y, l + step - 5., y + 34.];
            let active = opt == shape;
            let hit = Hit::Form(Cmd::Size(opt));
            self.box_(
                bounds,
                8.,
                if active {
                    self.c.accent_soft
                } else if self.active(hit) {
                    self.c.hover
                } else {
                    self.c.surface
                },
                if active { self.c.fill } else { self.c.border },
            );
            let draw = step > 64.;
            if draw {
                let u = (15. / cols.max(rows) as f32).min(12.);
                let a = l + 16. - cols as f32 * u * 0.5;
                let b = y + 17. - rows as f32 * u * 0.5;
                for j in 0..rows {
                    for k in 0..cols {
                        let left = a + k as f32 * u;
                        let top = b + j as f32 * u;
                        self.tile(
                            [left, top, left + u - 1., top + u - 1.],
                            (u / 5.).max(0.5),
                            if active { self.c.fill } else { self.c.muted },
                        );
                    }
                }
            }
            self.center(
                &format!("{cols}×{rows}"),
                [l + if draw { 20. } else { 0. }, y, bounds[2], y + 34.],
                0,
                if active { self.c.accent } else { self.c.quiet },
            );
            self.hit(hit, bounds, true);
            self.focus(hit, bounds);
        }
    }
    pub(super) fn widget_editor(
        &mut self,
        model: &Model<'_>,
        layout: DesktopLayout,
        x: f32,
        r: f32,
    ) -> Result<()> {
        let Some(e) = self.state.editor.as_ref() else {
            return Ok(());
        };
        let kind = e.kind;
        let enabled = layout.get(kind).enabled;
        let shape = e.size.unwrap_or_else(|| layout.gallery_shape(kind));
        let [cols, rows] = shape.span();
        let draft = e.preview();
        let top = 116.;
        self.text(
            kind.name(),
            [x, top - 2., r - 100., top + 26.],
            5,
            self.c.text,
        );
        self.text(
            kind.description(),
            [x, top + 25., r, top + 46.],
            1,
            self.c.quiet,
        );
        if enabled {
            self.tile([r - 76., top, r, top + 24.], 8., self.c.accent_soft);
            self.center("已在桌面", [r - 76., top, r, top + 24.], 1, self.c.accent);
        }
        let actions = self.height - 54.;
        let form = actions - 204.;
        let stage_top = top + 51.;
        let stage_end = form - 87.;
        let rect = self.scale([x, stage_top, r, stage_end]);
        let gradient = self.frame.canvas.gradient_between(
            [rect[0], rect[3]],
            [rect[2], rect[1]],
            &[
                (0., rgb(0x2e3549)),
                (0.56, rgb(0x26283b)),
                (1., rgb(0x191a29)),
            ],
        )?;
        self.frame
            .canvas
            .fill_gradient(rect, 14. * self.scale, &gradient);
        let [dw, dh] = layout.preset_dimensions(shape, desktop_display());
        let available = stage_end - stage_top;
        let side_label = available < 165. && (available - 16.) * dw / dh <= r - x - 194.;
        let caption = if side_label { 0. } else { 15. };
        let unit = ((r - x - 24.) / dw)
            .min((available - 16. - caption) / dh)
            .clamp(0.05, 1.15);
        let pw = dw * unit;
        let ph = dh * unit;
        let l = (x + r - pw) * 0.5;
        let t = (stage_top + stage_end - ph + caption) * 0.5;
        self.text(
            &format!("实时预览    {cols}×{rows}"),
            [x + 12., stage_top + 3., r - 10., stage_top + 22.],
            1,
            self.c.quiet,
        );
        let data = cards::Content::read_with_details(
            kind,
            unsafe { GetLocalTime() },
            Some(model.info),
            model.track,
            Some(&draft),
        );
        if stage_end > stage_top + 30. {
            self.clip([x, stage_top, r, stage_end]);
            cards::draw_in(
                &self.frame.canvas,
                kind,
                &data,
                Some(shape),
                CARD_RADIUS * unit.min(1.) * self.scale,
                self.scale([l, t, l + pw, t + ph]),
                draft.widget_font(kind),
            )?;
            self.unclip();
        }
        self.size_options(kind, shape, x, r, stage_end + 9.);
        let header = form - 36.;
        if matches!(kind, Widget::Clock | Widget::Date | Widget::Monitor) {
            self.text(
                "字体设置",
                [x, header, r - 84., header + 28.],
                2,
                self.c.text,
            );
        } else {
            self.option_row(
                x,
                x + 144.,
                header,
                &[
                    ("内容", Cmd::Fonts(false), !e.fonts),
                    ("字体", Cmd::Fonts(true), e.fonts),
                ],
            );
        }
        self.button(
            "撤销更改",
            [r - 92., header, r, header + 28.],
            Hit::Form(Cmd::Reset),
            e.dirty,
            false,
        );
        if e.fonts {
            self.font_editor(e, x, r, form);
        } else {
            self.card_fields(e, model, x, r, form);
        }
        let status = e
            .message
            .or_else(|| e.dirty.then_some(("有未保存的更改", false)));
        if let Some((s, err)) = status {
            self.text(
                s,
                [x, actions - 24., r, actions - 3.],
                1,
                if err { self.c.danger } else { self.c.accent },
            );
        }
        let label = if e.translate_on_save() {
            "保存并翻译"
        } else {
            "保存更改"
        };
        if enabled {
            self.button(
                "从桌面移除",
                [x, actions, x + 98., actions + 35.],
                Hit::ToggleCard(kind),
                true,
                false,
            );
            self.button(
                "去排版",
                [r - 183., actions, r - 108., actions + 35.],
                Hit::WidgetTab(0),
                true,
                false,
            );
            self.button(
                label,
                [r - 100., actions, r, actions + 35.],
                Hit::Form(Cmd::Save(false)),
                true,
                true,
            );
        } else {
            self.button(
                label,
                [r - 230., actions, r - 130., actions + 35.],
                Hit::Form(Cmd::Save(false)),
                true,
                false,
            );
            self.button(
                "添加到桌面",
                [r - 122., actions, r, actions + 35.],
                Hit::Form(Cmd::Save(true)),
                true,
                true,
            );
        }
        Ok(())
    }

    fn font_editor(&mut self, e: &Editor, x: f32, r: f32, y: f32) {
        self.text("组件字体", [x, y, x + 68., y + 32.], 0, self.c.quiet);
        self.form_field(Field::Font, "跟随全局字体", [x + 68., y, r - 60., y + 32.]);
        self.button(
            "跟随",
            [r - 54., y, r, y + 32.],
            Hit::Form(Cmd::Set(Field::Font, "")),
            true,
            false,
        );
        self.text("全局字体", [x, y + 38., x + 68., y + 70.], 0, self.c.quiet);
        self.form_field(
            Field::GlobalFont,
            "留空使用系统默认",
            [x + 68., y + 38., r, y + 70.],
        );
        let choices = e.matching_fonts();
        let pages = choices.len().div_ceil(4);
        let page = e.page.min(pages.saturating_sub(1));
        self.form_field(
            Field::FontSearch,
            "搜索本机字体",
            [x, y + 78., r - 112., y + 108.],
        );
        self.pager(r, y + 79., page, pages);
        let w = (r - x + 6.) * 0.5;
        for (i, &(index, name)) in choices.iter().skip(page * 4).take(4).enumerate() {
            let a = x + (i % 2) as f32 * w;
            let t = y + 115. + (i / 2) as f32 * 33.;
            self.segment(
                name,
                [a, t, a + w - 6., t + 29.],
                Hit::Form(Cmd::PickFont(index)),
                e.font == *name,
            );
        }
        if choices.is_empty() {
            self.center(
                "未找到匹配的字体",
                [x, y + 118., r, y + 167.],
                0,
                self.c.quiet,
            );
        }
    }

    fn list_editor(&mut self, e: &Editor, x: f32, r: f32, y: f32) {
        let todo = e.kind == Widget::Todo;
        let d = &e.draft;
        let count = if todo {
            d.todos.len()
        } else {
            d.snippets.len()
        };
        let pages = count.div_ceil(ROWS);
        let page = e.page.min(pages.saturating_sub(1));
        let end = if pages > 1 { r - 110. } else { r };
        self.form_field(
            Field::Title,
            if todo { "今日待办" } else { "常用短语" },
            [x, y, end - 76., y + 31.],
        );
        self.button(
            "新增",
            [end - 68., y, end, y + 31.],
            Hit::Form(Cmd::Add),
            true,
            false,
        );
        self.pager(r, y + 1., page, pages);
        if count == 0 {
            self.center(
                "列表为空，可以新增条目或载入示例",
                [x, y + 52., r, y + 84.],
                0,
                self.c.quiet,
            );
            let m = (x + r) * 0.5;
            self.button(
                "载入示例",
                [m - 48., y + 92., m + 48., y + 123.],
                Hit::Form(Cmd::Samples),
                true,
                false,
            );
        }
        for i in (page * ROWS..count).take(ROWS) {
            let top = y + 38. + (i % ROWS) as f32 * 35.;
            if todo {
                let hit = Hit::Form(Cmd::Check(i));
                let bounds = [x, top, x + 30., top + 30.];
                let done = d.todos[i].done;
                let ink = if done {
                    rgb(0x48d5a3)
                } else if self.active(hit) {
                    self.c.text
                } else {
                    self.c.muted
                };
                self.box_(
                    [x + 6., top + 6., x + 24., top + 24.],
                    9.,
                    if done { ink } else { self.c.bg },
                    ink,
                );
                if done {
                    self.mark(Mark::Check, x + 15., top + 15., 10., self.c.bg);
                }
                self.focus(hit, bounds);
                self.hit(hit, bounds, true);
                self.form_field(
                    Field::Todo(i),
                    "输入待办事项",
                    [x + 35., top, r - 34., top + 30.],
                );
            } else {
                let split = x + (r - x - 34.) * 0.32;
                self.form_field(Field::Label(i), "名称", [x, top, split - 5., top + 30.]);
                self.form_field(
                    Field::Value(i),
                    "要复制的内容",
                    [split, top, r - 34., top + 30.],
                );
            }
            self.button(
                "×",
                [r - 29., top, r, top + 30.],
                Hit::Form(Cmd::Remove(i)),
                true,
                false,
            );
        }
    }

    fn card_fields(&mut self, e: &Editor, model: &Model<'_>, x: f32, r: f32, y: f32) {
        use Widget::*;
        let d = &e.draft;
        let width = r - x;
        let m = (x + r) * 0.5;
        match e.kind {
            Weather => {
                self.form_field(Field::City, "输入城市，回车搜索", [x, y, r - 72., y + 32.]);
                self.button(
                    if e.lookup.is_some() {
                        "查询中"
                    } else {
                        "搜索"
                    },
                    [r - 66., y, r, y + 32.],
                    Hit::Form(Cmd::SearchCity),
                    e.lookup.is_none(),
                    false,
                );
                if !e.cities.is_empty() {
                    for (i, city) in e.cities.iter().enumerate().skip(e.page * 3).take(3) {
                        let t = y + 40. + (i % 3) as f32 * 34.;
                        self.button(
                            &format!("{}    {}", city.name, city.region),
                            [x, t, r, t + 30.],
                            Hit::Form(Cmd::PickCity(i)),
                            true,
                            false,
                        );
                    }
                    self.pager(r, y + 145., e.page, e.cities.len().div_ceil(3));
                } else {
                    let cities = CITIES
                        .map(|s| (s, Cmd::Set(Field::City, s), s == d.city && !d.weather_auto));
                    self.option_row(x, r, y + 42., &cities);
                    self.text(
                        "根据 IP 自动定位城市",
                        [x, y + 87., r - 50., y + 117.],
                        0,
                        self.c.text,
                    );
                    self.switch(
                        r - 44.,
                        y + 102.,
                        d.weather_auto,
                        Hit::Form(Cmd::Toggle),
                        true,
                    );
                    self.text(
                        if d.weather_auto {
                            "保存后通过 ipwho.is 获取城市"
                        } else {
                            "保存后通过 Open-Meteo 获取天气与空气质量"
                        },
                        [x, y + 120., r, y + 145.],
                        1,
                        self.c.quiet,
                    );
                }
            }
            Work => {
                let w = (width + 6.) / 3.;
                for (i, (label, field, hint)) in [
                    ("上班", Field::Start, "09:00"),
                    ("下班", Field::End, "18:00"),
                    ("每月发薪日", Field::Pay, "15"),
                ]
                .into_iter()
                .enumerate()
                {
                    let a = x + i as f32 * w;
                    self.text(label, [a, y, a + w - 6., y + 24.], 0, self.c.quiet);
                    self.form_field(field, hint, [a, y + 28., a + w - 6., y + 63.]);
                }
                self.text(
                    "工作周按周一至周五计算，发薪日遇短月取月末。",
                    [x, y + 76., r, y + 103.],
                    1,
                    self.c.quiet,
                );
            }
            Bookmark => {
                self.text("网站地址", [x, y, x + 66., y + 32.], 0, self.c.quiet);
                self.form_field(Field::Url, "https://example.com", [x + 68., y, r, y + 32.]);
                self.text("书签名称", [x, y + 41., x + 66., y + 73.], 0, self.c.quiet);
                self.form_field(Field::Title, "默认使用域名", [x + 68., y + 41., r, y + 73.]);
                self.text("本地图标", [x, y + 82., x + 66., y + 114.], 0, self.c.quiet);
                self.form_field(
                    Field::Icon,
                    "拖入图片或填写路径",
                    [x + 68., y + 82., r - 62., y + 114.],
                );
                self.button(
                    "粘贴",
                    [r - 56., y + 82., r, y + 114.],
                    Hit::Form(Cmd::PasteImage),
                    true,
                    false,
                );
                self.text(
                    "显示书签名称",
                    [x, y + 128., r - 52., y + 158.],
                    0,
                    self.c.text,
                );
                self.switch(
                    r - 44.,
                    y + 143.,
                    !d.bookmark_hide_title,
                    Hit::Form(Cmd::Toggle),
                    true,
                );
            }
            Countdown => {
                self.text("倒数日名称", [x, y, m - 4., y + 24.], 0, self.c.quiet);
                self.text("目标日期", [m + 4., y, r, y + 24.], 0, self.c.quiet);
                self.form_field(Field::Event, "元旦跨年", [x, y + 27., m - 4., y + 60.]);
                self.form_field(Field::Date, "yyyy-MM-dd", [m + 4., y + 27., r, y + 60.]);
                let events = std::array::from_fn::<_, 4, _>(|i| {
                    (EVENTS[i], Cmd::Event(i), d.event == EVENTS[i])
                });
                self.option_row(x, r, y + 76., &events);
                self.text(
                    "过去的日期显示已过天数，留空恢复元旦倒数。",
                    [x, y + 117., r, y + 146.],
                    1,
                    self.c.quiet,
                );
            }
            Sticker => {
                self.form_field(Field::Sticker, "圆满", [x, y, x + 80., y + 32.]);
                let style = &d.sticker_style;
                self.option_row(
                    x + 88.,
                    r,
                    y + 2.,
                    &[
                        (
                            "书法",
                            Cmd::Style("calligraphy"),
                            style.is_empty() || style == "calligraphy",
                        ),
                        ("可爱", Cmd::Style("cute"), style == "cute"),
                        ("简约", Cmd::Style("sans"), style == "sans"),
                    ],
                );
                let words = WORDS.map(|s| (s, Cmd::Set(Field::Sticker, s), d.sticker == s));
                self.option_row(x, r, y + 42., &words[..5]);
                self.option_row(x, r, y + 76., &words[5..]);
                self.text(
                    "文字突出胶囊边缘",
                    [x, y + 118., r - 50., y + 150.],
                    0,
                    self.c.text,
                );
                self.switch(
                    r - 44.,
                    y + 134.,
                    d.sticker_overflow == "protrude",
                    Hit::Form(Cmd::Toggle),
                    true,
                );
            }
            Todo | Snippet => self.list_editor(e, x, r, y),
            Note => {
                self.form_field(Field::Title, "便签笔记", [x, y, r - 76., y + 32.]);
                self.button(
                    "复制",
                    [r - 68., y, r, y + 32.],
                    Hit::Form(Cmd::Copy),
                    !d.note.is_empty(),
                    false,
                );
                self.form_field(
                    Field::Note,
                    "记录想法、备忘或灵感…",
                    [x, y + 39., r, y + 171.],
                );
            }
            Moment => {
                self.form_field(
                    Field::Author,
                    "昵称",
                    [x, y, x + width * 0.36 - 4., y + 30.],
                );
                self.form_field(
                    Field::Location,
                    "地点 / 状态",
                    [x + width * 0.36 + 2., y, r, y + 30.],
                );
                self.form_field(
                    Field::Body,
                    "记录此刻的心情或生活片段…",
                    [x, y + 36., r, y + 88.],
                );
                self.form_field(
                    Field::Images,
                    "拖入图片或每行一个路径，最多 9 张",
                    [x, y + 94., r - 78., y + 139.],
                );
                self.button(
                    "粘贴图片",
                    [r - 72., y + 99., r, y + 134.],
                    Hit::Form(Cmd::PasteImage),
                    true,
                    false,
                );
                self.option_row(
                    x,
                    r,
                    y + 146.,
                    &[
                        ("换句灵感", Cmd::Inspire, false),
                        ("新动态", Cmd::NewMoment, false),
                        ("删除本条", Cmd::DeleteMoment, false),
                    ],
                );
            }
            Hotboard => {
                self.text("默认热榜平台", [x, y, r, y + 24.], 0, self.c.quiet);
                let p = &d.hotboard_platform;
                self.option_row(
                    x,
                    r,
                    y + 31.,
                    &[
                        (
                            "微博热搜",
                            Cmd::Platform("weibo"),
                            p.is_empty() || p == "weibo",
                        ),
                        ("B站热门", Cmd::Platform("bilibili"), p == "bilibili"),
                        ("知乎热榜", Cmd::Platform("zhihu"), p == "zhihu"),
                    ],
                );
                self.text(
                    "在桌面点击榜单标题即可查看原文。",
                    [x, y + 75., r, y + 101.],
                    1,
                    self.c.quiet,
                );
                self.button(
                    "刷新榜单",
                    [x, y + 112., x + 96., y + 143.],
                    Hit::Form(Cmd::Refresh),
                    !e.dirty,
                    false,
                );
            }
            Github => {
                self.text("GitHub 用户名", [x, y, r, y + 25.], 0, self.c.quiet);
                self.form_field(Field::User, "torvalds", [x, y + 31., r, y + 65.]);
                self.text(
                    "保存后读取近一年的公开贡献记录。",
                    [x, y + 77., r, y + 103.],
                    1,
                    self.c.quiet,
                );
                self.button(
                    "重新获取",
                    [x, y + 115., x + 96., y + 147.],
                    Hit::Form(Cmd::Refresh),
                    !e.dirty,
                    false,
                );
            }
            Devtools => {
                self.text("组件标题", [x, y, r, y + 25.], 0, self.c.quiet);
                self.form_field(Field::Title, "开发工具", [x, y + 31., r, y + 65.]);
                self.text(
                    "点击桌面卡片复制时间戳、UUID 或随机密码。",
                    [x, y + 79., r, y + 105.],
                    1,
                    self.c.quiet,
                );
            }
            Translate => {
                let dir = &d.translate_direction;
                self.option_row(
                    x,
                    r,
                    y,
                    &[
                        (
                            "自动识别",
                            Cmd::Direction("auto"),
                            dir.is_empty() || dir == "auto",
                        ),
                        ("中 → 英", Cmd::Direction("zh2en"), dir == "zh2en"),
                        ("英 → 中", Cmd::Direction("en2zh"), dir == "en2zh"),
                    ],
                );
                self.form_field(
                    Field::Source,
                    "输入原文，按回车翻译，Shift + 回车换行",
                    [x, y + 37., r, y + 110.],
                );
                let result = if model.info.translating {
                    "正在翻译…"
                } else if !model.info.translate_error.is_empty() {
                    &model.info.translate_error
                } else {
                    "翻译时原文将发送至 MyMemory"
                };
                self.text(result, [x, y + 119., r - 86., y + 153.], 1, self.c.quiet);
                self.button(
                    "复制译文",
                    [r - 80., y + 120., r, y + 152.],
                    Hit::Form(Cmd::Copy),
                    !model.info.translated_text().is_empty()
                        && d.translate_source == model.info.details.translate_source
                        && *dir == model.info.details.translate_direction,
                    false,
                );
            }
            Task => {
                self.text("待办事项", [x, y, r - 118., y + 24.], 0, self.c.quiet);
                self.text(
                    "分钟 · 0 正计时",
                    [r - 112., y, r, y + 24.],
                    1,
                    self.c.quiet,
                );
                self.form_field(Field::Task, "输入待办内容", [x, y + 27., r - 118., y + 60.]);
                self.form_field(Field::Minutes, "0", [r - 112., y + 27., r, y + 60.]);
                self.button(
                    if d.paused_at != 0 {
                        "继续"
                    } else if d.started == 0 {
                        "开始"
                    } else {
                        "暂停"
                    },
                    [x, y + 75., x + 84., y + 107.],
                    Hit::Form(Cmd::Timer),
                    true,
                    false,
                );
                self.button(
                    "重新计时",
                    [x + 92., y + 75., x + 186., y + 107.],
                    Hit::Form(Cmd::Restart),
                    true,
                    false,
                );
                self.text(
                    "更改待办或时长后，保存会重新开始计时。",
                    [x, y + 117., r, y + 142.],
                    1,
                    self.c.quiet,
                );
            }
            Music => {
                let list = players(model.info);
                let pages = list.len().div_ceil(ROWS);
                let page = e.page.min(pages.saturating_sub(1));
                self.text("桌面播放器", [x, y, r - 106., y + 28.], 0, self.c.quiet);
                self.pager(r, y, page, pages);
                for (i, id) in list.into_iter().enumerate().skip(page * ROWS).take(ROWS) {
                    let t = y + 35. + (i % ROWS) as f32 * 35.;
                    let label = if id.is_empty() {
                        "自动跟随当前播放"
                    } else {
                        id.rsplit(['\\', '/']).next().unwrap_or(id)
                    };
                    self.segment(
                        label,
                        [x, t, r, t + 30.],
                        Hit::Form(Cmd::Player(i)),
                        d.player == id,
                    );
                }
            }
            Calendar => {
                self.text("横版日历显示农历", [x, y, r - 54., y + 34.], 0, self.c.text);
                self.switch(
                    r - 44.,
                    y + 17.,
                    !d.calendar_hide_lunar,
                    Hit::Form(Cmd::Toggle),
                    true,
                );
            }
            Quote => {
                self.button(
                    "换一句",
                    [x, y, x + 92., y + 34.],
                    Hit::Form(Cmd::Refresh),
                    true,
                    false,
                );
                self.button(
                    "复制句子",
                    [x + 100., y, x + 192., y + 34.],
                    Hit::Form(Cmd::Copy),
                    true,
                    false,
                );
                self.text(
                    &model.info.quote_source,
                    [x, y + 44., r, y + 71.],
                    0,
                    self.c.quiet,
                );
            }
            _ => {}
        }
    }
}
