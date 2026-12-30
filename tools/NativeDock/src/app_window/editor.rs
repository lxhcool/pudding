use super::*;
use crate::{
    desktop_clock::{
        cards,
        layout::{self, Category, Shape},
    },
    workspace::info::{self, City, Details, MomentEntry, SnippetItem, TodoItem},
};
use windows::Win32::System::SystemInformation::GetLocalTime;

pub const WORDS: [&str; 10] = [
    "圆满", "暴富", "平安", "顺遂", "开心", "暴瘦", "上岸", "无忧", "大吉", "自由",
];
pub const CITIES: [&str; 7] = ["厦门", "北京", "上海", "广州", "深圳", "杭州", "成都"];
pub const CAPTIONS: [&str; 5] = [
    "秋风微凉，热咖啡与阳光正好。今天也是充实治愈的一天 ☕️🍃",
    "傍晚在海边散步，看到了极其温柔的晚霞余晖 🌅✨",
    "生活原本沉闷，但跑起来就有风 🏃💨",
    "平凡日子里，也有冒泡的小欢喜 🫧",
    "今日任务已清空，开启快乐模式 🎉",
];
pub const EVENTS: [&str; 4] = ["元旦跨年", "国庆节", "高考倒计时", "考研冲刺"];
pub const ROWS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Filter,
    DockDateFormat,
    Font,
    GlobalFont,
    FontSearch,
    City,
    Start,
    End,
    Pay,
    Sticker,
    Event,
    Date,
    Task,
    Minutes,
    Title,
    Todo(usize),
    Label(usize),
    Value(usize),
    Note,
    User,
    Author,
    Location,
    Body,
    Images,
    Source,
    Url,
    Icon,
}

