//! Everything CLI exports UTF-8. Run in the existing search worker, never on the UI thread.
use crate::appearance::App;
use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
pub fn executable() -> Option<PathBuf> {
    let program = std::env::var_os("ProgramFiles").map(PathBuf::from);
    std::env::current_exe()
        .ok()
        .map(|p| p.with_file_name("es.exe"))
        .into_iter()
        .chain(program.map(|p| p.join("Everything/es.exe")))
        .find(|p| p.is_file())
}
fn rows(text: &str) -> Vec<App> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|path| {
            let p = Path::new(path);
            if !p.is_absolute() {
                return None;
            }
            Some(App::new(path, p.file_name()?.to_str()?, path))
        })
        .take(36)
        .collect()
}
pub fn files(query: &str) -> Result<Vec<App>, &'static str> {
    let exe = executable().ok_or("找不到 es.exe，请放在 Pudding 或 Everything 安装目录")?;
    let err = "Everything 无响应，请确认已启动";
    let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }
        .map_err(|_| err)?
        .to_u128();
    let file = std::env::temp_dir().join(format!("pudding-search-{id:x}.txt"));
    let result = Command::new(exe)
        .args(["-timeout", "700", "-n", "36", "-export-txt"])
        .arg(&file)
        .arg("-search")
        .arg(query)
        .creation_flags(0x08000000)
        .status();
    let contents = std::fs::read_to_string(&file);
    let _ = std::fs::remove_file(file);
    if !result.is_ok_and(|s| s.success()) {
        return Err(err);
    }
    Ok(rows(&contents.map_err(|_| err)?))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_paths_and_missing_rows() {
        let a = rows("\u{feff}D:\\报告 12.pdf\r\nrelative\nC:\\note.txt");
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].name, "报告 12.pdf");
    }
}
