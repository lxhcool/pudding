//! Native Station widget faces. Drawing and hit testing use the same layout,
//! including at different desktop DPIs and when a tile has been resized.
mod frame;
mod view;

use super::{Hover, SYSTEMTIME};
use crate::{
    desktop_clock::layout::{Shape, Widget},
    graphics::Drawing,
    workspace::info::{Details, GithubData, HotItem, Info, MomentEntry, SnippetItem, TodoItem},
};
use frame::Frame;
use windows::core::Result;

use crate::workspace::info::CopyItem;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Edit,
    Todo(usize),
    RemoveTodo(usize),
    Copy(CopyItem),
    Platform(&'static str),
    OpenItem(usize),
    Refresh,
    OpenGithub,
    Like,
    ShowMoment(usize),
    RemoveMoment,
    NextImage,
    Direction(&'static str),
    OpenTranslation,
}

#[derive(PartialEq)]
enum Face {
    Todos(String, Vec<TodoItem>),
    Memo {
        title: String,
        body: String,
        month: u16,
        day: u16,
        weekday: u16,
    },
    HotList(String, Vec<HotItem>),
    Github(GithubData),
    Moment {
        entry: MomentEntry,
        index: usize,
        total: usize,
        image: usize,
        age: String,
    },
    Snippets(String, Vec<SnippetItem>),
    Devtools(String, u64),
    Translate {
        source: String,
        result: String,
        direction: String,
        error: bool,
        loading: bool,
    },
}

#[derive(PartialEq)]
pub struct Card {
    face: Face,
    copied: Option<CopyItem>,
    pub scroll: usize,
}

fn label(s: &str, default: &str) -> String {
    if s.trim().is_empty() {
        default.into()
    } else {
        s.trim().into()
    }
}

fn age(timestamp: u64, now: u64) -> String {
    if timestamp == 0 {
        return String::new();
    }
    let elapsed = now.saturating_sub(timestamp);
    match elapsed {
        0..60 => "刚刚".to_owned(),
        60..3600 => format!("{}分钟前", elapsed / 60),
        3600..86400 => format!("{}小时前", elapsed / 3600),
        _ => format!("{}天前", elapsed / 86400),
    }
}

impl Card {
    pub fn read(
        kind: Widget,
        t: SYSTEMTIME,
        info: Option<&Info>,
        details: Option<&Details>,
    ) -> Self {
        use Widget::*;
        let sample;
        let d = if let Some(d) = details {
            d
        } else {
            sample = Details {
                todos: Details::default_todos(),
                note: "记录重要的备忘，而不只是紧急的任务。碎片记忆，给每一个重要的闪念与灵感加上记录...".into(),
                snippets: Details::default_snippets(),
                moment_text: "秋风微凉，热咖啡与阳光正好。今天也是充实治愈的一天".into(),
                moment_location: "城市街角咖啡馆".into(),
                ..Default::default()
            };
            &sample
        };
        let face = match kind {
            Todo => Face::Todos(label(&d.todo_title, "今日待办"), d.todo_list()),
            Note => Face::Memo {
                title: label(&d.note_title, "随手便签"),
                body: d.note.clone(),
                month: t.wMonth,
                day: t.wDay,
                weekday: t.wDayOfWeek,
            },
            Hotboard => {
                let platform = label(&d.hotboard_platform, "weibo");
                let items = info
                    .filter(|i| i.hotboard_platform == platform)
                    .map(|i| i.hotboard.clone())
                    .unwrap_or_default();
                Face::HotList(platform, items)
            }
            Github => {
                let username = label(&d.github_user, "torvalds");
                let data = info
                    .filter(|i| i.github.username == username)
                    .map(|i| i.github.clone())
                    .unwrap_or_else(|| GithubData {
                        username,
                        ..Default::default()
                    });
                Face::Github(data)
            }
            Moment => {
                let entry = d.current_moment();
                Face::Moment {
                    index: d.moment_index.min(d.moment_history.len()),
                    total: d.moment_history.len() + 1,
                    image: d.moment_image_index,
                    age: age(entry.timestamp, info.map_or(0, |i| i.unix_now)),
                    entry,
                }
            }
            Snippet => Face::Snippets(label(&d.snippet_title, "常用短语"), d.snippet_list()),
            Devtools => {
                let ms = info.map_or(0, |i| i.unix_ms);
                let now = if ms > 0 {
                    ms
                } else {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64
                };
                Face::Devtools(label(&d.devtools_title, "开发小工具"), now)
            }
            Translate => {
                let submitted = info
                    .filter(|i| i.translation_matches(&d.translate_source, &d.translate_direction));
                let error = submitted.is_some_and(|i| !i.translate_error.is_empty());
                let result = if let Some(i) = submitted {
                    i.translate_result.as_str()
                } else if info.is_some_and(|i| {
                    i.details.translate_source != d.translate_source
                        || i.details.translate_direction != d.translate_direction
                }) {
                    ""
                } else {
                    &d.translate_result
                };
                Face::Translate {
                    source: d.translate_source.clone(),
                    result: result.to_owned(),
                    direction: label(&d.translate_direction, "auto"),
                    error,
                    loading: submitted.is_some_and(|i| i.translating),
                }
            }
            _ => unreachable!("non-Station widget"),
        };
        let copied = info
            .and_then(|i| i.toast)
            .map(|(item, _)| item)
            .filter(|item| {
                matches!(
                    (kind, item),
                    (Note, CopyItem::Note)
                        | (Translate, CopyItem::Translation)
                        | (Snippet, CopyItem::Snippet(_))
                        | (
                            Devtools,
                            CopyItem::Seconds
                                | CopyItem::Milliseconds
                                | CopyItem::Password
                                | CopyItem::Uuid
                        )
                )
            });
        Self {
            face,
            copied,
            scroll: 0,
        }
    }

    pub fn draw(
        &self,
        canvas: &Drawing,
        shape: Option<Shape>,
        radius: f32,
        bounds: [f32; 4],
        font: Option<&str>,
        hover: Hover,
    ) -> Result<()> {
        let mut f = Frame::new(shape, bounds);
        f.canvas = Some(canvas);
        f.radius = radius;
        f.font = font;
        f.hover = hover;
        self.layout(&mut f)
    }

    pub fn action(&self, shape: Option<Shape>, bounds: [f32; 4], point: [f32; 2]) -> Action {
        let mut f = Frame::new(shape, bounds);
        f.cursor = Some(point);
        let _ = self.layout(&mut f);
        f.hit
    }

    pub fn same_list(&self, other: &Self) -> bool {
        self.face == other.face
    }

    pub fn scroll_limit(&self, shape: Option<Shape>, font: Option<&str>) -> Option<usize> {
        match &self.face {
            Face::Todos(_, list) if shape != Some(Shape::Wide) => {
                Some(list.len().saturating_sub(view::todo_rows(shape)))
            }
            Face::Memo { body, .. } => {
                let wide = shape == Some(Shape::Banner);
                let (width, height, size) = if wide {
                    (302., 76., 12.)
                } else {
                    (130., 76., 11.5)
                };
                frame::line_count(body, width, size, font)
                    .map(|n| n.saturating_sub((height / frame::LINE_HEIGHT) as usize))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(kind: Widget) -> Card {
        Card::read(kind, SYSTEMTIME::default(), None, None)
    }

    #[test]
    fn compact_todo_uses_the_first_unchecked_item() {
        let card = face(Widget::Todo);
        let bounds = [8., 2., 324., 146.];
        assert_eq!(
            card.action(Some(Shape::Wide), bounds, [64., 80.]),
            Action::Todo(2)
        );
        assert_eq!(
            card.action(Some(Shape::Wide), bounds, [300., 80.]),
            Action::Edit
        );
    }

    #[test]
    fn scrolled_todo_targets_and_empty_editor() {
        let mut d = Details {
            todos: Details::default_todos(),
            ..Default::default()
        };
        d.todos.push(TodoItem {
            text: "extra".into(),
            done: false,
        });
        let mut card = Card::read(Widget::Todo, SYSTEMTIME::default(), None, Some(&d));
        let square = Some(Shape::Square);
        assert_eq!(card.scroll_limit(square, None), Some(1));
        card.scroll = 1;
        let bounds = [0., 0., 158., 158.];
        assert_eq!(card.action(square, bounds, [52., 112.]), Action::Todo(4));
        assert_eq!(
            card.action(square, bounds, [140., 112.]),
            Action::RemoveTodo(4)
        );
        assert_eq!(card.action(square, bounds, [136., 21.]), Action::Edit);
        d.todos.clear();
        let empty = Card::read(Widget::Todo, SYSTEMTIME::default(), None, Some(&d));
        assert_eq!(empty.action(square, bounds, [52., 112.]), Action::Edit);
    }

    #[test]
    fn copy_targets_and_shortcuts_follow_the_selected_size() {
        let square = Some(Shape::Square);
        let bounds = [0., 0., 158., 158.];
        let card = face(Widget::Devtools);
        for (i, item) in [
            CopyItem::Seconds,
            CopyItem::Milliseconds,
            CopyItem::Uuid,
            CopyItem::Password,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                card.action(square, bounds, [70., 49. + 27.5 * i as f32]),
                Action::Copy(item)
            );
        }
        assert_eq!(
            card.action(Some(Shape::Wide), [0., 0., 158., 72.], [70., 54.]),
            Action::Copy(CopyItem::Password)
        );
        let snippets = face(Widget::Snippet);
        assert_eq!(
            snippets.action(square, bounds, [85., 132.]),
            Action::Copy(CopyItem::Snippet(3))
        );
        let memo = face(Widget::Note);
        assert_eq!(
            memo.action(square, bounds, [120., 137.]),
            Action::Copy(CopyItem::Note)
        );
        assert_eq!(memo.action(square, bounds, [120., 87.]), Action::Edit);
    }

    #[test]
    fn hot_list_and_translation_controls_work_in_the_banner() {
        let shape = Some(Shape::Banner);
        let bounds = [0., 0., 330., 158.];
        let tabs = face(Widget::Hotboard);
        assert_eq!(
            tabs.action(shape, bounds, [67., 20.]),
            Action::Platform("bilibili")
        );
        assert_eq!(tabs.action(shape, bounds, [235., 20.]), Action::Refresh);
        let d = Details {
            translate_source: "hello".into(),
            translate_result: "你好".into(),
            ..Default::default()
        };
        let tr = Card::read(Widget::Translate, SYSTEMTIME::default(), None, Some(&d));
        assert_eq!(
            tr.action(shape, bounds, [260., 22.]),
            Action::Direction("en2zh")
        );
        assert_eq!(tr.action(shape, bounds, [60., 88.]), Action::Edit);
        assert_eq!(
            tr.action(shape, bounds, [260., 88.]),
            Action::Copy(CopyItem::Translation)
        );
    }
}