impl Field {
    pub fn multiline(self) -> bool {
        matches!(self, Self::Body | Self::Images | Self::Note | Self::Source)
    }
    pub fn limit(self) -> usize {
        match self {
            Self::Date => 10,
            Self::DockDateFormat => 48,
            Self::Start | Self::End => 5,
            Self::Pay => 2,
            Self::Minutes => 6,
            Self::Sticker => 4,
            Self::Source => 500,
            Self::Images | Self::Note | Self::Body => 32767,
            Self::Url | Self::Icon | Self::Value(_) => 4096,
            _ => 256,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormAction {
    Save(bool),
    Reset,
    Fonts(bool),
    Size(Shape),
    Page(usize),
    Set(Field, &'static str),
    Event(usize),
    Add,
    Remove(usize),
    Check(usize),
    Samples,
    Inspire,
    NewMoment,
    DeleteMoment,
    Toggle,
    Style(&'static str),
    Platform(&'static str),
    Direction(&'static str),
    Timer,
    Restart,
    Player(usize),
    PickFont(usize),
    SearchCity,
    PickCity(usize),
    Refresh,
    Copy,
    ClearFilter,
    PasteImage,
}

pub struct Editor {
    pub kind: Widget,
    pub draft: Details,
    original: Details,
    pub number: String,
    pub moment: MomentEntry,
    pub font: String,
    pub fonts: bool,
    pub font_search: String,
    pub page: usize,
    pub size: Option<Shape>,
    pub dirty: bool,
    pub message: Option<(&'static str, bool)>,
    pub cities: Vec<City>,
    pub lookup: Option<Receiver<Vec<City>>>,
    pub(super) pasted: Vec<widget_images::PastedImage>,
}

pub fn players(info: &info::Info) -> Vec<&str> {
    let mut list = vec!["", "网易云音乐"];
    for id in info.players.iter().chain([&info.details.player]) {
        if !list.contains(&id.as_str()) {
            list.push(id);
        }
    }
    list
}

impl Editor {
    pub(super) fn new(kind: Widget, details: &Details) -> Self {
        let mut draft = details.clone();
        let number = if kind == Widget::Task {
            draft.minutes.to_string()
        } else {
            if draft.work_start.is_empty() {
                draft.work_start = "09:00".into();
            }
            if draft.work_end.is_empty() {
                draft.work_end = "18:00".into();
            }
            if draft.pay_day == 0 {
                draft.pay_day = 15;
            }
            draft.pay_day.to_string()
        };
        Self {
            kind,
            original: details.clone(),
            number,
            moment: draft.current_moment(),
            font: draft
                .fonts
                .get(&format!("{kind:?}"))
                .cloned()
                .unwrap_or_default(),
            draft,
            fonts: matches!(kind, Widget::Clock | Widget::Date | Widget::Monitor),
            font_search: String::new(),
            page: 0,
            dirty: false,
            size: None,
            message: None,
            cities: vec![],
            lookup: None,
            pasted: vec![],
        }
    }
    pub fn matching_fonts(&self) -> Vec<(usize, &'static String)> {
        let q = self.font_search.trim().to_lowercase();
        form_input::families()
            .iter()
            .enumerate()
            .filter(|(_, s)| q.is_empty() || s.to_lowercase().contains(&q))
            .collect()
    }
    pub fn value(&self, f: Field) -> &str {
        use Field::*;
        let d = &self.draft;
        match f {
            Filter | DockDateFormat => "",
            Font => &self.font,
            GlobalFont => &d.font,
            FontSearch => &self.font_search,
            City => &d.city,
            Start => &d.work_start,
            End => &d.work_end,
            Pay | Minutes => &self.number,
            Sticker => &d.sticker,
            Event => &d.event,
            Date => &d.deadline,
            Task => &d.task,
            Title => match self.kind {
                Widget::Todo => &d.todo_title,
                Widget::Note => &d.note_title,
                Widget::Snippet => &d.snippet_title,
                Widget::Devtools => &d.devtools_title,
                _ => &d.bookmark_title,
            },
            Todo(i) => d.todos.get(i).map_or("", |v| &v.text),
            Label(i) => d.snippets.get(i).map_or("", |v| &v.label),
            Value(i) => d.snippets.get(i).map_or("", |v| &v.value),
            Note => &d.note,
            User => &d.github_user,
            Author => &self.moment.author,
            Location => &self.moment.location,
            Body => &self.moment.text,
            Images => &self.moment.image,
            Source => &d.translate_source,
            Url => &d.bookmark_url,
            Icon => &d.bookmark_icon,
        }
    }
    pub fn update(&mut self, f: Field, text: String) {
        use Field::*;
        let d = &mut self.draft;
        self.message = None;
        match f {
            Filter | DockDateFormat => return,
            Font => self.font = text,
            GlobalFont => d.font = text,
            FontSearch => {
                self.font_search = text;
                self.page = 0;
                return;
            }
            City => {
                d.city = text;
                d.weather_auto = false;
                d.coordinates = None;
                self.lookup = None;
                self.cities.clear();
                self.page = 0;
            }
            Start => d.work_start = text,
            End => d.work_end = text,
            Pay => {
                d.pay_day = text.parse().unwrap_or(0);
                self.number = text;
            }
            Minutes => {
                d.minutes = text.parse().unwrap_or(0);
                self.number = text;
            }
            Sticker => d.sticker = text,
            Event => d.event = text,
            Date => d.deadline = text,
            Task => d.task = text,
            Title => match self.kind {
                Widget::Todo => d.todo_title = text,
                Widget::Note => d.note_title = text,
                Widget::Snippet => d.snippet_title = text,
                Widget::Devtools => d.devtools_title = text,
                _ => d.bookmark_title = text,
            },
            Todo(i) => {
                if let Some(v) = d.todos.get_mut(i) {
                    v.text = text
                }
            }
            Label(i) => {
                if let Some(v) = d.snippets.get_mut(i) {
                    v.label = text
                }
            }
            Value(i) => {
                if let Some(v) = d.snippets.get_mut(i) {
                    v.value = text
                }
            }
            Note => d.note = text,
            User => d.github_user = text,
            Author => self.moment.author = text,
            Location => self.moment.location = text,
            Body => self.moment.text = text,
            Images => self.moment.image = text,
            Source => d.translate_source = text,
            Url => d.bookmark_url = text,
            Icon => d.bookmark_icon = text,
        }
        self.dirty = true;
    }
    pub fn translate_on_save(&self) -> bool {
        self.kind == Widget::Translate
            && !self.fonts
            && !self.draft.translate_source.trim().is_empty()
    }
    pub fn preview(&self) -> Details {
        let mut d = self.draft.clone();
        let key = format!("{:?}", self.kind);
        if self.font.trim().is_empty() {
            d.fonts.remove(&key);
        } else {
            d.fonts.insert(key, self.font.trim().into());
        }
        if self.kind == Widget::Moment {
            d.edit_moment(self.moment.clone());
        }
        d
    }
    fn poll(&mut self) {
        if let Some(rx) = &self.lookup {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                result => {
                    self.cities = result.unwrap_or_default();
                    self.lookup = None;
                    if self.cities.is_empty() {
                        self.message = Some(("未找到城市，换个名称试试", true));
                    }
                }
            }
        }
    }
    fn select_event(&mut self, i: usize) {
        let t = unsafe { GetLocalTime() };
        let y = t.wYear;
        self.draft.event = EVENTS[i].into();
        self.draft.deadline = match i {
            0 => format!("{}-01-01", y + 1),
            1 => format!("{y}-10-01"),
            2 => format!("{}-06-07", y + u16::from(t.wMonth >= 7)),
            _ => format!("{}-12-20", y + u16::from(t.wMonth == 12 && t.wDay > 25)),
        };
    }
    fn timer(&mut self, cmd: FormAction, now: u64) -> std::result::Result<(), &'static str> {
        let d = &mut self.draft;
        d.task = d.task.trim().into();
        if self.number.is_empty()
            || !self.number.bytes().all(|n| n.is_ascii_digit())
            || d.minutes > 999999
        {
            return Err("分钟数请输入 0 到 999999 的整数");
        }
        if d.task.is_empty() && matches!(cmd, FormAction::Timer | FormAction::Restart) {
            return Err("请先输入待办事项");
        }
        if d.started == 0
            || d.task != self.original.task
            || d.minutes != self.original.minutes
            || cmd == FormAction::Restart
        {
            d.started = now;
            d.paused_at = 0;
        } else if cmd == FormAction::Timer {
            if d.paused_at == 0 {
                d.paused_at = now;
            } else {
                d.started = d.started.saturating_add(now.saturating_sub(d.paused_at));
                d.paused_at = 0;
            }
        }
        Ok(())
    }
    // Merge only this card's fields into the current file. A desktop click may
    // have updated a different card while the user was editing.
    fn changes(
        &mut self,
        current: &Details,
        cmd: FormAction,
    ) -> std::result::Result<Details, &'static str> {
        use Widget::*;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        if self.kind == Task {
            self.timer(cmd, now)?;
        }
        let mut d = self.preview();
        let mut out = current.clone();
        macro_rules! apply {
            ($($field:ident),+) => {{
                $(if d.$field != self.original.$field {
                    if current.$field != self.original.$field && current.$field != d.$field {
                        return Err("桌面内容已变化，请点撤销后重新编辑");
                    }
                    out.$field = d.$field;
                })+
            }};
        }
        let key = format!("{:?}", self.kind);
        if d.fonts.get(&key) != self.original.fonts.get(&key) {
            if current.fonts.get(&key) != self.original.fonts.get(&key)
                && current.fonts.get(&key) != d.fonts.get(&key)
            {
                return Err("字体已变化，请点撤销后重新编辑");
            }
            if let Some(font) = d.fonts.remove(&key) {
                out.fonts.insert(key, font);
            } else {
                out.fonts.remove(&key);
            }
        }
        match self.kind {
            Bookmark => {
                d.bookmark_url = d.bookmark_url.trim().into();
                if !d.bookmark_url.contains("://") && !d.bookmark_url.is_empty() {
                    d.bookmark_url = format!("https://{}", d.bookmark_url);
                }
                let Some((scheme, rest)) = d.bookmark_url.split_once("://") else {
                    return Err("请填写网站地址");
                };
                let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
                let valid_host = !host.contains('@')
                    && match host.split_once(':') {
                        None => !host.is_empty(),
                        Some((name, port)) => !name.is_empty() && port.parse::<u16>().is_ok(),
                    };
                if !matches!(scheme, "http" | "https")
                    || !valid_host
                    || rest.contains(['\\', '"', '<', '>'])
                    || rest.chars().any(|c| c.is_whitespace() || c.is_control())
                {
                    return Err("请输入有效的 HTTP 或 HTTPS 网址");
                }
                if d.bookmark_title.trim().is_empty() {
                    d.bookmark_title = host.trim_start_matches("www.").to_owned();
                }
                d.bookmark_icon = d.bookmark_icon.trim().trim_matches('"').into();
                apply!(
                    bookmark_title,
                    bookmark_url,
                    bookmark_icon,
                    bookmark_hide_title
                );
            }
            Sticker => {
                d.sticker = d.sticker.trim().into();
                if d.sticker.chars().count() > 2 {
                    return Err("胶囊最多显示两个字");
                }
                apply!(sticker, sticker_style, sticker_overflow);
            }
            Countdown => {
                if !d.deadline.is_empty()
                    && (d.deadline.len() != 10 || cards::date(&d.deadline).is_none())
                {
                    return Err("日期格式应为 yyyy-MM-dd");
                }
                if !d.event.trim().is_empty() && d.deadline.is_empty() {
                    return Err("请填写目标日期");
                }
                apply!(event, deadline);
            }
            Work => {
                let valid =
                    |s: &str| cards::minutes(s).filter(|_| s.len() == 5 && s.as_bytes()[2] == b':');
                if !matches!((valid(&d.work_start),valid(&d.work_end)),(Some(a),Some(b)) if a<b) {
                    return Err("请填写同一天的起止时间，如 09:00 到 18:00");
                }
                if !(1..=31).contains(&d.pay_day) {
                    return Err("发薪日请输入 1 到 31");
                }
                apply!(work_start, work_end, pay_day);
            }
            Weather => {
                d.city = d.city.trim().into();
                apply!(city, coordinates, weather_auto);
            }
            Music => apply!(player),
            Task => apply!(task, minutes, started, paused_at),
            Todo => {
                d.todos.retain(|i| !i.text.trim().is_empty());
                if d.todos != self.original.todos || d.todo_title != self.original.todo_title {
                    out.todo_updated_at = info::updated_at();
                }
                apply!(todo_title, todos);
            }
            Note => {
                if d.note != self.original.note || d.note_title != self.original.note_title {
                    out.note_updated_at = info::updated_at();
                }
                apply!(note_title, note);
            }
            Snippet => {
                d.snippets
                    .retain(|i| !i.value.trim().is_empty() || !i.label.trim().is_empty());
                if d.snippets
                    .iter()
                    .any(|i| i.value.trim().is_empty() || i.label.trim().is_empty())
                {
                    return Err("请补全短语名称和内容");
                }
                apply!(snippet_title, snippets);
            }
            Devtools => apply!(devtools_title),
            Translate => {
                if d.translate_source != current.translate_source
                    || d.translate_direction != current.translate_direction
                {
                    out.translate_result.clear();
                }
                apply!(translate_source, translate_direction);
            }
            Github => {
                d.github_user = d.github_user.trim().trim_start_matches('@').into();
                if d.github_user.len() > 39
                    || !d
                        .github_user
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    || d.github_user.starts_with('-')
                    || d.github_user.ends_with('-')
                    || d.github_user.contains("--")
                {
                    return Err("请填写 GitHub 用户名，留空恢复默认");
                }
                apply!(github_user);
            }
            Moment => {
                let mut post = d.current_moment();
                let images: Vec<_> = post
                    .image
                    .lines()
                    .map(|s| s.trim().trim_matches('"'))
                    .filter(|s| !s.is_empty())
                    .collect();
                if images.len() > 9 {
                    return Err("每条动态最多可添加 9 张图");
                }
                post.image = images.join("\n");
                if post.timestamp == 0 && (!post.text.is_empty() || !post.image.is_empty()) {
                    post.timestamp = now;
                }
                d.edit_moment(post);
                apply!(
                    moment_author,
                    moment_text,
                    moment_location,
                    moment_image,
                    moment_timestamp,
                    moment_liked,
                    moment_history,
                    moment_index,
                    moment_image_index
                );
            }
            Hotboard => apply!(hotboard_platform),
            Calendar => apply!(calendar_hide_lunar),
            _ => {}
        }
        apply!(font);
        Ok(out)
    }
}

impl State {
    pub fn in_store(&self) -> bool {
        self.feature == Feature::Widgets
            && self.widget_tab == 1
            && self.pending.is_none()
            && self.picker.is_none()
    }
    pub fn in_category(&self, k: Widget) -> bool {
        if k.retired() {
            return false;
        }
        let q = self.widget_search.trim().to_lowercase();
        (self.widget_category == Category::All || k.category() == self.widget_category)
            && (q.is_empty()
                || format!("{} {} {k:?}", k.name(), k.description())
                    .to_lowercase()
                    .contains(&q))
    }
}

impl AppWindow {
    pub fn edit_widget(&mut self, kind: Widget) {
        if kind.app() {
            return;
        }
        self.blur_input();
        if self.state.picker.take().is_some() {
            self.set_search("");
        }
        self.state.pending = None;
        self.state.widget_tab = 1;
        self.state.widget_category = Category::All;
        self.state.widget_search.clear();
        self.state.selected_card = kind;
        self.state.selection = Selection::one(kind);
        self.state.widget_drag = None;
        self.state.marquee = None;
        self.state.focus = None;
        self.state.scroll = layout::GALLERY
            .iter()
            .position(|&k| k == kind)
            .unwrap_or(0)
            .saturating_sub(2) as f32
            * 62.;
        self.invalidate();
    }
    pub(super) fn prepare_editor(&mut self, model: &Model<'_>) {
        if !self.state.in_store() {
            self.blur_input();
            return;
        }
        let kind = self.state.selected_card;
        if kind.app() {
            self.state.selected_card = Widget::Weather;
        }
        let kind = self.state.selected_card;
        if self.state.editor.as_ref().is_none_or(|e| e.kind != kind) {
            if self.state.input != Some(Field::Filter) {
                self.blur_input();
            }
            if let Some(prev) = self.state.editor.take()
                && prev.dirty
            {
                self.state.drafts.push(prev);
            }
            self.state.editor = Some(
                if let Some(i) = self.state.drafts.iter().position(|d| d.kind == kind) {
                    self.state.drafts.swap_remove(i)
                } else {
                    Editor::new(kind, &model.info.details)
                },
            );
        }
        let e = self.state.editor.as_mut().unwrap();
        if !e.dirty && self.state.input.is_none() && e.original != model.info.details {
            let mut next = Editor::new(kind, &model.info.details);
            next.fonts = e.fonts;
            next.page = e.page;
            *e = next;
        }
        e.poll();
    }

    pub fn widget_saved(
        &mut self,
        kind: Widget,
        details: &Details,
        added: bool,
        details_saved: bool,
        error: Option<&'static str>,
    ) {
        if let Some(e) = self.state.editor.as_mut().filter(|e| e.kind == kind) {
            if details_saved {
                e.keep_images(details);
            }
            if let Some(reason) = error {
                e.message = Some((reason, true));
            } else {
                let mut next = Editor::new(kind, details);
                next.fonts = e.fonts;
                next.page = e.page;
                next.message = Some((
                    if added {
                        "已添加到桌面"
                    } else {
                        "已保存"
                    },
                    false,
                ));
                *e = next;
                self.state.selection = Selection::one(kind);
            }
        }
        self.invalidate();
    }

    pub(super) fn form_action(&mut self, cmd: FormAction, model: &Model<'_>) -> Option<Action> {
        use FormAction::*;
        let owner = self.hwnd();
        let e = self.state.editor.as_mut()?;
        let k = e.kind;
        e.message = None;
        match cmd {
            Save(_) | Timer | Restart => {
                let mut layout = model.desktop_layout();
                let display = layout::desktop_display();
                let add = cmd == Save(true) && !layout.get(k).enabled;
                let size = e.size.unwrap_or_else(|| layout.gallery_shape(k));
                if (e.size.is_some() || add && size != layout.shape(k))
                    && !layout.apply_shape(k, size, display)
                {
                    e.message = Some(("位置不足，换个尺寸试试", true));
                    return None;
                }
                if add {
                    let mut c = layout.get(k);
                    c.enabled = true;
                    layout.change(k, c);
                    layout.arrangement.custom = true;
                    let grid = layout.arrange(display);
                    if !grid.editable || grid.get(k).is_none() {
                        e.message = Some(("桌面空间不足，请先整理排版", true));
                        return None;
                    }
                    layout.remember(&grid);
                }
                let Ok(current) = Details::try_load(&model.settings.root) else {
                    e.message = Some(("无法读取已有配置，未覆盖原文件", true));
                    return None;
                };
                match e.changes(&current, cmd) {
                    Err(reason) => e.message = Some((reason, true)),
                    Ok(d) => {
                        return Some(Action::SaveWidget {
                            kind: k,
                            details: Box::new(d),
                            layout: (add || e.size.is_some()).then_some(layout),
                            translate: cmd == Save(false) && e.translate_on_save(),
                        });
                    }
                }
                return None;
            }
            Reset => {
                *e = Editor::new(k, &model.info.details);
                return None;
            }
            Fonts(show) => {
                e.fonts = show;
                e.page = 0;
                return None;
            }
            Page(p) => {
                e.page = p;
                return None;
            }
            ClearFilter => {
                self.state.widget_search.clear();
                self.state.scroll = 0.;
                return None;
            }
            PasteImage => {
                e.paste_image(owner, &model.settings.root);
                return None;
            }
            Refresh => return Some(Action::RefreshWidget(k)),
            Copy => {
                let s = match k {
                    Widget::Note => &e.draft.note,
                    Widget::Quote => cards::quote_text(Some(model.info)),
                    _ => model.info.translated_text(),
                };
                let ok = !s.is_empty() && crate::shell_actions::clipboard(owner, s).is_ok();
                e.message = Some((
                    if ok {
                        "已复制"
                    } else {
                        "没有可复制的内容"
                    },
                    !ok,
                ));
                return None;
            }
            Set(f, text) => e.update(f, text.into()),
            Size(s) => e.size = Some(s),
            Event(i) => e.select_event(i),
            Check(i) => {
                let item = e.draft.todos.get_mut(i)?;
                item.done = !item.done;
            }
            Add => {
                let i = if k == Widget::Todo {
                    e.draft.todos.push(TodoItem::default());
                    e.draft.todos.len() - 1
                } else {
                    e.draft.snippets.push(SnippetItem::default());
                    e.draft.snippets.len() - 1
                };
                self.state.input = Some(if k == Widget::Todo {
                    Field::Todo(i)
                } else {
                    Field::Label(i)
                });
                e.page = i / ROWS;
            }
            Remove(i) => {
                let len = if k == Widget::Todo {
                    e.draft.todos.get(i)?;
                    e.draft.todos.remove(i);
                    e.draft.todos.len()
                } else {
                    e.draft.snippets.get(i)?;
                    e.draft.snippets.remove(i);
                    e.draft.snippets.len()
                };
                e.page = e.page.min(len.saturating_sub(1) / ROWS);
            }
            Samples => {
                if k == Widget::Todo {
                    e.draft.todos = Details::default_todos();
                } else {
                    e.draft.snippets = Details::default_snippets();
                }
                e.page = 0;
            }
            Inspire => {
                let i = CAPTIONS
                    .iter()
                    .position(|s| *s == e.moment.text)
                    .map_or(0, |i| (i + 1) % CAPTIONS.len());
                e.moment.text = CAPTIONS[i].into();
            }
            NewMoment | DeleteMoment => {
                if cmd == NewMoment {
                    e.draft.edit_moment(e.moment.clone());
                    e.draft.new_moment();
                } else {
                    e.draft.delete_moment();
                }
                e.moment = e.draft.current_moment();
            }
            Toggle => match k {
                Widget::Sticker => {
                    e.draft.sticker_overflow = if e.draft.sticker_overflow == "protrude" {
                        "bleed"
                    } else {
                        "protrude"
                    }
                    .into()
                }
                Widget::Calendar => e.draft.calendar_hide_lunar ^= true,
                Widget::Bookmark => e.draft.bookmark_hide_title ^= true,
                Widget::Weather => {
                    e.draft.weather_auto ^= true;
                    e.draft.coordinates = None;
                }
                _ => return None,
            },
            Style(style) => e.draft.sticker_style = style.into(),
            Platform(id) => e.draft.hotboard_platform = id.into(),
            Direction(id) => e.draft.translate_direction = id.into(),
            Player(i) => e.draft.player = (*players(model.info).get(i)?).into(),
            PickFont(i) => e.font = form_input::families().get(i)?.clone(),
            SearchCity => {
                let query = e.draft.city.trim().to_owned();
                if query.is_empty() {
                    e.message = Some(("请先输入城市名称", true));
                    return None;
                }
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(info::search_cities(&query));
                });
                e.page = 0;
                e.cities.clear();
                e.lookup = Some(rx);
                return None;
            }
            PickCity(i) => {
                let city = e.cities.get(i)?;
                e.draft.city = city.name.clone();
                e.draft.coordinates = Some(city.coordinates);
                e.draft.weather_auto = false;
                e.cities.clear();
            }
        }
        e.dirty = true;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_and_fonts_update_only_the_chosen_widget() {
        let saved = Details::default();
        let mut editor = Editor::new(Widget::Note, &saved);
        editor.update(Field::Title, "想法".into());
        editor.update(Field::Note, "第一行\n第二行".into());
        editor.update(Field::Font, "Arial".into());
        let mut live = saved.clone();
        live.sticker = "顺遂".into();
        live.fonts.insert("Clock".into(), "Segoe UI".into());
        let d = editor.changes(&live, FormAction::Save(false)).unwrap();
        assert_eq!(d.note, "第一行\n第二行");
        assert_eq!(d.sticker, "顺遂");
        assert_eq!(d.widget_font(Widget::Note), Some("Arial"));
        assert_eq!(d.widget_font(Widget::Clock), Some("Segoe UI"));
        assert!(saved.note.is_empty());
        live.note = "另一个编辑".into();
        assert!(editor.changes(&live, FormAction::Save(false)).is_err());
    }
    #[test]
    fn stale_draft_preserves_fonts_and_translation_requires_content_tab() {
        let saved = Details::default();
        let mut editor = Editor::new(Widget::Translate, &saved);
        editor.update(Field::Source, "Hello".into());
        assert!(editor.translate_on_save());
        editor.fonts = true;
        assert!(!editor.translate_on_save());
        let mut live = saved.clone();
        live.fonts.insert("Translate".into(), "Arial".into());
        let merged = editor.changes(&live, FormAction::Save(false)).unwrap();
        assert_eq!(merged.widget_font(Widget::Translate), Some("Arial"));
        editor.update(Field::Font, "Consolas".into());
        assert!(editor.changes(&live, FormAction::Save(false)).is_err());
    }

    #[test]
    fn validate_settings_and_normalize_bookmarks() {
        let d = Details::default();
        let mut editor = Editor::new(Widget::Bookmark, &d);
        for value in [
            "file:///C:/Windows",
            "javascript:alert(1)",
            "https://",
            "https://a b",
            "https://good@bad",
        ] {
            editor.update(Field::Url, value.into());
            assert!(
                editor.changes(&d, FormAction::Save(true)).is_err(),
                "{value}"
            );
        }
        editor.update(Field::Url, "www.example.org/x".into());
        let bookmark = editor.changes(&d, FormAction::Save(true)).unwrap();
        assert_eq!(bookmark.bookmark_title, "example.org");
        assert_eq!(bookmark.bookmark_url, "https://www.example.org/x");
        let mut editor = Editor::new(Widget::Countdown, &d);
        editor.update(Field::Date, "2025-02-29".into());
        assert!(editor.changes(&d, FormAction::Save(false)).is_err());
        editor.update(Field::Date, "2028-02-29".into());
        assert!(editor.changes(&d, FormAction::Save(false)).is_ok());
        let mut editor = Editor::new(Widget::Work, &d);
        editor.update(Field::Start, "18:01".into());
        assert!(editor.changes(&d, FormAction::Save(false)).is_err());
    }

    #[test]
    fn all_gallery_cards_render_offscreen_with_inline_controls() {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.unwrap();
        let root = std::env::temp_dir().join(format!("gallery-{}", std::process::id()));
        let settings = Settings::new(root.clone(), root.join("unused"));
        let mut info = info::Info::default();
        info.details = Details::load(&root);
        info.details.note = "周一下午整理资料\n记得带上相机".into();
        let update = crate::updates::Updater::new(None, Instant::now());
        let model = Model {
            info: &info,
            track: None,
            scene: 0,
            update: &update,
            settings: &settings,
            enabled: true,
            taskbar: false,
            startup: false,
            light: false,
            saved: None,
        };
        let mut state = State::new(Feature::Widgets);
        state.widget_tab = 1;
        for (w, h, scale) in [(960, 720, 1.), (1025, 800, 1.25)] {
            let mut frame = view::Frame::new((w, h, scale)).unwrap();
            for k in layout::GALLERY {
                state.selected_card = k;
                state.scroll = (layout::GALLERY
                    .iter()
                    .position(|&item| item == k)
                    .unwrap()
                    .saturating_sub(2)
                    * 62) as f32;
                state.editor = Some(Editor::new(k, &info.details));
                let mut areas = Vec::new();
                frame
                    .render(
                        &state,
                        &model,
                        &mut areas,
                        &mut HashMap::new(),
                        false,
                        None,
                        None,
                    )
                    .unwrap();
                assert!(
                    areas
                        .iter()
                        .any(|a| a.hit == Hit::Form(FormAction::Save(true))),
                    "{k:?}"
                );
                assert!(
                    !areas
                        .iter()
                        .any(|a| matches!(a.hit, Hit::Tool(crate::workspace::Tool::Configure(_))))
                );
                let inputs: Vec<_> = areas
                    .iter()
                    .filter(|a| matches!(a.hit, Hit::Input(_)))
                    .collect();
                for (i, a) in inputs.iter().enumerate() {
                    let [l, t, r, b] = a.rect;
                    assert!(
                        r - l > 32.
                            && b - t >= 26.
                            && r <= w as f32 / scale
                            && b <= h as f32 / scale,
                        "{k:?} {:?}",
                        a.rect
                    );
                    for other in &inputs[..i] {
                        let [x, y, u, v] = other.rect;
                        assert!(
                            l >= u || r <= x || t >= v || b <= y,
                            "{k:?} overlapping inputs"
                        );
                    }
                }
                if let Some(path) = std::env::var_os("PUDDING_TEST_GALLERY")
                    && matches!(
                        k,
                        Widget::Note
                            | Widget::Todo
                            | Widget::Sticker
                            | Widget::Clock
                            | Widget::Bookmark
                            | Widget::Moment
                            | Widget::Calendar
                            | Widget::Work
                            | Widget::Weather
                            | Widget::Countdown
                    )
                {
                    frame
                        .canvas
                        .preview_bmp(&std::path::Path::new(&path).join(format!("{k:?}-{w}.bmp")))
                        .unwrap();
                }
                // Exercise every size offered by the gallery at both DPIs.
                let layout = DesktopLayout::current(&settings.preferences);
                let current = layout.gallery_shape(k);
                for &size in Shape::gallery_options(k, current) {
                    assert!(
                        areas
                            .iter()
                            .any(|a| a.hit == Hit::Form(FormAction::Size(size)))
                    );
                    if size == current {
                        continue;
                    }
                    state.editor.as_mut().unwrap().size = Some(size);
                    frame
                        .render(
                            &state,
                            &model,
                            &mut areas,
                            &mut HashMap::new(),
                            false,
                            None,
                            None,
                        )
                        .unwrap();
                }
            }
            for (name, feature, section) in [
                ("Home", Feature::Home, Section::General),
                ("General", Feature::Dock, Section::General),
                ("Modules", Feature::Dock, Section::Modules),
                ("Pins", Feature::Dock, Section::Pins),
                ("Scenes", Feature::Dock, Section::Tools),
                ("Layout", Feature::Widgets, Section::General),
            ] {
                let mut page = State::new(feature);
                page.section = section;
                frame
                    .render(
                        &page,
                        &model,
                        &mut Vec::new(),
                        &mut HashMap::new(),
                        false,
                        None,
                        None,
                    )
                    .unwrap();
                if let Some(path) = std::env::var_os("PUDDING_TEST_GALLERY") {
                    frame
                        .canvas
                        .preview_bmp(&std::path::Path::new(&path).join(format!("{name}-{w}.bmp")))
                        .unwrap();
                }
            }
        }
        unsafe { RoUninitialize() };
    }
}
