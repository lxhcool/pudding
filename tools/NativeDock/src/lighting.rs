pub mod auth;
mod cloud;
mod lan;
pub mod recipes;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    },
    core::PCWSTR,
};
use zeroize::{Zeroize, Zeroizing};

pub type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub model: String,
    spec_type: String,
    online: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Property {
    name: String,
    service: u32,
    id: u32,
    readable: bool,
    pub writable: bool,
    pub minimum: u32,
    pub maximum: u32,
    pub step: u32,
    pub choices: Vec<Scene>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Scene {
    pub value: u32,
    pub name: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Snapshot {
    pub device: Device,
    pub properties: BTreeMap<String, Property>,
    pub values: BTreeMap<String, Value>,
    #[serde(skip)]
    pub connection: Option<(bool, u128)>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Saved {
    pub devices: Vec<Device>,
    pub snapshot: Snapshot,
}

impl Snapshot {
    pub fn connection_label(&self) -> String {
        match self.connection {
            Some((true, elapsed)) => format!("本地直连 · {elapsed}ms"),
            Some((false, _)) => "米家云端".into(),
            None => "本地优先".into(),
        }
    }
    pub fn power(&self) -> Option<bool> {
        self.values.get("on")?.as_bool()
    }

    pub fn number(&self, name: &str) -> Option<u32> {
        self.values.get(name)?.as_u64()?.try_into().ok()
    }

    pub fn writable(&self, name: &str) -> Option<&Property> {
        self.properties
            .get(name)
            .filter(|property| property.writable)
    }
}

pub fn directory() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Pudding/Lighting"))
}

pub fn cached(directory: &Path) -> Option<Saved> {
    serde_json::from_slice(&fs::read(directory.join("state.json")).ok()?).ok()
}

pub struct Client {
    directory: PathBuf,
    lan: lan::Client,
    last_local: bool,
}

pub fn shared_client() -> Option<Arc<Mutex<Client>>> {
    static CLIENT: OnceLock<Arc<Mutex<Client>>> = OnceLock::new();
    let directory = directory()?;
    Some(
        CLIENT
            .get_or_init(|| Arc::new(Mutex::new(Client::new(directory))))
            .clone(),
    )
}

impl Client {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            lan: lan::Client::new(&directory),
            directory,
            last_local: false,
        }
    }

    pub fn devices(&mut self) -> Result<Vec<Device>> {
        use std::collections::HashSet;
        let homes = cloud::request(
            &self.directory,
            "/v2/homeroom/gethome_merged",
            json!({"fg":true,"fetch_share":true,"fetch_share_dev":true,"fetch_cariot":true,"limit":300,"app_ver":7,"plat_form":0}),
        )?;
        let homes = homes["homelist"]
            .as_array()
            .ok_or("米家返回了无效的家庭列表。")?;
        let mut devices = Vec::new();
        let mut seen = HashSet::new();
        for home in homes {
            let account_id = id(&home["uid"]);
            let home_id = id(&home["id"]);
            let (Some(account_id), Some(home_id)) = (account_id, home_id) else {
                continue;
            };
            let mut start = String::new();
            for _ in 0..30 {
                let result = cloud::request(
                    &self.directory,
                    "/home/home_device_list",
                    json!({"home_owner":account_id,"home_id":home_id,"limit":200,"start_did":start,"get_split_device":true,"support_smart_home":true,"get_cariot_device":true,"get_third_device":true}),
                )?;
                let Some(rows) = result["device_info"].as_array() else {
                    break;
                };
                for row in rows {
                    let id = text(row, "did");
                    let spec = text(row, "spec_type");
                    let model = text(row, "model");
                    if id.is_empty()
                        || !(spec.contains(":device:light:") || model.contains(".light."))
                        || !seen.insert(id.to_string())
                    {
                        continue;
                    }
                    self.lan
                        .register(id, text(row, "localip"), text(row, "token"));
                    devices.push(Device {
                        id: id.into(),
                        name: text(row, "name").into(),
                        model: model.into(),
                        spec_type: spec.into(),
                        online: row["isOnline"].as_bool().unwrap_or(true),
                    });
                }
                let next = text(&result, "max_did");
                if next.is_empty() || next == start || result["has_more"].as_bool() != Some(true) {
                    break;
                }
                start = next.into();
            }
        }
        self.lan.save(&self.directory);
        Ok(devices)
    }

    pub fn discover(&mut self, previous: Option<Snapshot>) -> Result<Saved> {
        let devices = self.devices()?;
        let chosen = previous
            .as_ref()
            .and_then(|snapshot| devices.iter().find(|row| row.id == snapshot.device.id))
            .or_else(|| devices.first())
            .ok_or("没有在米家账户中找到灯具。")?;
        let snapshot = self.open(chosen.clone(), previous)?;
        self.save(devices.clone(), snapshot.clone());
        Ok(Saved { devices, snapshot })
    }

    pub fn open(&mut self, device: Device, previous: Option<Snapshot>) -> Result<Snapshot> {
        let properties = match previous {
            Some(previous) if previous.device.spec_type == device.spec_type => previous.properties,
            _ => properties(&device.spec_type)?,
        };
        if properties.is_empty() {
            return Err("此灯具暂未提供可用的控制规格。");
        }
        self.read(Snapshot {
            device,
            properties,
            values: BTreeMap::new(),
            connection: None,
        })
    }

    pub fn read(&mut self, mut snapshot: Snapshot) -> Result<Snapshot> {
        let params: Vec<_> = snapshot
            .properties
            .values()
            .filter(|prop| prop.readable)
            .map(|prop| json!({"did":snapshot.device.id,"siid":prop.service,"piid":prop.id}))
            .collect();
        let start = Instant::now();
        let reply = self.send(&snapshot.device.id, "get", &params)?;
        snapshot.connection = Some((self.last_local, start.elapsed().as_millis()));
        snapshot.values = snapshot
            .properties
            .iter()
            .filter_map(|(name, prop)| {
                let found = reply.iter().find(|item| {
                    item["siid"].as_u64() == Some(u64::from(prop.service))
                        && item["piid"].as_u64() == Some(u64::from(prop.id))
                })?;
                Some((name.clone(), found.get("value")?.clone()))
            })
            .collect();
        Ok(snapshot)
    }

    pub fn apply(&mut self, snapshot: Snapshot, name: &str, value: Value) -> Result<Snapshot> {
        self.write_property(&snapshot, name, &value)?;
        self.readback(snapshot, &[(name, value)])
    }

    pub fn set_power(&mut self, mut snapshot: Snapshot, power: bool) -> Result<Snapshot> {
        let value = json!(power);
        let start = Instant::now();
        self.write_property(&snapshot, "on", &value)?;
        snapshot.connection = Some((self.last_local, start.elapsed().as_millis()));
        snapshot.values.insert("on".into(), value);
        if let Some(saved) =
            cached(&self.directory).filter(|saved| saved.snapshot.device.id == snapshot.device.id)
        {
            self.save(saved.devices, snapshot.clone());
        }
        Ok(snapshot)
    }

    fn write_property(&mut self, snapshot: &Snapshot, name: &str, value: &Value) -> Result<()> {
        let property = snapshot.writable(name).ok_or("此灯具不支持这项调节。")?;
        let valid = if name == "on" {
            value.is_boolean()
        } else {
            value
                .as_u64()
                .and_then(|number| u32::try_from(number).ok())
                .is_some_and(|number| {
                    if property.choices.is_empty() {
                        (property.minimum..=property.maximum).contains(&number)
                            && (number - property.minimum).is_multiple_of(property.step.max(1))
                    } else {
                        property.choices.iter().any(|scene| scene.value == number)
                    }
                })
        };
        if !valid {
            return Err("数值超出灯具支持的范围。");
        }
        let params = [
            json!({"did":snapshot.device.id,"siid":property.service,"piid":property.id,"value":value}),
        ];
        self.send(&snapshot.device.id, "set", &params)?;
        Ok(())
    }

    pub fn send_batch(&mut self, snapshot: &Snapshot, changes: &[(&str, Value)]) -> Result<bool> {
        let mut params = Vec::with_capacity(changes.len());
        for (name, value) in changes {
            let property = snapshot.writable(name).ok_or("此灯具不支持该预设。")?;
            params.push(json!({"did":snapshot.device.id,"siid":property.service,"piid":property.id,"value":value}));
        }
        self.send(&snapshot.device.id, "set", &params)?;
        Ok(self.last_local)
    }

    pub fn readback(
        &mut self,
        mut snapshot: Snapshot,
        changes: &[(&str, Value)],
    ) -> Result<Snapshot> {
        for attempt in 0..6 {
            thread::sleep(Duration::from_millis(if attempt == 0 { 400 } else { 650 }));
            snapshot = self.read(snapshot)?;
            if changes.iter().all(|(name, value)| {
                let mode = match *name {
                    "color" => Some(1),
                    "color-temperature" => Some(2),
                    _ => None,
                };
                snapshot.values.get(*name) == Some(value)
                    && snapshot
                        .number("current-color-mode")
                        .zip(mode)
                        .is_none_or(|(actual, expected)| actual == expected)
            }) {
                return Ok(snapshot);
            }
        }
        Err("灯具没有确认更新，请刷新后重试。")
    }

    fn send(&mut self, id: &str, action: &str, params: &[Value]) -> Result<Vec<Value>> {
        let read = action == "get";
        let validate = |result: Value| -> Option<Vec<Value>> {
            let Value::Array(items) = result else {
                return None;
            };
            (items.len() == params.len()
                && params.iter().all(|param| {
                    items.iter().any(|item| {
                        item["siid"] == param["siid"]
                            && item["piid"] == param["piid"]
                            && match item["code"].as_i64() {
                                Some(0) => !read || item.get("value").is_some(),
                                Some(1) => !read,
                                _ => false,
                            }
                    })
                }))
            .then_some(items)
        };
        if let Some(result) = self
            .lan
            .send(id, &format!("{action}_properties"), params)
            .and_then(validate)
        {
            self.last_local = true;
            return Ok(result);
        }
        self.last_local = false;
        cloud::request(
            &self.directory,
            &format!("/miotspec/prop/{action}"),
            json!({"params":params}),
        )
        .and_then(|result| validate(result).ok_or("灯具未完整接受指令。"))
    }

    pub fn save(&self, devices: Vec<Device>, snapshot: Snapshot) {
        let Ok(data) = serde_json::to_vec(&Saved { devices, snapshot }) else {
            return;
        };
        let _ = write_atomic(&self.directory.join("state.json"), &data);
    }
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_default()
}

