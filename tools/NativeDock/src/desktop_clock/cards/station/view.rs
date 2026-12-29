use super::{
    Action, Card, CopyItem, Face, Frame, GithubData, HotItem, Hover, MomentEntry, Result, Shape,
    SnippetItem, TodoItem,
    frame::{CENTER, LEFT, RIGHT, icon},
};
use crate::desktop_clock::cards::Ink;

const WHITE: Ink = [255, 255, 255, 235];
const SOFT: Ink = [242, 245, 252, 220];
const QUIET: Ink = [204, 211, 225, 162];
const LINE: Ink = [255, 255, 255, 14];
const GREEN: Ink = [52, 211, 153, 255];
const SKY: Ink = [56, 189, 248, 255];
const AMBER: Ink = [251, 191, 36, 255];
const INDIGO: Ink = [129, 140, 248, 255];
const ROSE: Ink = [251, 113, 133, 255];

pub(super) fn todo_rows(shape: Option<Shape>) -> usize {
    match shape {
        Some(Shape::Banner) => 5,
        Some(Shape::Wide) => 1,
        _ => 4,
    }
}

impl Card {
    pub(super) fn layout(&self, f: &mut Frame) -> Result<()> {
        let (w, h) = (f.width, f.height);
        if let Some(c) = f.canvas {
            let hover = matches!(f.hover, Hover::Station(_));
            let (top, bot) = if hover {
                ([40, 43, 52, 246], [24, 26, 34, 246])
            } else {
                ([34, 36, 44, 244], [20, 22, 29, 244])
            };
            let area = f.rect([0., 0., w, h]);
            let bg = c.gradient(area[1], area[3], &[(0., top), (1., bot)])?;
            c.fill_gradient(area, f.radius, &bg);
        }
        match &self.face {
            Face::Todos(title, items) => todos(f, title, items, self.scroll),
            Face::Memo {
                title,
                body,
                month,
                day,
                weekday,
            } => {
                let wide = f.shape == Some(Shape::Banner);
                let date = if wide {
                    let name = ["日", "一", "二", "三", "四", "五", "六"][*weekday as usize % 7];
                    format!("{month}月{day}日 周{name}")
                } else {
                    format!("{month:02}.{day:02}")
                };
                let side = if wide { 86. } else { 38. };
                f.icon(icon::NOTE, [14., 10., 30., 30.], 14., AMBER)?;
                f.text(
                    title,
                    [35., 10., w - side - 15., 30.],
                    if wide { 13.5 } else { 13. },
                    WHITE,
                    LEFT,
                    true,
                )?;
                f.text(
                    &date,
                    [w - side - 14., 10., w - 14., 30.],
                    10.5,
                    QUIET,
                    RIGHT,
                    false,
                )?;
                f.line([14., 36., w - 14., 36.], LINE);
                let empty = body.trim().is_empty();
                let text = if empty {
                    "写下重要的备忘与灵感…"
                } else {
                    body
                };
                f.paragraph(
                    text,
                    [14., 43., w - 14., 119.],
                    if wide { 12. } else { 11.5 },
                    if empty { QUIET } else { SOFT },
                    self.scroll,
                )?;
                f.line([14., 124., w - 14., 124.], LINE);
                let count = body.trim().chars().count();
                let stats = if empty {
                    "随手即记".into()
                } else {
                    format!("共 {count} 字")
                };
                f.text(&stats, [14., 127., w - 70., 147.], 10.5, QUIET, LEFT, false)?;
                let copied = self.copied.is_some();
                let action = [w - if wide { 90. } else { 62. }, 125., w - 8., 151.];
                let over = !empty && f.bind(action, Action::Copy(CopyItem::Note));
                let ink = if copied || over { AMBER } else { QUIET };
                let x = w - if wide {
                    76.
                } else if copied {
                    63.
                } else {
                    52.
                };
                f.icon(
                    if copied { icon::CHECK } else { icon::COPY },
                    [x, 127., x + 12., 147.],
                    11.,
                    ink,
                )?;
                f.text(
                    if copied {
                        "已复制"
                    } else if wide {
                        "复制全文"
                    } else {
                        "复制"
                    },
                    [x + 15., 127., w - 13., 147.],
                    10.5,
                    ink,
                    RIGHT,
                    false,
                )
            }
            Face::HotList(platform, items) => hotboard(f, platform, items),
            Face::Github(data) => github(f, data),
            Face::Moment {
                entry,
                index,
                total,
                image,
                age,
            } => moment(f, entry, *index, *total, *image, age),
            Face::Snippets(title, items) => copy_rows(f, title, Some(items), 0, self.copied),
            Face::Devtools(title, ms) => copy_rows(f, title, None, *ms, self.copied),
            Face::Translate {
                source,
                result,
                direction,
                error,
                loading,
            } => translate(
                f,
                source,
                result,
                direction,
                *error,
                *loading,
                self.copied.is_some(),
            ),
        }
    }
}

