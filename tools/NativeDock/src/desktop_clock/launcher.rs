use super::layout::{APPS, Layout, Shape, Widget};
use crate::{
    appearance::{App, Settings},
    shell,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::Path,
};

const FILE: &str = "desktop-launchers.json";
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shortcut {
    pub app: App,
    pub icon: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub items: Vec<Shortcut>,
    pub folder: bool,
}

// Desktop drawing and hit testing share the same icon geometry.
// Every icon in a desktop folder is directly clickable (no second-level popup).
#[derive(Debug, Clone, Copy)]
pub struct IconSlot {
    pub area: [f32; 4],
    pub cell: [f32; 4],
    pub label: Option<[f32; 4]>,
    pub direct: bool,
}
pub const MAX_FOLDER_ITEMS: usize = 9;
// Outer margin (both sides combined) as a fraction of one cell pitch,
// matching the 3x3 grid where 3 * pitch = 0.88 * side and margin = 0.12 * side.
const FOLDER_MARGIN_PITCH: f32 = 0.12 / (0.88 / 3.);

fn folder_grid_dims(w: f32, h: f32, count: usize) -> (usize, usize) {
    if w > h * 1.65 || (count <= 3 && w > h * 1.25) {
        (count.clamp(1, 3), 1)
    } else if h > w * 1.65 || (count <= 3 && h > w * 1.25) {
        (1, count.clamp(1, 3))
    } else if count <= 4 {
        (2, 2)
    } else if count <= 6 {
        (3, 2)
    } else {
        (3, 3)
    }
}

pub fn folder_body(rect: [f32; 4], _count: usize) -> [f32; 4] {
    // Fill the full standard grid cell so every 2..9-app folder aligns flush
    // with all other 2x1 / 1x2 / 2x2 widgets on every row and column.
    rect
}

/// Visible tile within a launcher slot, excluding the caption and its gutters.
/// Keep the same top alignment and pixel rounding for drawing and collisions.
pub fn launcher_body(
    rect: [f32; 4],
    _shape: Option<Shape>,
    folder: Option<usize>,
) -> [f32; 4] {
    if let Some(count) = folder {
        return folder_body(rect, count);
    }
    rect
}

fn folder_slot(
    [l, t, r, b]: [f32; 4],
    cells: usize,
    i: usize,
    icon_side: f32,
) -> IconSlot {
    let w = r - l;
    let h = b - t;
    let (cols, rows) = folder_grid_dims(w, h, cells);
    // Keep icon pitch identical across 2..9-app folders (matching the 3x3 grid),
    // while centering the icon group cleanly inside the standard grid card.
    let base = w.max(h);
    let pitch = (base / (3. + FOLDER_MARGIN_PITCH))
        .min(w / (cols as f32 + FOLDER_MARGIN_PITCH))
        .min(h / (rows as f32 + FOLDER_MARGIN_PITCH));
    let row = i / cols;
    let col = i % cols;
    let cx = l + w * 0.5 + (col as f32 - (cols as f32 - 1.) * 0.5) * pitch;
    let cy = t + h * 0.5 + (row as f32 - (rows as f32 - 1.) * 0.5) * pitch;
    let half = pitch * 0.5;
    let cell = [cx - half, cy - half, cx + half, cy + half];
    let tray = pitch * 0.84;
    let d = (tray * 0.74).min(icon_side);
    IconSlot {
        area: [cx - d * 0.5, cy - d * 0.5, cx + d * 0.5, cy + d * 0.5],
        cell,
        label: None,
        direct: true,
    }
}
pub fn icon_slots(
    [l, t, r, b]: [f32; 4],
    count: usize,
    folder: bool,
    icon_ratio: f32,
) -> Vec<IconSlot> {
    let w = r - l;
    let h = b - t;
    let side = w.min(h);
    let icon_side = side * icon_ratio;
    let square = |cx: f32, cy: f32, d: f32| [cx - d / 2., cy - d / 2., cx + d / 2., cy + d / 2.];
    if !folder {
        let area = square(l + w / 2., t + h / 2., icon_side);
        return vec![IconSlot {
            area,
            cell: [l, t, r, b],
            label: None,
            direct: true,
        }];
    }
    let line = w > h * 1.65 || h > w * 1.65;
    let capacity = if line { 3 } else { MAX_FOLDER_ITEMS };
    let cells = count.min(capacity);
    (0..cells)
        .map(|i| folder_slot([l, t, r, b], cells, i, icon_side))
        .collect()
}

impl Entry {
    pub fn id(&self) -> u64 {
        let mut h = DefaultHasher::new();
        serde_json::to_vec(self).unwrap().hash(&mut h);
        (h.finish() & ((1 << 53) - 1)).max(1)
    }
}