fn id(row: &Value) -> Option<u64> {
    row.as_u64().or_else(|| row.as_str()?.parse().ok())
}

fn properties(kind: &str) -> Result<BTreeMap<String, Property>> {
    let mut props = BTreeMap::new();
    if kind.is_empty() {
        return Ok(props);
    }
    let route = format!("/miot-spec-v2/instance?type={}", cloud::urlencode(kind));
    let response = cloud::get_public("miot-spec.org", &route)?;
    let data: Value =
        serde_json::from_slice(&response).map_err(|_| "米家返回了无效的设备规格。")?;
    let services = data["services"]
        .as_array()
        .ok_or("米家返回了无效的设备规格。")?;
    for service in services {
        if !text(service, "type").contains(":service:light:") {
            continue;
        }
        let siid = service["iid"].as_u64().unwrap_or_default() as u32;
        let Some(items) = service["properties"].as_array() else {
            continue;
        };
        for prop in items {
            let name = text(prop, "type").split(':').nth(3).unwrap_or_default();
            if !matches!(
                name,
                "on" | "brightness" | "color-temperature" | "color" | "mode" | "current-color-mode"
            ) {
                continue;
            }
            let ranges = &prop["value-range"];
            let values = &prop["value-list"];
            let has_access = |key: &str| {
                prop["access"]
                    .as_array()
                    .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some(key)))
            };
            let choices = values
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|value| {
                    Some(Scene {
                        value: value["value"].as_u64()?.try_into().ok()?,
                        name: scene_name(text(value, "description")).into(),
                    })
                })
                .collect();
            let range = |index, fallback| {
                ranges
                    .get(index)
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(fallback)
            };
            props.entry(name.into()).or_insert(Property {
                name: name.into(),
                service: siid,
                id: prop["iid"].as_u64().unwrap_or_default() as u32,
                readable: has_access("read"),
                writable: has_access("write"),
                minimum: range(0usize, 0),
                maximum: range(1usize, i32::MAX as u32),
                step: range(2usize, 1),
                choices,
            });
        }
    }
    Ok(props)
}