fn todos(f: &mut Frame, title: &str, items: &[TodoItem], scroll: usize) -> Result<()> {
    let done = items.iter().filter(|item| item.done).count();
    let total = items.len();
    let count = format!("{done}/{total}");
    let ratio = done as f32 / total.max(1) as f32;
    let (left, top, right, bottom) = match f.shape {
        Some(Shape::Wide) => {
            f.text(&count, [116., 10., 146., 62.], 10.5, GREEN, RIGHT, true)?;
            if let Some((index, item)) = items
                .iter()
                .enumerate()
                .find(|(_, item)| !item.done)
                .or_else(|| items.first().map(|item| (0, item)))
            {
                todo(f, item, index, [13., 8., 113., 64.], false)?;
            } else {
                f.text(
                    "全部待办已达成",
                    [12., 8., 113., 64.],
                    11.5,
                    GREEN,
                    LEFT,
                    false,
                )?;
            }
            return Ok(());
        }
        Some(Shape::Banner) => {
            f.icon(icon::TASK, [14., 11., 30., 31.], 14., GREEN)?;
            f.text(title, [34., 11., 102., 31.], 12.8, WHITE, LEFT, true)?;
            f.line([110., 14., 110., 144.], LINE);
            f.text(
                &format!("{:.0}%", ratio * 100.),
                [14., 36., 98., 115.],
                24.,
                GREEN,
                CENTER,
                true,
            )?;
            f.tile([14., 117., 98., 144.], 12., [16, 185, 129, 38]);
            f.icon(icon::ADD, [24., 117., 36., 144.], 11., GREEN)?;
            f.text("添加待办", [37., 117., 88., 144.], 11., GREEN, CENTER, true)?;
            (124., 14., 316., 144.)
        }
        _ => {
            f.icon(icon::TASK, [14., 11., 29., 31.], 14., GREEN)?;
            f.text(title, [34., 11., 119., 31.], 13., WHITE, LEFT, true)?;
            f.tile([124., 11., 144., 31.], 10., [255, 255, 255, 20]);
            f.icon(icon::ADD, [124., 11., 144., 31.], 10., WHITE)?;
            f.line([14., 37., 144., 37.], LINE);
            f.line([14., 125., 144., 125.], LINE);
            f.tile([14., 135., 106., 139.], 2., [255, 255, 255, 25]);
            if done > 0 {
                f.tile([14., 135., 14. + 92. * ratio, 139.], 2., GREEN);
            }
            f.text(&count, [109., 128., 144., 146.], 11., GREEN, RIGHT, true)?;
            (14., 39., 144., 123.)
        }
    };
    if items.is_empty() {
        if let Some(c) = f.canvas {
            let x = (left + right) * 0.5;
            let y = (top + bottom) * 0.5;
            let size = (bottom - top) * 0.38;
            if let Ok(bmp) = c.bitmap_from_bytes(include_bytes!(
                "../../../../../../assets/StationTodoEmpty.png"
            )) {
                c.bitmap(&bmp, f.rect([x - size, y - size, x + size, y + size]));
            } else {
                f.text(
                    "添加待办",
                    [left, top, right, bottom],
                    12.,
                    GREEN,
                    CENTER,
                    false,
                )?;
            }
        }
        return Ok(());
    }
    let rows = todo_rows(f.shape);
    let offset = scroll.min(total.saturating_sub(rows));
    let step = (bottom - top) / rows as f32;
    for (row, item) in items.iter().skip(offset).take(rows).enumerate() {
        let y = top + row as f32 * step;
        todo(f, item, row + offset, [left, y, right, y + step], true)?;
    }
    if total > rows {
        let y = top + (bottom - top) * offset as f32 / total as f32;
        f.tile(
            [
                right + 4.,
                y,
                right + 6.,
                y + (bottom - top) * rows as f32 / total as f32,
            ],
            1.,
            QUIET,
        );
    }
    Ok(())
}

