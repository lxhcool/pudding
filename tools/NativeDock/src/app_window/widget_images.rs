use super::*;
use crate::workspace::info::Details;
use std::{
    io::Write,
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::HGLOBAL,
    System::{
        Com::CoCreateGuid,
        DataExchange::*,
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
    },
    UI::{
        Input::KeyboardAndMouse::VK_CONTROL,
        Shell::{DragQueryFileW, HDROP},
    },
};

const HDROP_FORMAT: u32 = 15;
const DIB: u32 = 8;
const MAX_BYTES: usize = 16 * 1024 * 1024;

impl State {
    pub(super) fn accepts_images(&self) -> bool {
        self.in_store()
            && matches!(self.selected_card, Widget::Bookmark | Widget::Moment)
            && self
                .editor
                .as_ref()
                .is_some_and(|editor| editor.kind == self.selected_card && !editor.fonts)
    }
}

impl AppWindow {
    pub(super) fn paste_image_key(&self, msg: &MSG) -> bool {
        msg.wParam.0 == 86
            && self.state.accepts_images()
            && matches!(
                self.state.input,
                None | Some(Field::Images | Field::Icon | Field::Body)
            )
            && (unsafe { GetKeyState(VK_CONTROL.0 as i32) }) < 0
            && formats()
                .iter()
                .any(|&format| format != 0 && unsafe { IsClipboardFormatAvailable(format) }.is_ok())
    }
}

fn formats() -> [u32; 3] {
    [
        HDROP_FORMAT,
        unsafe { RegisterClipboardFormatW(w!("PNG")) },
        DIB,
    ]
}

enum Paste {
    Paths(Vec<PathBuf>),
    Data(&'static str, Vec<u8>),
}

// CF_DIB omits the 14-byte BMP file header. Only accept packed true-color DIBs.
fn bitmap(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 || dib.len() > MAX_BYTES - 14 {
        return None;
    }
    let word = |at: usize| u32::from_le_bytes(dib[at..at + 4].try_into().unwrap());
    let header = word(0) as usize;
    let compression = word(16);
    if !matches!(header, 40 | 52 | 56 | 108 | 124)
        || !matches!(compression, 0 | 3)
        || !matches!(word(12) >> 16, 24 | 32)
        || word(32) != 0
    {
        return None;
    }
    let offset = if compression == 3 && header == 40 {
        52
    } else {
        header
    };
    if offset >= dib.len() {
        return None;
    }
    let mut bytes = b"BM".to_vec();
    bytes.extend_from_slice(&((dib.len() + 14) as u32).to_le_bytes());
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend_from_slice(&((offset + 14) as u32).to_le_bytes());
    bytes.extend_from_slice(dib);
    Some(bytes)
}

fn read_clipboard(owner: HWND) -> Option<Paste> {
    // Only run in response to the user's paste command. Copy the bytes before
    // releasing the clipboard, then perform file I/O after closing it.
    struct Open;
    impl Drop for Open {
        fn drop(&mut self) {
            let _ = unsafe { CloseClipboard() };
        }
    }
    unsafe {
        OpenClipboard(Some(owner)).ok()?;
        let _guard = Open;
        for format in formats() {
            if format == 0 {
                continue;
            }
            let Ok(handle) = GetClipboardData(format) else {
                continue;
            };
            if format == HDROP_FORMAT {
                let file_list = HDROP(handle.0);
                let count = DragQueryFileW(file_list, u32::MAX, None);
                let mut paths = Vec::new();
                for i in 0..count.min(9) {
                    let mut buf = vec![0; 32768];
                    let n = DragQueryFileW(file_list, i, Some(&mut buf)) as usize;
                    if n > 0 && n < buf.len() {
                        paths.push(PathBuf::from(String::from_utf16_lossy(&buf[..n])));
                    }
                }
                return Some(Paste::Paths(paths));
            }
            let mem = HGLOBAL(handle.0);
            let size = GlobalSize(mem);
            if size == 0 || size > MAX_BYTES {
                continue;
            }
            let p = GlobalLock(mem).cast::<u8>();
            if p.is_null() {
                continue;
            }
            let data = std::slice::from_raw_parts(p, size).to_vec();
            let _ = GlobalUnlock(mem);
            if format == DIB {
                return bitmap(&data).map(|data| Paste::Data("bmp", data));
            }
            if data.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Some(Paste::Data("png", data));
            }
        }
    }
    None
}