#[derive(Default)]
pub struct Library {
    entries: HashMap<u64, Entry>,
    icons: HashMap<u64, Vec<Option<shell::Icon>>>,
    loaded: bool,
}
impl Library {
    #[cfg(test)]
    pub(super) fn test_folder(&mut self, count: usize) -> u64 {
        let entry = Entry {
            name: String::from("Folder"),
            items: (0..count).map(|i| Shortcut {
                app: App::new(&i.to_string(), "App", "test"),
                icon: String::new(),
            }).collect(),
            folder: true,
        };
        let id = entry.id();
        self.entries.insert(id, entry);
        id
    }
    pub fn load(&mut self, root: &Path, layout: &Layout) {
        if !self.loaded {
            self.entries = std::fs::read(root.join(FILE))
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            self.loaded = true;
        }
        for k in APPS {
            let id = layout.arrangement.app_id(k);
            if let Some(entry) = self.entries.get(&id) {
                self.icons.entry(id).or_insert_with(|| {
                    entry
                        .items
                        .iter()
                        .take(12)
                        .map(|item| {
                            shell::launcher_icon(
                                &item.icon,
                                &item.app.launch_item,
                                item.app.image_path.as_deref(),
                            )
                        })
                        .collect()
                });
            }
        }
    }
    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.get(&id)
    }
    pub fn icon(&self, id: u64, index: usize) -> Option<&shell::Icon> {
        self.icons.get(&id)?.get(index)?.as_ref()
    }
    // Keep executable paths local. Layouts only refer to entries by an opaque key.
    pub fn save(
        &mut self,
        settings: &mut Settings,
        layout: Layout,
        added: Vec<Entry>,
    ) -> io::Result<()> {
        let old = Layout::current(&settings.preferences);
        self.load(&settings.root, &old);
        let mut entries = self.entries.clone();
        entries.retain(|&id, _| {
            APPS.iter()
                .any(|&k| [old.arrangement.app_id(k), layout.arrangement.app_id(k)].contains(&id))
        });
        for entry in added {
            entries.insert(entry.id(), entry);
        }
        settings.save_json(FILE, &entries)?;
        settings.set_preferences(&layout.fields(&settings.preferences))?;
        self.icons.retain(|id, _| entries.contains_key(id));
        self.entries = entries;
        self.load(&settings.root, &layout);
        Ok(())
    }
}

pub fn add(layout: &mut Layout, entries: &[Entry], replace: Option<Widget>) -> Option<Widget> {
    let mut available: Vec<_> = APPS
        .into_iter()
        .filter(|&k| !layout.get(k).enabled)
        .collect();
    if let Some(k) = replace {
        available.insert(0, k);
    }
    if entries.len() > available.len() || entries.is_empty() {
        return None;
    }
    for (&kind, entry) in available.iter().zip(entries) {
        let is_replace = replace == Some(kind);
        layout.arrangement.assign(kind, entry.id());
        layout.set_launcher_size(kind, Some(entry));
        let shape = if !entry.folder {
            Shape::Small
        } else if entry.items.len() >= 4 {
            Shape::Square
        } else {
            Shape::Wide
        };
        layout
            .arrangement
            .apply_app_default_shape(kind, shape, is_replace);
    }
    available.first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_body_follows_the_visible_folder_at_desktop_scale() {
        let wide = [0., 0., 249., 117.];
        assert_eq!(launcher_body(wide, Some(Shape::Wide), Some(2)), wide);
        assert_eq!(launcher_body(wide, Some(Shape::Wide), Some(3)), wide);
        let tall = [10., 20., 127., 269.];
        assert_eq!(launcher_body(tall, Some(Shape::Tall), Some(2)), tall);
        assert_eq!(launcher_body(tall, Some(Shape::Tall), Some(3)), tall);
    }

    #[test]
    fn standalone_app_fills_its_grid_cell() {
        let slot = [0., 0., 117., 117.];
        assert_eq!(launcher_body(slot, Some(Shape::Small), None), slot);
        assert_eq!(launcher_body(slot, Some(Shape::Square), None), slot);
        assert_eq!(launcher_body(slot, None, None), slot);
        let offset = [10., 20., 127., 136.];
        assert_eq!(launcher_body(offset, Some(Shape::Small), None), offset);
    }

    #[test]
    fn partial_rows_start_at_the_first_slot() {
        for (w, h, n) in [(144., 144., 8), (144., 144., 3)] {
            let area = [0., 0., w, h];
            let partial = icon_slots(area, n, true, 1.);
            let full = icon_slots(area, n + 1, true, 1.);
            for (i, slot) in partial.iter().enumerate() {
                assert_eq!(slot.area, full[i].area);
            }
        }
    }
    #[test]
    fn folder_icons_are_square_separate_and_all_directly_clickable() {
        for (w, h) in [(158., 72.), (72., 158.), (158., 158.)] {
            for n in 1..=MAX_FOLDER_ITEMS {
                let slots = icon_slots([5., 7., 5. + w, 7. + h], n, true, 1.);
                let limit = if w != h { 3 } else { MAX_FOLDER_ITEMS };
                let expected = n.min(limit);
                assert_eq!(slots.len(), expected);
                assert!(slots.iter().all(|s| s.direct));
                for (i, slot) in slots.iter().enumerate() {
                    let [l, t, r, b] = slot.area;
                    assert!(((r - l) - (b - t)).abs() < 0.001);
                    assert!(l >= 5. && t >= 7. && r <= 5. + w && b <= 7. + h);
                    for prior in &slots[..i] {
                        let [x, y, u, v] = prior.area;
                        assert!(r <= x || l >= u || b <= y || t >= v);
                    }
                }
            }
        }
    }
}
