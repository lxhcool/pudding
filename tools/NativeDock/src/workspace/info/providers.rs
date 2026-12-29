use super::{GithubData, HotItem, Value, request};

fn source(platform: &str) -> (&'static str, &'static str) {
    match platform {
        "bilibili" => ("bilihot", "https://www.bilibili.com"),
        "zhihu" => ("zhihu", "https://www.zhihu.com/hot"),
        _ => ("weibo", "https://s.weibo.com"),
    }
}

pub(super) fn fetch_hotboard(platform: &str) -> Vec<HotItem> {
    let (kind, default_url) = source(platform);
    request(&format!("https://api.98dou.cn/api/hotlist?type={kind}"))
        .map(|v| hot_items(&v, default_url))
        .unwrap_or_default()
}

// A feed entry can open in the default browser, never via a local/custom scheme.
fn web_link(url: &&str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    matches!(scheme, "https" | "http")
        && !rest.starts_with(['/', '\\', '?', '#'])
        && !rest.is_empty()
        && !rest
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '"')
}

fn hot_items(v: &Value, default_url: &str) -> Vec<HotItem> {
    let list = v["data"].as_array().or_else(|| v["list"].as_array());
    list.into_iter()
        .flatten()
        .filter_map(|row| {
            let title = row["title"]
                .as_str()
                .or_else(|| row["name"].as_str())?
                .trim();
            if title.is_empty() {
                return None;
            }
            let hot = match &row["hot"] {
                Value::String(s) => s.chars().take(24).collect(),
                Value::Number(n) => n.to_string(),
                _ => String::new(),
            };
            let url = ["url", "mobilUrl", "mobileUrl"]
                .into_iter()
                .filter_map(|key| row[key].as_str())
                .find(web_link)
                .unwrap_or(default_url);
            Some(HotItem {
                title: title.chars().take(180).collect(),
                hot,
                url: url.to_owned(),
            })
        })
        .take(7)
        .collect()
}

pub(super) fn fetch_github(user: &str) -> Option<GithubData> {
    if user.is_empty()
        || user.len() > 39
        || !user
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    let data = request(&format!(
        "https://github-contributions-api.jogruber.de/v4/{user}?y=last"
    ))?;
    contributions(user, &data)
}

fn contributions(user: &str, v: &Value) -> Option<GithubData> {
    let days = v["contributions"].as_array()?;
    if days.is_empty() {
        return None;
    }
    let year = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }.wYear;
    let total = v["total"][year.to_string()]
        .as_u64()
        .or_else(|| v["total"]["lastYear"].as_u64())
        .unwrap_or_else(|| {
            days.iter()
                .filter_map(|d| d["count"].as_u64())
                .fold(0, u64::saturating_add)
        });
    let start = days.len().saturating_sub(20 * 7);
    Some(GithubData {
        username: user.to_owned(),
        total: total.min(u32::MAX as u64) as u32,
        levels: days[start..]
            .iter()
            .map(|d| d["level"].as_u64().unwrap_or(0).min(4) as u8)
            .collect(),
    })
}

pub(super) fn percent_encode(s: &str) -> String {
    s.bytes().map(|b| format!("%{b:02X}")).collect()
}

fn language_pair(text: &str, direction: &str) -> &'static str {
    match direction {
        "en2zh" => "en|zh-CN",
        "zh2en" => "zh-CN|en",
        _ if text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) => "zh-CN|en",
        _ => "en|zh-CN",
    }
}

pub(super) fn fetch_translate(text: &str, direction: &str) -> Option<String> {
    let url = format!(
        "https://api.mymemory.translated.net/get?q={}&langpair={}",
        percent_encode(text),
        percent_encode(language_pair(text, direction))
    );
    let v = request(&url)?;
    if v["responseStatus"]
        .as_u64()
        .is_some_and(|status| status != 200)
    {
        return None;
    }
    v["responseData"]["translatedText"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn quote_text(data: &Value) -> Option<(String, String)> {
    let text = data["hitokoto"]
        .as_str()?
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '“' | '”' | '"' | '\''));
    if text.is_empty() {
        return None;
    }
    let source = ["from_who", "from"]
        .into_iter()
        .filter_map(|key| data[key].as_str().map(str::trim).filter(|s| !s.is_empty()))
        .collect::<Vec<_>>()
        .join(" · ");
    Some((
        text.chars().take(360).collect(),
        source.chars().take(120).collect(),
    ))
}

pub(super) fn fetch_quote(previous: &str) -> (String, String) {
    if let Some(quote) = request("https://v1.hitokoto.cn/?encode=json")
        .as_ref()
        .and_then(quote_text)
    {
        return quote;
    }
    let offline = [
        ("落霞与孤鹜齐飞，秋水共长天一色。", "王勃 · 滕王阁序"),
        ("行到水穷处，坐看云起时。", "王维 · 终南别业"),
        ("追风赶月莫停留，平芜尽处是春山。", "赠番阳少帅"),
        ("Stay hungry, stay foolish.", "Whole Earth Catalog"),
    ];
    let index = offline
        .iter()
        .position(|&(text, _)| text == previous)
        .map_or(0, |i| (i + 1) % offline.len());
    let (text, source) = offline[index];
    (text.into(), source.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hot_list_uses_the_platform_api_and_only_web_destinations() {
        let (kind, home) = source("bilibili");
        assert_eq!(kind, "bilihot");
        let rows = hot_items(
            &json!({"data":[
                {"title":"a", "url":"file:///C:/secret"},
                {"name":" b ", "url":"", "mobilUrl":"https://example.com", "hot":101},
                {"title":"   "},
            ]}),
            home,
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].url, home);
        assert_eq!(rows[1].title, "b");
        assert_eq!(rows[1].hot, "101");
        assert_eq!(rows[1].url, "https://example.com");
        assert!(hot_items(&Value::Null, home).is_empty());
    }

    #[test]
    fn github_uses_twenty_weeks_and_real_total() {
        let days: Vec<_> = (0..145).map(|i| json!({"count":1,"level":i%6})).collect();
        let data = contributions("torvalds", &json!({"contributions": days})).unwrap();
        assert_eq!(data.username, "torvalds");
        assert_eq!(data.total, 145);
        assert_eq!(data.levels.len(), 140);
        assert_eq!(data.levels[..3], [4, 0, 1]);
    }

    #[test]
    fn detects_or_overrides_translation_direction() {
        assert_eq!(language_pair("hello", "auto"), "en|zh-CN");
        assert_eq!(language_pair("你好", "auto"), "zh-CN|en");
        assert_eq!(language_pair("你好", "en2zh"), "en|zh-CN");
        assert_eq!(language_pair("hello", "zh2en"), "zh-CN|en");
        assert_eq!(percent_encode("今 &"), "%E4%BB%8A%20%26");
    }

    #[test]
    fn quote_has_one_pair_of_quotes_in_the_card_and_none_on_the_clipboard() {
        let q =
            quote_text(&json!({"hitokoto":" “一句话” ", "from_who":"某人","from":"诗集"})).unwrap();
        assert_eq!(q, ("一句话".to_owned(), "某人 · 诗集".to_owned()));
        assert_eq!(quote_text(&json!({"hitokoto":" "})), None);
    }
}
