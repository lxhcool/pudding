use super::{
    GithubData, Info, Widget,
    providers::{fetch_github, fetch_hotboard, fetch_quote, fetch_translate},
    spawn,
    weather::weather,
};
use std::{
    path::Path,
    time::{Duration, Instant},
};

impl Info {
    /// Explicit requests from the desktop or gallery also work for a disabled card.
    pub fn refresh(&mut self, widget: Widget) {
        let now = Instant::now();
        match widget {
            Widget::Weather => {
                self.due = None;
                self.poll_weather(now, true);
            }
            Widget::Quote => {
                self.quote_due = None;
                self.poll_quote(now, true);
            }
            Widget::Hotboard => {
                self.hotboard_due = None;
                self.poll_hotboard(now, true);
            }
            Widget::Github => {
                self.github_due = None;
                self.poll_github(now, true);
            }
            Widget::Translate => {
                let text = self.details.translate_source.clone();
                let direction = self.details.translate_direction.clone();
                self.translate(&text, &direction);
            }
            _ => {}
        }
    }

    pub(super) fn poll_weather(&mut self, now: Instant, active: bool) {
        if self.details.city != self.city
            || self.details.coordinates != self.coordinates
            || self.details.weather_auto != self.weather_auto
        {
            self.coordinates = self.details.coordinates;
            self.city.clone_from(&self.details.city);
            self.weather_auto = self.details.weather_auto;
            self.outlook = Default::default();
            self.weather.clear();
            self.forecast = None;
            self.due = None;
        }
        let place = if self.weather_auto {
            "自动定位"
        } else {
            self.city.trim()
        };
        if place.is_empty() {
            return;
        }
        if active && self.forecast.is_none() && self.due.is_none_or(|t| t <= now) {
            if self.outlook.days.is_empty() {
                self.weather = format!("{place}   正在读取天气");
            }
            let city = place.to_owned();
            let coordinates = self.coordinates;
            let auto = self.weather_auto;
            self.forecast = Some(spawn(move || weather(&city, coordinates, auto)));
        }
        if let Some(result) = self.forecast.as_ref().and_then(|r| r.try_recv().ok()) {
            self.forecast = None;
            if let Some((current, forecast)) = result {
                self.weather = current;
                self.outlook = std::sync::Arc::new(forecast);
                self.due = Some(now + Duration::from_secs(1800));
            } else {
                self.weather = format!("{place}   天气暂不可用");
                self.outlook = Default::default();
                self.due = Some(now + Duration::from_secs(120));
            }
        }
    }

    pub(super) fn poll_quote(&mut self, now: Instant, active: bool) {
        if active && self.quote_job.is_none() && self.quote_due.is_none_or(|t| t <= now) {
            let previous = self.quote.clone();
            self.quote_job = Some(spawn(move || fetch_quote(&previous)));
        }
        if let Some((text, source)) = self.quote_job.as_ref().and_then(|r| r.try_recv().ok()) {
            self.quote = text;
            self.quote_source = source;
            self.quote_job = None;
            self.quote_due = Some(now + Duration::from_secs(86400));
        }
    }

    pub(super) fn poll_hotboard(&mut self, now: Instant, active: bool) {
        let platform = match self.details.hotboard_platform.as_str() {
            "bilibili" => "bilibili",
            "zhihu" => "zhihu",
            _ => "weibo",
        };
        if self.hotboard_platform != platform {
            self.hotboard_platform = platform.into();
            self.hotboard_job = None;
            self.hotboard.clear();
            self.hotboard_due = None;
            if let Some((expires, items)) = self.hotboard_cache.get(platform)
                && *expires > now
            {
                self.hotboard.clone_from(items);
                self.hotboard_due = Some(*expires);
            }
        }
        if active && self.hotboard_due.is_none_or(|t| t <= now) && self.hotboard_job.is_none() {
            self.hotboard_job = Some(spawn(move || fetch_hotboard(platform)));
        }
        if let Some(items) = self.hotboard_job.as_ref().and_then(|r| r.try_recv().ok()) {
            self.hotboard_job = None;
            if items.is_empty() {
                self.hotboard_due = Some(now + Duration::from_secs(120));
            } else {
                let expires = now + Duration::from_secs(900);
                self.hotboard_cache
                    .insert(platform.into(), (expires, items.clone()));
                self.hotboard = items;
                self.hotboard_due = Some(expires);
            }
        }
    }

    pub(super) fn poll_github(&mut self, now: Instant, active: bool) {
        let user = match self.details.github_user.trim() {
            "" => "torvalds",
            s => s,
        };
        if self.github.username != user {
            self.github = GithubData {
                username: user.into(),
                ..Default::default()
            };
            self.github_due = None;
            self.github_job = None;
        }
        if active && self.github_due.is_none_or(|t| t <= now) && self.github_job.is_none() {
            let username = user.to_owned();
            self.github_job = Some(spawn(move || fetch_github(&username)));
        }
        if let Some(res) = self.github_job.as_ref().and_then(|r| r.try_recv().ok()) {
            self.github_job = None;
            if let Some(data) = res {
                self.github = data;
                self.github_due = Some(now + Duration::from_secs(1800));
            } else {
                self.github_due = Some(now + Duration::from_secs(180));
            }
        }
    }

    // Restoring a backup or opening the gallery must not submit saved text.
    pub fn translate(&mut self, text: &str, direction: &str) {
        let text = text.trim();
        if self.translating
            && self.translate_source == text
            && self.translate_direction == direction
        {
            return;
        }
        self.translate_result.clear();
        self.translate_error.clear();
        self.translate_source = text.into();
        self.translate_direction = direction.into();
        self.translating = !text.is_empty();
        self.translate_job = self.translating.then(|| {
            let source = text.to_owned();
            let direction = direction.to_owned();
            spawn(move || fetch_translate(&source, &direction))
        });
    }

    pub fn translation_matches(&self, source: &str, direction: &str) -> bool {
        fn normalized(direction: &str) -> &str {
            if direction.is_empty() {
                "auto"
            } else {
                direction
            }
        }
        source.trim() == self.translate_source
            && normalized(direction) == normalized(&self.translate_direction)
    }

    fn submitted_text_matches(&self) -> bool {
        self.translation_matches(
            &self.details.translate_source,
            &self.details.translate_direction,
        )
    }

    pub fn translated_text(&self) -> &str {
        if self.submitted_text_matches() && !self.translate_result.is_empty() {
            &self.translate_result
        } else {
            &self.details.translate_result
        }
    }

    pub(super) fn poll_translation(&mut self, root: &Path) {
        let Some(result) = self.translate_job.as_ref().and_then(|r| r.try_recv().ok()) else {
            return;
        };
        self.translate_job = None;
        self.translating = false;
        if let Some(result) = result {
            self.translate_result = result;
            self.sync_details(root);
            if self.submitted_text_matches() {
                self.details
                    .translate_result
                    .clone_from(&self.translate_result);
                let _ = self.details.try_save(root);
            }
        } else {
            self.translate_error = "暂时无法翻译，请重试".into();
        }
    }
}