fn todo(
    f: &mut Frame,
    item: &TodoItem,
    index: usize,
    [l, t, r, b]: [f32; 4],
    allow_delete: bool,
) -> Result<()> {
    let active = f.bind([l - 4., t, r + 4., b], Action::Todo(index));
    let delete = allow_delete && f.bind([r - 15., t, r + 4., b], Action::RemoveTodo(index));
    let y = (t + b) * 0.5;
    let check = [l, y - 7., l + 14., y + 7.];
    if item.done {
        f.tile(check, 7., [16, 185, 129, 255]);
        f.icon(icon::CHECK, check, 9., [0, 0, 0, 255])?;
    } else {
        f.outline(check, 7., if active { GREEN } else { [255, 255, 255, 77] });
    }
    let right = if allow_delete && (active || delete) {
        f.icon(
            icon::DELETE,
            [r - 14., t, r, b],
            11.,
            if delete { ROSE } else { QUIET },
        )?;
        r - 18.
    } else {
        r
    };
    let area = [l + 22., t, right, b];
    if item.done {
        f.completed(&item.text, area, 12., QUIET)
    } else {
        f.text(&item.text, area, 12., WHITE, LEFT, false)
    }
}

fn hotboard(f: &mut Frame, platform: &str, items: &[HotItem]) -> Result<()> {
    let tabs = [("weibo", "微博"), ("bilibili", "B站"), ("zhihu", "知乎")];
    for (idx, (id, label)) in tabs.into_iter().enumerate() {
        let x = 14. + idx as f32 * 42.;
        let area = [x, 13., x + 38., 34.];
        let over = f.bind(area, Action::Platform(id));
        let selected = id == platform;
        if over || selected {
            f.tile(area, 8., if selected { [255, 255, 255, 36] } else { LINE });
        }
        f.text(
            label,
            area,
            11.,
            if selected { WHITE } else { QUIET },
            CENTER,
            selected,
        )?;
    }
    let over = f.bind([221., 10., 249., 38.], Action::Refresh);
    f.icon(
        icon::REFRESH,
        [221., 10., 249., 38.],
        12.,
        if over { AMBER } else { QUIET },
    )?;
    f.icon(icon::FIRE, [250., 10., 266., 38.], 14., [249, 115, 22, 255])?;
    f.text("实时热榜", [268., 10., 318., 38.], 11., WHITE, RIGHT, true)?;
    f.line([14., 42., 316., 42.], LINE);
    if items.is_empty() {
        let area = [14., 48., 316., f.height - 14.];
        f.bind(area, Action::Refresh);
        return f.text("暂无数据，点击刷新", area, 11.5, QUIET, CENTER, false);
    }
    let rows = items
        .len()
        .min(if f.shape == Some(Shape::Large) { 7 } else { 3 });
    let step = (f.height - 60.) / rows as f32;
    for (i, item) in items.iter().take(rows).enumerate() {
        let t = 46. + i as f32 * step;
        let b = t + step;
        let row = [14., t, 316., b];
        if f.bind(row, Action::OpenItem(i)) {
            f.tile(row, 8., LINE);
        }
        let rank = match i {
            0 => [239, 68, 68, 255],
            1 => [251, 146, 60, 255],
            2 => AMBER,
            _ => QUIET,
        };
        f.text(
            &(i + 1).to_string(),
            [20., t, 36., b],
            11.5,
            rank,
            CENTER,
            true,
        )?;
        let right = if item.hot.is_empty() { 310. } else { 235. };
        f.text(&item.title, [44., t, right, b], 12., SOFT, LEFT, false)?;
        f.text(
            &item.hot,
            [240., t, 310., b],
            10.5,
            if i < 3 { ROSE } else { QUIET },
            RIGHT,
            false,
        )?;
    }
    Ok(())
}