// Uncommitted pasted data belongs to the draft. Dropped files are never owned.
pub(super) struct PastedImage {
    path: PathBuf,
    committed: bool,
}
impl Drop for PastedImage {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl Editor {
    pub(super) fn keep_images(&mut self, details: &Details) {
        for image in &mut self.pasted {
            let path = image.path.to_string_lossy();
            image.committed |= details.bookmark_icon == path
                || details
                    .moment_image
                    .lines()
                    .chain(
                        details
                            .moment_history
                            .iter()
                            .flat_map(|entry| entry.image.lines()),
                    )
                    .any(|s| s.trim() == path);
        }
    }
    pub(super) fn attach_files(&mut self, paths: Vec<PathBuf>) {
        let files:Vec<String>=paths.into_iter().filter(|p| {
            p.extension().and_then(|s|s.to_str()).is_some_and(|s|matches!(s.to_ascii_lowercase().as_str(),"jpg"|"jpeg"|"png"|"webp"|"bmp"|"ico"))
                && matches!(p.components().next(),Some(std::path::Component::Prefix(k)) if matches!(k.kind(),std::path::Prefix::Disk(_)))
                && p.is_absolute() && p.metadata().is_ok_and(|m|m.is_file() && m.len()<=MAX_BYTES as u64)
        }).map(|p|p.to_string_lossy().into_owned()).collect();
        if files.is_empty() {
            self.message = Some(("请使用不超过 16 MB 的本地图片", true));
        } else if self.kind == Widget::Bookmark {
            self.update(Field::Icon, files[0].clone());
        } else if self.kind == Widget::Moment {
            let mut items: Vec<_> = self
                .moment
                .image
                .lines()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .collect();
            for path in files {
                if !items.contains(&path) {
                    items.push(path);
                }
            }
            if items.len() > 9 {
                self.message = Some(("每条动态最多可添加 9 张图", true));
                return;
            }
            self.update(Field::Images, items.join("\n"));
        }
    }
    pub(super) fn paste_image(&mut self, owner: HWND, root: &Path) {
        match read_clipboard(owner) {
            Some(Paste::Paths(paths)) => self.attach_files(paths),
            Some(Paste::Data(ext, data)) => {
                let save = || -> std::io::Result<PastedImage> {
                    let dir = root.join("widget-images");
                    std::fs::create_dir_all(&dir)?;
                    let id = unsafe { CoCreateGuid() }
                        .map_err(std::io::Error::other)?
                        .to_u128();
                    let path = dir.join(format!("{id:032x}.{ext}"));
                    let mut file = std::fs::File::create_new(&path)?;
                    let image = PastedImage {
                        path,
                        committed: false,
                    };
                    file.write_all(&data)?;
                    Ok(image)
                };
                if let Ok(image) = save() {
                    self.attach_files(vec![image.path.clone()]);
                    if !self.message.is_some_and(|(_, err)| err) {
                        self.pasted.push(image);
                    }
                } else {
                    self.message = Some(("无法保存本地图片", true));
                }
            }
            None => self.message = Some(("请复制图片或拖入图片文件", true)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipboard_bitmap_header_is_bounded() {
        let mut dib = [0u8; 44];
        dib[0] = 40;
        dib[14] = 32;
        let bmp = bitmap(&dib).unwrap();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(bmp[10], 54);
        assert_eq!(bmp.len(), 58);
        assert!(bitmap(&dib[..40]).is_none());
        dib[0] = 124;
        assert!(bitmap(&dib).is_none());
    }
}
