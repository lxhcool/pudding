use super::Tool;
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::GzEncoder};
use std::{
    io::{self, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::Command,
};

// Use the system WPF host only while a secondary tool is open. The script is
// compiled into Pudding. All data is passed separately from the command.
pub fn open(
    tool: Tool,
    root: &Path,
    anchor: windows::Win32::Foundation::POINT,
    work: windows::Win32::Foundation::RECT,
    scale: f64,
) -> io::Result<()> {
    let mode = match tool {
        Tool::Clipboard => "clipboard",
        Tool::Shelf => "shelf",
        Tool::Output => "output",
        _ => return Err(io::Error::other("not a secondary tool")),
    };
    let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
    packed.write_all(include_bytes!("dialog.ps1"))?;
    let data = STANDARD.encode(packed.finish()?);
    let bootstrap = "& ([scriptblock]::Create([IO.StreamReader]::new([IO.Compression.GZipStream]::new([IO.MemoryStream]::new([Convert]::FromBase64String($env:PUDDING_SCRIPT)),[IO.Compression.CompressionMode]::Decompress),[Text.Encoding]::UTF8).ReadToEnd()))";
    let encoded = STANDARD.encode(
        bootstrap
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    std::fs::create_dir_all(root)?;
    let outputs: Vec<_> = if tool == Tool::Output {
        crate::quick_devices::audio_outputs()
            .unwrap_or_default()
            .into_iter()
            .map(|d| serde_json::json!([d.id, d.name]))
            .collect()
    } else {
        Vec::new()
    };
    let exe = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .ok_or_else(|| io::Error::other("SystemRoot"))?
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut child = Command::new(exe)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-STA",
            "-EncodedCommand",
            &encoded,
        ])
        .env(
            "PUDDING_ANCHOR",
            serde_json::to_string(&(
                anchor.x,
                anchor.y,
                work.left,
                work.top,
                work.right,
                work.bottom,
                scale,
            ))?,
        )
        .env("PUDDING_SCRIPT", data)
        .env("PUDDING_ROOT", root)
        .env("PUDDING_TOOL", mode)
        .env("PUDDING_OUTPUTS", serde_json::to_string(&outputs)?)
        .creation_flags(0x08000000)
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