fn github(f: &mut Frame, data: &GithubData) -> Result<()> {
    let palette = [
        LINE,
        [14, 68, 41, 255],
        [0, 109, 50, 255],
        [38, 166, 65, 255],
        [57, 211, 83, 255],
    ];
    f.bind([0., 0., f.width, f.height], Action::OpenGithub);
    let compact = f.shape == Some(Shape::Wide);
    let account = format!("@{}", data.username);
    let missing = data.levels.is_empty();
    let total = if missing {
        "—".into()
    } else {
        data.total.to_string()
    };
    let icon = if compact {
        [12., 20., 44., 52.]
    } else {
        [14., 12., 36., 34.]
    };
    f.tile(icon, 8., [255, 255, 255, 20]);
    f.outline(icon, 8., [255, 255, 255, 26]);
    f.icon(icon::GITHUB, icon, if compact { 18. } else { 14. }, WHITE)?;
    let gear = if compact {
        [128., 5., 152., 29.]
    } else {
        [162., 12., 184., 34.]
    };
    f.bind(gear, Action::Edit);
    if matches!(f.hover, Hover::Station(_)) {
        f.icon(icon::SETTINGS, gear, 12., QUIET)?;
    }
    if compact {
        f.tile([38., 18., 46., 26.], 4., GREEN);
        f.text(&account, [54., 19., 129., 35.], 12., WHITE, LEFT, true)?;
        f.icon(icon::COMMIT, [54., 36., 66., 52.], 12., GREEN)?;
        let edge = 70. + total.len().min(7) as f32 * 6.7;
        f.text(&total, [70., 36., edge + 1., 52.], 11.5, GREEN, LEFT, true)?;
        return f.text(
            "提交",
            [edge + 4., 36., 146., 52.],
            10.5,
            QUIET,
            LEFT,
            false,
        );
    }
    f.text(&account, [44., 12., 160., 34.], 12.8, WHITE, LEFT, true)?;
    f.text(&total, [184., 12., 237., 34.], 11.5, GREEN, RIGHT, true)?;
    f.text(
        "contributions",
        [243., 12., 316., 34.],
        11.2,
        QUIET,
        RIGHT,
        false,
    )?;
    if missing {
        f.bind([55., 46., 275., 121.], Action::Refresh);
        f.text(
            "暂无贡献数据，点击刷新",
            [55., 46., 275., 121.],
            11.,
            QUIET,
            CENTER,
            false,
        )?;
    } else {
        for (i, level) in data.levels.iter().take(140).enumerate() {
            let x = 61. + (i / 7) as f32 * 10.5;
            let y = 46. + (i % 7) as f32 * 10.5;
            f.tile(
                [x, y, x + 8., y + 8.],
                2.,
                palette[usize::from(*level).min(4)],
            );
        }
    }
    f.text(
        "GitHub 贡献热力图",
        [14., 127., 180., 147.],
        10.5,
        QUIET,
        LEFT,
        false,
    )?;
    f.text("Less", [181., 127., 221., 147.], 10.5, QUIET, RIGHT, false)?;
    for (i, ink) in palette.into_iter().enumerate() {
        let x = 227. + i as f32 * 11.;
        f.tile([x, 133.5, x + 7., 140.5], 1.5, ink);
    }
    f.text("More", [284., 127., 316., 147.], 10.5, QUIET, LEFT, false)
}

