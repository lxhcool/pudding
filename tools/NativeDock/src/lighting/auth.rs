use super::{Result, cloud, protect, unprotect};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use zeroize::{Zeroize, Zeroizing};

const LOGIN: &str = "account.xiaomi.com";
const SERVICE: &str = "/pass/serviceLogin?_json=true&sid=mijia&_locale=zh_CN";
const ERROR: &str = "米家登录暂不可用，请重新获取二维码。";

pub enum Update {
    Code(Vec<u8>),
    Finished(Result<()>),
}

pub struct Session {
    pub replies: mpsc::Receiver<Update>,
    canceled: Arc<AtomicBool>,
}

impl Session {
    pub fn start(directory: PathBuf) -> Self {
        let canceled = Arc::new(AtomicBool::new(false));
        let worker = Arc::clone(&canceled);
        let (sender, replies) = mpsc::sync_channel(2);
        thread::spawn(move || {
            let result = login(&directory, &sender, &worker);
            let _ = sender.send(Update::Finished(result));
        });
        Self { replies, canceled }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Relaxed);
    }
}

struct AccountData(Value);

impl Drop for AccountData {
    fn drop(&mut self) {
        if let Some(fields) = self.0.as_object_mut() {
            for value in fields.values_mut() {
                if let Value::String(text) = value {
                    text.zeroize();
                }
            }
        }
    }
}

fn random_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .map_err(|_| ERROR)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn login(directory: &Path, sender: &mpsc::SyncSender<Update>, canceled: &AtomicBool) -> Result<()> {
    let agent = format!(
        "Android-15-11.0.701-Xiaomi-23046RP50C-OS2.0.212.0.VMYCNXM-{}-CN-SmartHome-MI_APP_STORE-64",
        random_id()?.to_uppercase()
    );
    let device = random_id()?;
    let pass = random_id()?;
    let mut data =
        AccountData(json!({"deviceId": &device[..16], "pass_o": &pass[..16], "ua": agent}));
    let http = cloud::Http::new(field(&data, "ua")).map_err(|_| ERROR)?;
    let service = service(&http, &data)?;
    let (_, route) = trusted(field(&service, "location"))?;
    let query = route.split_once('?').map(|(_, query)| query).ok_or(ERROR)?;
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ERROR)?
        .as_millis();
    let path = format!(
        "/longPolling/loginUrl?{query}&theme=&bizDeviceType=&_hasLogo=false&_qrsize=240&_dc={millis}"
    );
    let response = http.get(LOGIN, &path, "", 6500).map_err(|_| ERROR)?;
    let qr = parse(response)?;
    if qr.0["code"].as_i64().unwrap_or_default() != 0 {
        return Err(ERROR);
    }
    let (host, path) = trusted(field(&qr, "qr"))?;
    let image = follow(&http, host, path, 6500, None)?.body;
    if image.is_empty()
        || canceled.load(Ordering::Relaxed)
        || sender.send(Update::Code(image)).is_err()
    {
        return Err(ERROR);
    }
    let (host, path) = trusted(field(&qr, "lp"))?;
    let response = parse(follow(&http, host, path, 125_000, None)?)?;
    if canceled.load(Ordering::Relaxed) || response.0["code"].as_i64().unwrap_or_default() != 0 {
        return Err(ERROR);
    }
    for key in [
        "psecurity",
        "nonce",
        "ssecurity",
        "passToken",
        "userId",
        "cUserId",
    ] {
        if let Some(value) = response.0.get(key) {
            data.0[key] = value.clone();
        }
    }
    exchange(&http, field(&response, "location"), &mut data)?;
    if canceled.load(Ordering::Relaxed) {
        return Err(ERROR);
    }
    save(directory, &data)
}

pub fn refresh(directory: &Path) -> Result<()> {
    let clear = unprotect(&directory.join("account.dat")).ok_or(ERROR)?;
    let mut data = AccountData(serde_json::from_slice(&clear).map_err(|_| ERROR)?);
    if field(&data, "passToken").is_empty() {
        return Err(ERROR);
    }
    let http = cloud::Http::new(field(&data, "ua")).map_err(|_| ERROR)?;
    let response = service(&http, &data)?;
    if response.0["code"].as_i64() != Some(0) {
        return Err(ERROR);
    }
    exchange(&http, field(&response, "location"), &mut data)?;
    data.0["ssecurity"] = response.0["ssecurity"].clone();
    save(directory, &data)
}