fn scene_name(name: &str) -> &str {
    match name {
        "None" => "自定义",
        "Lighting" => "明亮",
        "Leisure" => "休闲",
        "Warmth" => "温馨",
        "Sunset" => "落日",
        "Sky" => "晴空",
        "Peach" => "蜜桃",
        "Lavender" => "薰衣草",
        "Blues" => "蓝调",
        "Forest" => "森林",
        "Beach" => "海滩",
        "Snow Mountain" => "雪山",
        "Fireside" => "炉火",
        "Dawn" => "晨曦",
        "Meditation" => "冥想",
        "Aurora" => "极光",
        "Wave" => "海浪",
        "Illusion" => "幻境",
        "Sakura" => "樱花",
        "Firefly" => "萤火",
        "Moon Halo" => "月晕",
        "Autumn Leaves" => "秋叶",
        "Night Light" => "夜灯",
        "Sleep Aid" => "助眠",
        "Wake Up" => "唤醒",
        _ => name,
    }
}

fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().expect("lighting storage has a parent");
    fs::create_dir_all(parent)?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temp, data)?;
    fs::rename(temp, path)
}

fn protect(path: &Path, data: &mut [u8]) -> Result<()> {
    let failure = "无法保存米家登录信息。";
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into().map_err(|_| failure)?,
        pbData: data.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &input,
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|_| failure)?;
        if output.pbData.is_null() {
            return Err(failure);
        }
        let encrypted = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let result = write_atomic(path, encrypted).map_err(|_| failure);
        LocalFree(Some(HLOCAL(output.pbData.cast())));
        result
    }
}