fn moment(
    f: &mut Frame,
    entry: &MomentEntry,
    index: usize,
    total: usize,
    image: usize,
    age: &str,
) -> Result<()> {
    let wide = f.shape == Some(Shape::Banner);
    let pictures: Vec<_> = entry
        .image
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .take(9)
        .collect();
    let mut right = f.width - 14.;
    if !pictures.is_empty() {
        let panel = if wide {
            [192., 17., 316., 141.]
        } else {
            [0., 0., 158., 158.]
        };
        let radius = if wide { 12. * f.scale() } else { f.radius };
        if wide {
            right = 178.;
        }
        if pictures.len() > 1 {
            f.bind(
                if wide { panel } else { [0., 35., 158., 120.] },
                Action::NextImage,
            );
        }
        let slide = image % pictures.len();
        if let Some(c) = f.canvas {
            let bounds = f.rect(panel);
            if c.local_artwork(pictures[slide], bounds, radius) {
                if !wide {
                    let brush = c.gradient(
                        bounds[1],
                        bounds[3],
                        &[
                            (0., [0, 0, 0, 115]),
                            (0.35, [0, 0, 0, 0]),
                            (1., [0, 0, 0, 192]),
                        ],
                    )?;
                    c.fill_gradient(bounds, radius, &brush);
                }
            } else if wide {
                f.text("图片暂不可用", panel, 11., QUIET, CENTER, false)?;
            }
        }
        if pictures.len() > 1 {
            let badge = if wide {
                [270., 115., 309., 134.]
            } else {
                [102., 12., 144., 31.]
            };
            f.tile(badge, 9., [0, 0, 0, 160]);
            f.text(
                &format!("{}/{}", slide + 1, pictures.len()),
                badge,
                10.,
                WHITE,
                CENTER,
                false,
            )?;
        }
    }
    let author = entry.author.trim();
    let author = if author.is_empty() {
        "时光旅人"
    } else {
        author
    };
    let avatar = if wide {
        [14., 15., 38., 39.]
    } else {
        [13., 12., 33., 32.]
    };
    f.tile(avatar, 12., [244, 163, 102, 220]);
    f.outline(avatar, 12., [255, 255, 255, 60]);
    f.text(
        &author.chars().take(1).collect::<String>(),
        avatar,
        11.,
        WHITE,
        CENTER,
        true,
    )?;
    if wide {
        f.text(author, [46., 10., right, 27.], 12., WHITE, LEFT, true)?;
        f.text(age, [46., 26., right, 42.], 10., QUIET, LEFT, false)?;
        f.line([14., 121., right, 121.], LINE);
    } else {
        f.text(author, [39., 10., 101., 33.], 11.5, WHITE, LEFT, true)?;
        if pictures.len() < 2 {
            f.text(age, [102., 10., 145., 33.], 10., SOFT, RIGHT, false)?;
        }
    }
    if entry.text.trim().is_empty() && pictures.is_empty() {
        let x = f.width * 0.5;
        f.tile([x - 16., 48., x + 16., 80.], 16., [251, 146, 60, 28]);
        f.icon(
            icon::CAMERA,
            [x - 16., 48., x + 16., 80.],
            18.,
            [251, 146, 60, 255],
        )?;
        f.text(
            "点击记录这一刻",
            [14., 85., right, 107.],
            11.5,
            SOFT,
            CENTER,
            false,
        )?;
    } else {
        let y = if wide {
            53.
        } else if pictures.is_empty() {
            63.
        } else {
            82.
        };
        f.paragraph(&entry.text, [14., y, right, 120.], 12., WHITE, 0)?;
    }
    if total > 1 {
        let count = total.min(6);
        let start = index.saturating_sub(2).min(total - count);
        let mut x = 14.;
        for i in start..start + count {
            let width = if index == i { 10. } else { 5. };
            let over = f.bind([x - 2., 124., x + width + 2., 150.], Action::ShowMoment(i));
            f.tile(
                [x, 134., x + width, 139.],
                2.5,
                if index == i {
                    [251, 146, 60, 255]
                } else if over {
                    WHITE
                } else {
                    QUIET
                },
            );
            x += width + 5.;
        }
        let active = f.bind([right - 58., 123., right - 37., 149.], Action::RemoveMoment);
        if matches!(f.hover, Hover::Station(_)) {
            f.icon(
                icon::DELETE,
                [right - 58., 123., right - 37., 149.],
                11.,
                if active { ROSE } else { QUIET },
            )?;
        }
    } else if !entry.location.trim().is_empty() {
        f.icon(icon::PIN, [14., 124., 27., 149.], 11., SOFT)?;
        f.text(
            &entry.location,
            [29., 124., right - 39., 149.],
            10.,
            SOFT,
            LEFT,
            false,
        )?;
    } else {
        f.text(
            age,
            [14., 124., right - 39., 149.],
            10.5,
            QUIET,
            LEFT,
            false,
        )?;
    }
    let like = [right - 36., 124., right + 2., 149.];
    let over = f.bind(like, Action::Like);
    let color = if over || entry.liked { ROSE } else { SOFT };
    if over {
        f.tile(like, 11., [255, 255, 255, 20]);
    }
    f.icon(
        if entry.liked {
            icon::LIKED
        } else {
            icon::HEART
        },
        [right - 32., 124., right - 18., 149.],
        13.,
        color,
    )?;
    f.text(
        if entry.liked { "1" } else { "0" },
        [right - 15., 124., right - 3., 149.],
        11.5,
        color,
        CENTER,
        entry.liked,
    )
}

