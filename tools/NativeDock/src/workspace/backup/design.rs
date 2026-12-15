//! Share an allow-listed visual preset, never the workspace or its local content.
use super::{Deserialize, HWND, Serialize, Settings, Theme, file, fs, invalid, io, json};
use crate::desktop_clock::layout::Layout;
use std::io::Read;

const PREVIOUS: &str = "before-layout.json";
const FORMAT: &str = "pudding.desktop.v1";

#[derive(Clone, Copy)]
pub struct Design {
    pub layout: Layout,
    style: Theme,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    format: String,
    layout: Layout,
    style: Theme,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Export,
    Import,
    Undo,
    Starter,
    Apply,
}
impl Design {
    pub fn current(s: &Settings) -> Self {
        Self {
            layout: Layout::current(&s.preferences),
            style: Theme::current(s),
        }
    }
    pub fn dock_scale(self) -> f32 {
        self.style.controls.dock_scale as f32
    }
    pub fn theme(self) -> u8 {
        self.style.theme
    }
    fn document(self) -> Document {
        Document {
            format: FORMAT.into(),
            layout: self.layout,
            style: self.style,
        }
    }
    fn read(reader: impl Read) -> io::Result<Self> {
        let mut bytes = Vec::new();
        reader.take(65537).read_to_end(&mut bytes)?;
        if bytes.len() > 65536 {
            return Err(invalid());
        }
        let raw: serde_json::Value = serde_json::from_slice(&bytes)?;
        let doc: Document = serde_json::from_value(raw.clone())?;
        // Reject omitted placement fields, unknown settings and legacy control aliases.
        if doc.format != FORMAT
            || !doc.layout.valid()
            || !doc.style.valid()
            || serde_json::to_value(&doc)? != raw
        {
            return Err(invalid());
        }
        Ok(Self {
            layout: doc.layout,
            style: doc.style,
        })
    }
    fn write(self, s: &mut Settings) -> io::Result<()> {
        let t = self.style;
        let [workspace, clock] = self.layout.fields(&s.preferences);
        s.set_preferences(&[
            workspace,
            clock,
            ("Theme", json!(t.theme)),
            ("DockSeason", json!(t.season)),
            ("WaveStyle", json!(t.wave)),
            ("WaveColorFromCover", json!(t.cover)),
        ])?;
        if t.controls != s.appearance.controls {
            s.set_controls(t.controls)?;
        }
        Ok(())
    }
    fn apply(self, s: &mut Settings) -> io::Result<()> {
        let previous = Self::current(s);
        s.save_json(PREVIOUS, &previous.document())?;
        if let Err(error) = self.write(s) {
            previous.write(s)?;
            return Err(error);
        }
        Ok(())
    }
}
pub fn run(
    s: &mut Settings,
    owner: HWND,
    command: Command,
    pending: &mut Option<Design>,
) -> io::Result<Option<&'static str>> {
    use Command::*;
    match command {
        Export => {
            let Some(path) = file(owner, true, "Pudding-Desktop.json") else {
                return Ok(None);
            };
            fs::write(
                path,
                serde_json::to_vec_pretty(&Design::current(s).document())?,
            )?;
            return Ok(Some("搭配已导出，可分享此 JSON 文件。"));
        }
        Import => {
            let Some(path) = file(owner, false, "") else {
                return Ok(None);
            };
            *pending = Some(Design::read(fs::File::open(path)?)?);
        }
        Undo => *pending = Some(Design::read(fs::File::open(s.root.join(PREVIOUS))?)?),
        Starter => {
            *pending = Some(Design {
                layout: Layout::starter(),
                ..Design::current(s)
            })
        }
        Apply => {
            pending.ok_or_else(invalid)?.apply(s)?;
            *pending = None;
            return Ok(Some("已应用搭配，可通过「恢复上次」撤回。"));
        }
    }
    Ok(None)
}
pub fn can_undo(s: &Settings) -> bool {
    s.root.join(PREVIOUS).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_clock::layout::Widget;
    #[test]
    fn private_data_stays_local_and_restore_survives_restart() {
        let root = std::env::temp_dir().join(format!(
            "pudding-design-{}",
            unsafe { windows::Win32::System::Com::CoCreateGuid() }
                .unwrap()
                .to_u128()
        ));
        let mut s = Settings::new(root.clone(), root.join("unused"));
        s.save_json(
            "desktop-info.json",
            &json!({"task":"PRIVATE","city":"SECRET"}),
        )
        .unwrap();
        s.set_preference(
            "Workspace",
            json!({"weather":true,"calendar":true,"hotkey":0,"scene_audio":true}),
        )
        .unwrap();
        let old = Design::current(&s);
        assert!(
            old.layout.get(Widget::Weather).enabled && old.layout.get(Widget::Calendar).enabled
        );
        let mut design = old;
        design.layout = Layout::starter();
        design.layout.arrangement.custom = true;
        design.layout.arrangement.anchor(Widget::Date, crate::desktop_clock::layout::Corner::BottomLeft);
        design.style.theme = 2;
        design.style.controls.dock_scale = 1.25;
        let raw = serde_json::to_string(&design.document()).unwrap();
        for private in [
            "PRIVATE",
            "SECRET",
            "pins",
            "launch",
            "hotkey",
            "scene_audio",
            "city",
            "task",
            "output",
        ] {
            assert!(!raw.contains(private));
        }
        Design::read(raw.as_bytes()).unwrap().apply(&mut s).unwrap();
        let mut s = Settings::new(root.clone(), root.join("unused"));
        assert_eq!(Design::current(&s).layout, design.layout);
        assert_eq!(s.preferences.theme, 2);
        assert_eq!(s.appearance.controls.dock_scale, 1.25);
        assert_eq!(s.preferences.workspace.hotkey, 0);
        assert!(s.preferences.workspace.scene_audio);
        let mut pending = None;
        run(&mut s, HWND::default(), Command::Undo, &mut pending).unwrap();
        assert_eq!(Design::current(&s).layout, design.layout);
        run(&mut s, HWND::default(), Command::Apply, &mut pending).unwrap();
        assert_eq!(Design::current(&s).layout, old.layout);
        assert_eq!(s.appearance.controls, old.style.controls);
        assert!(
            fs::read_to_string(root.join("desktop-info.json"))
                .unwrap()
                .contains("PRIVATE")
        );
        let good = serde_json::to_value(&design.document()).unwrap();
        for (key, value) in [
            ("/format", json!("other")),
            ("/layout/cards/0/X", json!(1001)),
            ("/layout/clock/Size", json!(3)),
            ("/style/theme", json!(10)),
            ("/style/controls/dockScale", json!(4.0)),
        ] {
            let mut bad = good.clone();
            *bad.pointer_mut(key).unwrap() = value;
            assert!(Design::read(bad.to_string().as_bytes()).is_err());
        }
        let mut bad = good;
        bad["layout"]["clock"]["command"] = json!("launch");
        assert!(Design::read(bad.to_string().as_bytes()).is_err());
        assert!(Design::read(&vec![b' '; 65537][..]).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
