use super::{Deserialize, Details, Serialize, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MomentEntry {
    pub author: String,
    pub text: String,
    pub location: String,
    /// One local path per line. A single path from previous versions still works.
    pub image: String,
    pub liked: bool,
    pub timestamp: u64,
}

impl Details {
    // The latest post remains in the original fields for existing backup files.
    // Older posts are stored newest first, with the first at moment_index 1.
    fn latest_moment(&self) -> MomentEntry {
        MomentEntry {
            author: self.moment_author.clone(),
            text: self.moment_text.clone(),
            location: self.moment_location.clone(),
            image: self.moment_image.clone(),
            liked: self.moment_liked,
            timestamp: self.moment_timestamp,
        }
    }

    pub fn current_moment(&self) -> MomentEntry {
        self.moment_index
            .checked_sub(1)
            .and_then(|i| self.moment_history.get(i))
            .cloned()
            .unwrap_or_else(|| self.latest_moment())
    }

    pub fn new_moment(&mut self) {
        if !self.moment_text.trim().is_empty() || !self.moment_image.trim().is_empty() {
            self.moment_history.insert(0, self.latest_moment());
        }
        self.moment_index = 0;
        self.edit_moment(MomentEntry {
            author: self.moment_author.clone(),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            ..Default::default()
        });
    }

    pub fn edit_moment(&mut self, entry: MomentEntry) {
        self.moment_image_index = 0;
        if let Some(i) = self.moment_index.checked_sub(1)
            && let Some(past) = self.moment_history.get_mut(i)
        {
            *past = entry;
            return;
        }
        self.moment_index = 0;
        self.moment_author = entry.author;
        self.moment_text = entry.text;
        self.moment_location = entry.location;
        self.moment_image = entry.image;
        self.moment_liked = entry.liked;
        self.moment_timestamp = entry.timestamp;
    }

    pub fn next_moment(&mut self, backwards: bool) {
        let count = self.moment_history.len() + 1;
        let current = self.moment_index % count;
        self.moment_index = (current + if backwards { count - 1 } else { 1 }) % count;
        self.moment_image_index = 0;
    }

    pub fn toggle_moment_like(&mut self) {
        let liked = self
            .moment_index
            .checked_sub(1)
            .and_then(|i| self.moment_history.get_mut(i))
            .map(|m| &mut m.liked)
            .unwrap_or(&mut self.moment_liked);
        *liked = !*liked;
    }

    pub fn delete_moment(&mut self) {
        self.moment_image_index = 0;
        if self.moment_index == 0 {
            let next = if self.moment_history.is_empty() {
                MomentEntry::default()
            } else {
                self.moment_history.remove(0)
            };
            self.edit_moment(next);
        } else if self.moment_index <= self.moment_history.len() {
            self.moment_history.remove(self.moment_index - 1);
            self.moment_index = self.moment_index.min(self.moment_history.len());
        } else {
            self.moment_index = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_post_survives_publishing_editing_liking_and_deleting() {
        let mut d: Details =
            serde_json::from_str(r#"{"moment_text":"before","moment_image":"a.png"}"#).unwrap();
        d.new_moment();
        assert_eq!(d.moment_history.len(), 1);
        assert!(d.moment_image.is_empty());
        d.moment_text = "now".into();
        d.moment_image_index = 2;
        d.next_moment(true);
        assert_eq!(d.moment_image_index, 0);
        let mut entry = d.current_moment();
        assert_eq!(entry.text, "before");
        entry.text = "edited".into();
        d.edit_moment(entry);
        d.toggle_moment_like();
        d.next_moment(false);
        assert_eq!(d.current_moment().text, "now");
        assert!(!d.current_moment().liked);
        d.delete_moment();
        assert_eq!(d.moment_text, "edited");
        assert_eq!(d.moment_image, "a.png");
        assert!(d.moment_liked);
        d.delete_moment();
        assert_eq!(d.current_moment(), MomentEntry::default());
    }
}
