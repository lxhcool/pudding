use super::Config;
use crate::{
    lighting::{self, Snapshot},
    quick_devices as audio, shell_actions,
};
use serde_json::json;
use std::thread::JoinHandle;
use windows::UI::Shell::{FocusSession, FocusSessionManager};

#[derive(Default)]
pub struct Scene {
    pub active: u8,
    old_output: Option<String>,
    saved_volume: Option<(String, f32)>,
    wallpaper: Option<String>,
    focus: Option<FocusSession>,
    lights: Option<JoinHandle<(Vec<Snapshot>, bool)>>,
    saved: Vec<Snapshot>,
    pub partial: bool,
}
fn current() -> Option<String> {
    audio::audio_outputs()
        .ok()?
        .into_iter()
        .find(|d| d.selected)
        .map(|d| d.id)
}
impl Scene {
    pub fn ready(&mut self) -> bool {
        if self.lights.as_ref().is_some_and(|t| t.is_finished()) {
            (self.saved, self.partial) = self.lights.take().unwrap().join().unwrap_or_default();
            return true;
        }
        false
    }
    fn revert(&mut self) -> bool {
        let mut ok = true;
        if let Some((id, level)) = self.saved_volume.take() {
            if current().as_ref() == Some(&id) {
                ok &= audio::set_volume(level).is_ok()
            } else {
                ok = false
            }
        }
        if let Some(id) = self.old_output.take() {
            ok &= audio::select_audio(&id).unwrap_or(false);
        }
        if let Some(player) = self.wallpaper.take() {
            ok &= shell_actions::wallpaper(&player, "play").is_ok();
        }
        if let Some(focus) = self.focus.take() {
            ok &= focus.End().is_ok();
        }
        ok
    }
    pub fn set(
        &mut self,
        mode: u8,
        c: Config,
        output: &str,
        player: Option<String>,
    ) -> (&'static str, bool) {
        self.ready();
        if self.lights.is_some() {
            return ("正在同步灯具，请稍后切换。", true);
        }
        let mut ok = self.revert();
        self.active = mode;
        if mode > 0 {
            if c.scene_audio {
                if let Some(orig) = current() {
                    if !output.is_empty() && output != orig {
                        if audio::select_audio(output).unwrap_or(false) {
                            self.old_output = Some(orig)
                        } else {
                            ok = false;
                        }
                    }
                    if let (Some(id), Ok(vol)) = (current(), audio::read_volume()) {
                        self.saved_volume = Some((id, vol.level));
                        ok &= audio::set_volume([0., 0.25, 0.55, 0.4, 0.06][mode as usize]).is_ok();
                    } else {
                        ok = false
                    }
                } else {
                    ok = false
                }
            }
            if c.scene_wallpaper {
                if let Some(path) = player
                    && shell_actions::wallpaper(&path, "pause").is_ok()
                {
                    self.wallpaper = Some(path)
                } else {
                    ok = false
                }
            }
            if c.scene_quiet {
                if let Ok(manager) = FocusSessionManager::GetDefault() {
                    if manager.IsFocusActive() == Ok(false) {
                        self.focus = manager.TryStartFocusSession().ok();
                        ok &= self.focus.is_some();
                    }
                } else {
                    ok = false
                }
            }
        }
        if !self.saved.is_empty() || (mode != 0 && c.scene_lights) {
            let saved = std::mem::take(&mut self.saved);
            self.lights = Some(std::thread::spawn(move || {
                lamps(saved, if c.scene_lights { mode } else { 0 })
            }));
        }
        if !ok {
            ("已切换，部分设备或系统专注模式不可用。", true)
        } else if self.lights.is_some() {
            ("正在同步灯具…", false)
        } else if mode == 0 {
            ("已恢复场景前的设置。", false)
        } else {
            ("已应用场景，点击「默认」可退出。", false)
        }
    }
}
impl Drop for Scene {
    fn drop(&mut self) {
        self.revert();
        if let Some(t) = self.lights.take() {
            self.saved = t.join().unwrap_or_default().0;
        }
        if !self.saved.is_empty() {
            let _ = lamps(std::mem::take(&mut self.saved), 0);
        }
    }
}

fn lamps(mut saved: Vec<Snapshot>, mode: u8) -> (Vec<Snapshot>, bool) {
    let Some(dir) = lighting::directory() else {
        return (saved, true);
    };
    let mut client = lighting::Client::new(dir.clone());
    let mut partial = false;
    if mode > 0 && saved.is_empty() {
        let Some(cache) = lighting::cached(&dir) else {
            return (saved, true);
        };
        for d in cache.devices {
            // A dynamic recipe owns the device until the user stops it.
            if lighting::recipes::active(&d.id).is_some() {
                partial = true;
                continue;
            }
            match client.open(d, Some(cache.snapshot.clone())) {
                Ok(snapshot) => saved.push(snapshot),
                Err(_) => partial = true,
            }
        }
        partial |= saved.is_empty();
    }
    let mut keep = Vec::new();
    for s in saved {
        let mut changes = Vec::new();
        for (key, value) in [
            ("on", 1),
            ("brightness", [0, 78, 55, 18, 6][mode as usize]),
            (
                "color-temperature",
                [0, 4400, 3600, 2800, 2700][mode as usize],
            ),
        ] {
            if let Some(prop) = s.writable(key)
                && let Some(old) = s.values.get(key)
            {
                if mode == 0 {
                    changes.push((key, old.clone()))
                } else if key == "on" {
                    changes.push((key, json!(true)))
                } else if prop.maximum >= prop.minimum && prop.maximum > 0 {
                    changes.push((key, json!(value.clamp(prop.minimum, prop.maximum))));
                }
            }
        }
        if mode == 0
            && s.number("current-color-mode") == Some(1)
            && let Some(rgb) = s.number("color")
            && s.writable("color").is_some()
        {
            changes.retain(|v| v.0 != "color-temperature");
            changes.push(("color", json!(rgb)));
        }
        if mode == 0 {
            changes.sort_by_key(|v| v.0 == "on");
        }
        let failed = changes.is_empty() || client.send_batch(&s, &changes).is_err();
        partial |= failed;
        if mode != 0 || failed {
            keep.push(s);
        }
    }
    (keep, partial)
}