fn copy_rows(
    f: &mut Frame,
    title: &str,
    items: Option<&[SnippetItem]>,
    ms: u64,
    copied: Option<CopyItem>,
) -> Result<()> {
    let compact = f.shape == Some(Shape::Wide);
    let (top, step, rows) = if compact {
        (8., 28., 2)
    } else {
        (36., 27.5, 4)
    };
    if !compact {
        let (icon, ink) = if items.is_some() {
            (icon::COPY, SKY)
        } else {
            (icon::FLASH, INDIGO)
        };
        f.icon(icon, [14., 10., 28., 31.], 13., ink)?;
        f.text(title, [34., 10., 145., 31.], 12.5, WHITE, LEFT, true)?;
    }
    if items.is_some_and(|items| items.is_empty()) {
        return f.text(
            "点击添加短语",
            [12., top, 146., f.height - 12.],
            11.5,
            QUIET,
            CENTER,
            false,
        );
    }
    for i in 0..rows {
        let (which, label, value, ink) = if let Some(entries) = items {
            let Some(item) = entries.get(i) else { break };
            (
                CopyItem::Snippet(i),
                item.label.as_str(),
                item.value.clone(),
                QUIET,
            )
        } else {
            match i {
                0 => (
                    CopyItem::Seconds,
                    if compact {
                        "时间戳"
                    } else {
                        "秒级时间戳"
                    },
                    (ms / 1000).to_string(),
                    QUIET,
                ),
                1 if !compact => (
                    CopyItem::Milliseconds,
                    "毫秒时间戳",
                    format!("..{:08}", ms % 100_000_000),
                    QUIET,
                ),
                2 => (CopyItem::Uuid, "UUID v4", "点击生成".into(), INDIGO),
                _ => (
                    CopyItem::Password,
                    if compact {
                        "强密码"
                    } else {
                        "随机强密码"
                    },
                    "点击生成".into(),
                    GREEN,
                ),
            }
        };
        let t = top + i as f32 * step;
        let b = t + step;
        let area = [8., t, 150., b];
        let active = f.bind(area, Action::Copy(which));
        let selected = copied == Some(which);
        if selected || active {
            f.tile(area, 6., if selected { [16, 185, 129, 26] } else { LINE });
        }
        let left = if compact {
            let icon = match which {
                CopyItem::Seconds => icon::CLOCK,
                CopyItem::Password => icon::KEY,
                _ => icon::COPY,
            };
            f.icon(
                icon,
                [13., t, 26., b],
                12.,
                if which == CopyItem::Password {
                    GREEN
                } else {
                    SKY
                },
            )?;
            31.
        } else {
            14.
        };
        let split = if compact { 82. } else { 79. };
        f.text(
            label,
            [left, t, split, b],
            12.,
            if selected { GREEN } else { SOFT },
            LEFT,
            false,
        )?;
        if selected {
            f.icon(icon::CHECK, [95., t, 106., b], 10., GREEN)?;
        }
        f.text(
            if selected { "已复制" } else { &value },
            [split + 2., t, 145., b],
            11.,
            if selected { GREEN } else { ink },
            RIGHT,
            false,
        )?;
    }
    Ok(())
}