fn save(directory: &Path, data: &AccountData) -> Result<()> {
    if field(data, "ssecurity").is_empty() || field(data, "serviceToken").is_empty() {
        return Err(ERROR);
    }
    let mut json = Zeroizing::new(serde_json::to_vec(&data.0).map_err(|_| ERROR)?);
    protect(&directory.join("account.dat"), &mut json)
}

fn field<'a>(data: &'a AccountData, key: &str) -> &'a str {
    data.0[key].as_str().unwrap_or_default()
}

fn service(http: &cloud::Http, data: &AccountData) -> Result<AccountData> {
    let mut cookies = Zeroizing::new(String::from("Cookie: uLocale=zh_CN"));
    for key in ["deviceId", "pass_o", "passToken", "userId", "cUserId"] {
        if let Some(number) = data.0[key].as_u64() {
            cookies.push_str(&format!(";{key}={number}"));
        } else {
            let value = field(data, key);
            if value
                .chars()
                .any(|ch| matches!(ch, '\r' | '\n' | '\0' | ';'))
            {
                return Err(ERROR);
            }
            if !value.is_empty() {
                cookies.push(';');
                cookies.push_str(key);
                cookies.push('=');
                cookies.push_str(value);
            }
        }
    }
    cookies.push_str("\r\n");
    parse(
        http.get(LOGIN, SERVICE, &cookies, 6500)
            .map_err(|_| ERROR)?,
    )
}

fn exchange(http: &cloud::Http, url: &str, data: &mut AccountData) -> Result<()> {
    let (host, path) = trusted(url)?;
    follow(http, host, path, 8000, Some(data))?;
    Ok(())
}

fn parse(response: cloud::Response) -> Result<AccountData> {
    if response.status != 200 {
        return Err(ERROR);
    }
    let body = Zeroizing::new(response.body);
    let value = body.strip_prefix(b"&&&START&&&").unwrap_or(&body);
    serde_json::from_slice(value)
        .map(AccountData)
        .map_err(|_| ERROR)
}

fn follow(
    http: &cloud::Http,
    host: &str,
    path: &str,
    receive: i32,
    mut data: Option<&mut AccountData>,
) -> Result<cloud::Response> {
    let mut host = host.to_string();
    let mut path = Zeroizing::new(path.to_string());
    for _ in 0..6 {
        let mut response = http.get(&host, &path, "", receive).map_err(|_| ERROR)?;
        for cookie in &mut response.cookies {
            if let Some(data) = data.as_deref_mut() {
                if let Some((name, value)) = cookie
                    .split(';')
                    .next()
                    .and_then(|text| text.split_once('='))
                {
                    if matches!(name, "serviceToken" | "cUserId" | "userId" | "passToken")
                        && !value.is_empty()
                    {
                        data.0[name] = Value::String(value.to_string());
                    }
                }
            }
            cookie.zeroize();
        }
        if response.status == 200 {
            return Ok(response);
        }
        if !(300..400).contains(&response.status) {
            return Err(ERROR);
        }
        let location = Zeroizing::new(response.location.take().ok_or(ERROR)?);
        if location.starts_with('/') && !location.starts_with("//") {
            if location.chars().any(char::is_control) || location.contains('\\') {
                return Err(ERROR);
            }
            path = location;
        } else {
            let (new_host, new_path) = trusted(&location)?;
            host = new_host.into();
            path = Zeroizing::new(new_path.into());
        }
    }
    Err(ERROR)
}

fn trusted(url: &str) -> Result<(&str, &str)> {
    let value = url.strip_prefix("https://").ok_or(ERROR)?;
    if value.chars().any(char::is_control) || value.contains('\\') {
        return Err(ERROR);
    }
    let slash = value.find('/').ok_or(ERROR)?;
    let (host, path) = value.split_at(slash);
    let name = host.to_ascii_lowercase();
    let trusted_domain = [".xiaomi.com", ".mi.com", ".mijia.tech"]
        .iter()
        .any(|domain| name.ends_with(domain));
    if !trusted_domain
        || !host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-".contains(&byte))
    {
        return Err(ERROR);
    }
    Ok((host, path))
}
