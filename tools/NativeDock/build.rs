use std::{env, fs, path::PathBuf};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;

const MANIFEST: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">"#,
    r#"<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>"#,
    r#"<requestedExecutionLevel level="asInvoker" uiAccess="false"/>"#,
    r#"</requestedPrivileges></security></trustInfo>"#,
    r#"<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>"#,
    r#"<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>"#,
    r#"<dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" "#,
    r#"version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency>"#,
    r#"<application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>"#,
    r#"<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>"#,
    r#"<longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>"#,
    r#"</windowsSettings></application></assembly>"#,
);

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=../../assets/Pudding.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let icon_path = manifest_dir.join("../../assets/Pudding.ico");
    let icon_bytes = fs::read(&icon_path).expect("read assets/Pudding.ico");

    let mut res = Vec::new();
    // Standard 32-byte empty Win32 .res file header.
    append_res_entry(&mut res, 0, 0, 0, 0, &[]);
    append_icons(&mut res, &icon_bytes);
    append_res_entry(&mut res, RT_VERSION, 1, 0x0409, 0x0030, &version_info(&version));
    append_res_entry(&mut res, RT_MANIFEST, 1, 0x0409, 0x0030, MANIFEST.as_bytes());

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let res_path = out_dir.join("pudding.res");
    fs::write(&res_path, &res).expect("write pudding.res");

    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=pudding-native-dock={}", res_path.display());
    }
}

fn align4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

fn append_res_entry(
    out: &mut Vec<u8>,
    res_type: u16,
    res_id: u16,
    language: u16,
    memory_flags: u16,
    data: &[u8],
) {
    align4(out);
    let header_size: u32 = 32;
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&header_size.to_le_bytes());
    // Type: numeric ordinal (0xFFFF, type_id)
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_type.to_le_bytes());
    // Name: numeric ordinal (0xFFFF, name_id)
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_id.to_le_bytes());
    // DataVersion, MemoryFlags, LanguageId, Version, Characteristics
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&memory_flags.to_le_bytes());
    out.extend_from_slice(&language.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(data);
    align4(out);
}

fn append_icons(out: &mut Vec<u8>, icon: &[u8]) {
    assert!(icon.len() >= 6, "invalid ICO header");
    let reserved = u16::from_le_bytes([icon[0], icon[1]]);
    let ico_type = u16::from_le_bytes([icon[2], icon[3]]);
    let count = u16::from_le_bytes([icon[4], icon[5]]) as usize;
    assert!(reserved == 0 && ico_type == 1 && count > 0, "invalid ICO header");
    assert!(icon.len() >= 6 + count * 16, "truncated ICO directory");

    let mut group = Vec::with_capacity(6 + count * 14);
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&(count as u16).to_le_bytes());

    for i in 0..count {
        let entry = &icon[6 + i * 16..6 + (i + 1) * 16];
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        assert!(size > 0 && offset + size <= icon.len(), "invalid ICO entry");
        let id = (i + 1) as u16;
        append_res_entry(out, RT_ICON, id, 0x0409, 0x1010, &icon[offset..offset + size]);
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    append_res_entry(out, RT_GROUP_ICON, 1, 0x0409, 0x1030, &group);
}

fn block(key: &str, value_len: u16, value_type: u16, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&value_len.to_le_bytes());
    buf.extend_from_slice(&value_type.to_le_bytes());
    for unit in key.encode_utf16().chain(std::iter::once(0)) {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    align4(&mut buf);
    buf.extend_from_slice(value);
    for child in children {
        align4(&mut buf);
        buf.extend_from_slice(child);
    }
    let total = u16::try_from(buf.len()).expect("VS_VERSION_INFO block too large");
    buf[0..2].copy_from_slice(&total.to_le_bytes());
    buf
}

fn version_info(version: &str) -> Vec<u8> {
    let mut parts = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let major = parts.next().unwrap_or(0);
    let minor = parts.next().unwrap_or(0);
    let patch = parts.next().unwrap_or(0);
    let high = (major << 16) | (minor & 0xFFFF);
    let low = patch << 16;

    let fields = [
        ("CompanyName", "Pudding"),
        ("FileDescription", "Pudding Desktop Dock"),
        ("FileVersion", version),
        ("InternalName", "Pudding"),
        ("LegalCopyright", "Copyright (C) Pudding Contributors"),
        ("OriginalFilename", "Pudding.exe"),
        ("ProductName", "Pudding"),
        ("ProductVersion", version),
    ];
    let strings: Vec<Vec<u8>> = fields
        .iter()
        .map(|(k, v)| {
            let mut wide = Vec::new();
            let mut units = 0u16;
            for u in v.encode_utf16().chain(std::iter::once(0)) {
                wide.extend_from_slice(&u.to_le_bytes());
                units += 1;
            }
            block(k, units, 1, &wide, &[])
        })
        .collect();
    let table = block("040904B0", 0, 1, &[], &strings);
    let string_file_info = block("StringFileInfo", 0, 1, &[], &[table]);
    let translation = block("Translation", 4, 0, &[0x09, 0x04, 0xB0, 0x04], &[]);
    let var_file_info = block("VarFileInfo", 0, 1, &[], &[translation]);

    let fixed_fields: [u32; 13] = [
        0xFEEF_04BD,
        0x0001_0000,
        high,
        low,
        high,
        low,
        0x3F,
        0,
        0x0004_0004,
        1,
        0,
        0,
        0,
    ];
    let mut fixed = Vec::with_capacity(52);
    for f in fixed_fields {
        fixed.extend_from_slice(&f.to_le_bytes());
    }
    block("VS_VERSION_INFO", 52, 0, &fixed, &[string_file_info, var_file_info])
}