fn translate(
    f: &mut Frame,
    source: &str,
    result: &str,
    direction: &str,
    error: bool,
    loading: bool,
    copied: bool,
) -> Result<()> {
    let wide = f.shape == Some(Shape::Banner);
    let (w, h) = (f.width, f.height);
    f.icon(icon::GLOBE, [12., 11., 26., 32.], 14., SKY)?;
    f.text(
        if wide { "快捷翻译" } else { "翻译" },
        [31., 11., if wide { 88. } else { 58. }, 32.],
        12.,
        WHITE,
        LEFT,
        true,
    )?;
    let options = [("auto", "自动"), ("en2zh", "英→中"), ("zh2en", "中→英")];
    let current = options
        .iter()
        .position(|(id, _)| *id == direction)
        .unwrap_or(0);
    let x = if wide { 181. } else { 104. };
    let mut pill = [x, 11., w - 12., 32.];
    if wide {
        f.tile(pill, 8., LINE);
        for (i, (id, label)) in options.into_iter().enumerate() {
            let l = x + 2. + i as f32 * 44.5;
            let area = [l, 13., l + 44., 30.];
            let over = f.bind(area, Action::Direction(id));
            if i == current || over {
                f.tile(area, 6., [14, 165, 233, 76]);
            }
            f.text(
                label,
                area,
                10.,
                if i == current { WHITE } else { SOFT },
                CENTER,
                false,
            )?;
        }
    } else {
        f.bind(pill, Action::Direction(options[(current + 1) % 3].0));
        f.tile(pill, 8., [14, 165, 233, 64]);
        f.text(
            options[current].1,
            pill,
            10.5,
            [186, 230, 253, 255],
            CENTER,
            false,
        )?;
    }
    if !result.is_empty() && !loading && !error {
        pill = if wide {
            [126., 11., 175., 32.]
        } else {
            [81., 11., 101., 32.]
        };
        f.bind(pill, Action::Copy(CopyItem::Translation));
        f.tile(pill, 6., [255, 255, 255, 20]);
        f.icon(
            if copied { icon::CHECK } else { icon::COPY },
            [pill[0], 11., pill[0] + 20., 32.],
            11.,
            if copied { GREEN } else { WHITE },
        )?;
        if wide {
            f.text(
                if copied { "已复制" } else { "复制" },
                [144., 11., 176., 32.],
                10.,
                if copied { GREEN } else { WHITE },
                CENTER,
                false,
            )?;
        }
    }
    if !source.is_empty() {
        pill = if wide {
            [94., 11., 120., 32.]
        } else {
            [59., 11., 79., 32.]
        };
        f.bind(pill, Action::Refresh);
        f.tile(pill, 6., [14, 165, 233, 200]);
        f.text(
            if loading { "…" } else { "译" },
            pill,
            10.5,
            WHITE,
            CENTER,
            false,
        )?;
    }
    let (input, output) = if wide {
        ([12., 40., 160., h - 12.], [170., 40., 318., h - 12.])
    } else {
        ([12., 40., 146., 85.], [12., 91., 146., 146.])
    };
    f.tile(input, 12., [255, 255, 255, 18]);
    f.tile(output, 12., [255, 255, 255, 14]);
    f.outline(output, 12., LINE);
    let inset = |[l, t, r, b]: [f32; 4]| [l + 9., t + 4., r - 9., b - 3.];
    f.paragraph(
        if source.is_empty() {
            "输入单词或短句，按 Enter 翻译…"
        } else {
            source
        },
        inset(input),
        11.5,
        if source.is_empty() { QUIET } else { WHITE },
        0,
    )?;
    let (text, ink) = if loading {
        ("翻译中…", QUIET)
    } else if error {
        f.bind(output, Action::OpenTranslation);
        ("网络受限，点击打开网页翻译", SKY)
    } else if result.is_empty() {
        ("译文将显示在这里", QUIET)
    } else {
        f.bind(output, Action::Copy(CopyItem::Translation));
        (result, WHITE)
    };
    f.paragraph(text, inset(output), 12., ink, 0)
}