fn unprotect(path: &Path) -> Option<Zeroizing<Vec<u8>>> {
    let mut encrypted = fs::read(path).ok()?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: encrypted.len().try_into().ok()?,
        pbData: encrypted.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .ok()?;
        if output.pbData.is_null() {
            return None;
        }
        let clear = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let data = Zeroizing::new(clear.to_vec());
        clear.zeroize();
        LocalFree(Some(HLOCAL(output.pbData.cast())));
        Some(data)
    }
}

pub fn diagnostic(write: bool) -> Value {
    let Some(directory) = directory() else {
        return json!({"passed":false});
    };
    let Some(saved) = cached(&directory) else {
        return json!({"passed":false,"error":"未找到已配对的灯具。"});
    };
    let mut client = Client::new(directory);
    let snapshot = match client.read(saved.snapshot) {
        Ok(snapshot) => snapshot,
        Err(error) => return json!({"passed":false,"error":error}),
    };
    if !write {
        return json!({"passed":true,"device_count":saved.devices.len(),"values":snapshot.values});
    }
    let Some(power) = snapshot.power().filter(|_| saved.devices.len() == 1) else {
        return json!({"passed":false,"error":"无法安全确定测试灯具的初始状态。"});
    };
    let mut checks = BTreeMap::new();
    let mut update = |name, value| client.apply(snapshot.clone(), name, value).is_ok();
    let verified = update("on", json!(!power));
    let on = if power {
        update("on", json!(true))
    } else {
        verified
    };
    if on {
        for (name, target) in [
            (
                "brightness",
                snapshot
                    .writable("brightness")
                    .zip(snapshot.number("brightness"))
                    .and_then(|(p, original)| {
                        [p.minimum.saturating_add(p.step.max(1)), p.minimum]
                            .into_iter()
                            .find(|&value| value != original && value <= p.maximum)
                    }),
            ),
            (
                "color-temperature",
                snapshot
                    .writable("color-temperature")
                    .zip(snapshot.number("color-temperature"))
                    .and_then(|(p, original)| {
                        [4000u32, 2700u32, p.minimum].into_iter().find(|&value| {
                            value != original
                                && (p.minimum..=p.maximum).contains(&value)
                                && (value - p.minimum).is_multiple_of(p.step.max(1))
                        })
                    }),
            ),
            (
                "color",
                snapshot
                    .writable("color")
                    .zip(snapshot.number("color"))
                    .and_then(|(p, original)| {
                        [0xA8BFFFu32, 0xBAA8FFu32, p.minimum]
                            .into_iter()
                            .find(|&value| {
                                value != original
                                    && (p.minimum..=p.maximum).contains(&value)
                                    && (value - p.minimum).is_multiple_of(p.step.max(1))
                            })
                    }),
            ),
            (
                "mode",
                snapshot
                    .writable("mode")
                    .zip(snapshot.number("mode"))
                    .and_then(|(p, original)| {
                        p.choices
                            .iter()
                            .find(|choice| choice.value != original)
                            .map(|choice| choice.value)
                    }),
            ),
        ] {
            if let Some(target) = target {
                checks.insert(name, update(name, json!(target)));
            }
        }
        let order = if snapshot.number("current-color-mode") == Some(2) {
            ["mode", "color", "color-temperature", "brightness"]
        } else {
            ["mode", "color-temperature", "color", "brightness"]
        };
        for name in order {
            if let Some(value) = snapshot
                .number(name)
                .filter(|_| snapshot.writable(name).is_some())
            {
                update(name, json!(value));
            }
        }
    }
    let restored = update("on", json!(power));
    let full_restored = client
        .read(snapshot.clone())
        .is_ok_and(|actual| actual.values == snapshot.values);
    json!({"passed":verified && restored && full_restored && checks.values().all(|&ok| ok),
        "power_confirmed":verified,"original_power_restored":restored,"original_settings_restored":full_restored,"property_changes":checks})
}

pub fn login_diagnostic(path: PathBuf) -> Value {
    let session = auth::Session::start(path);
    match session.replies.recv_timeout(Duration::from_secs(24)) {
        Ok(auth::Update::Code(image)) => {
            let valid = image.starts_with(b"\x89PNG\r\n\x1a\n")
                || image.starts_with(b"\xff\xd8\xff")
                || image.starts_with(b"GIF");
            json!({"passed":valid,"qr_image_received":valid})
        }
        Ok(auth::Update::Finished(Err(error))) => json!({"passed":false,"error":error}),
        _ => json!({"passed":false,"error":"未收到登录二维码。"}),
    }
}
