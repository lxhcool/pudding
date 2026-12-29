use std::{
    collections::HashSet,
    sync::mpsc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Devices::{
        Bluetooth::{
            BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice,
            GenericAttributeProfile::{GattSession, GattSessionStatus},
        },
        Enumeration::{DeviceInformation, DeviceInformationKind, DevicePairingResultStatus},
        Radios::{Radio, RadioAccessStatus, RadioKind, RadioState},
    },
    Foundation::IPropertyValue,
    Win32::{
        Foundation::{ERROR_SUCCESS, HANDLE, LPARAM, PROPERTYKEY, WPARAM},
        Media::{
            Audio::{Endpoints::IAudioEndpointVolume, *},
            KernelStreaming::{
                IKsControl, KSIDENTIFIER, KSIDENTIFIER_0, KSIDENTIFIER_0_0, KSPROPERTY_TYPE_GET,
            },
        },
        NetworkManagement::WiFi::*,
        System::{
            Com::{
                CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, STGM_READ,
                StructuredStorage::{PropVariantClear, PropVariantToGUID, PropVariantToString},
            },
            Registry::*,
            SystemInformation::GetSystemTimeAsFileTime,
        },
        UI::WindowsAndMessaging::{
            HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
        },
    },
    core::{
        GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, PWSTR, Result,
        interface, w,
    },
};
use windows_collections::IIterable;
use windows_future::AsyncStatus;
use zeroize::Zeroizing;

#[derive(Clone, Copy, PartialEq)]
pub struct Volume {
    pub level: f32,
    pub muted: bool,
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }
}

pub(crate) fn volume_endpoint() -> Result<IAudioEndpointVolume> {
    unsafe {
        enumerator()?
            .GetDefaultAudioEndpoint(eRender, eMultimedia)?
            .Activate(CLSCTX_INPROC_SERVER, None)
    }
}

pub fn read_volume() -> Result<Volume> {
    let endpoint = volume_endpoint()?;
    unsafe {
        Ok(Volume {
            level: endpoint.GetMasterVolumeLevelScalar()?,
            muted: endpoint.GetMute()?.as_bool(),
        })
    }
}

pub fn set_volume(level: f32) -> Result<()> {
    set_endpoint_volume(&volume_endpoint()?, level)
}

pub(crate) fn set_endpoint_volume(endpoint: &IAudioEndpointVolume, level: f32) -> Result<()> {
    unsafe { endpoint.SetMasterVolumeLevelScalar(level.clamp(0., 1.), std::ptr::null()) }
}

pub fn toggle_mute() -> Result<()> {
    let endpoint = volume_endpoint()?;
    unsafe { endpoint.SetMute(!endpoint.GetMute()?.as_bool(), std::ptr::null()) }
}

#[derive(Clone)]
pub struct AudioOutput {
    pub id: String,
    pub name: String,
    pub selected: bool,
}

const FRIENDLY: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

pub fn audio_outputs() -> Result<Vec<AudioOutput>> {
    let enumerator = enumerator()?;
    let current = current_audio(&enumerator);
    let mut outputs = Vec::new();
    unsafe {
        let collection = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for index in 0..collection.GetCount()? {
            let Ok(device) = collection.Item(index) else {
                continue;
            };
            let Ok(id) = device.GetId() else {
                continue;
            };
            let Some(id) = read_owned(id) else {
                continue;
            };
            let name = (|| -> Result<String> {
                let store = device.OpenPropertyStore(STGM_READ)?;
                let mut value = store.GetValue(&FRIENDLY)?;
                let mut buffer = [0u16; 512];
                let result = PropVariantToString(&value, &mut buffer);
                let _ = PropVariantClear(&mut value);
                result?;
                Ok(text(&buffer))
            })()
            .unwrap_or_else(|_| "音频设备".into());
            let selected = current.as_ref() == Some(&id);
            outputs.push(AudioOutput { id, name, selected });
        }
    }
    outputs.sort_by_cached_key(|device| device.name.to_lowercase());
    Ok(outputs)
}

fn current_audio(enumerator: &IMMDeviceEnumerator) -> Option<String> {
    unsafe {
        read_owned(
            enumerator
                .GetDefaultAudioEndpoint(eRender, eMultimedia)
                .ok()?
                .GetId()
                .ok()?,
        )
    }
}

unsafe fn read_owned(value: PWSTR) -> Option<String> {
    unsafe {
        let text = value.to_string().ok();
        CoTaskMemFree(Some(value.0.cast()));
        text
    }
}

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn get_mix_format(&self) -> HRESULT;
    fn get_device_format(&self) -> HRESULT;
    fn reset_device_format(&self) -> HRESULT;
    fn set_device_format(&self) -> HRESULT;
    fn get_processing_period(&self) -> HRESULT;
    fn set_processing_period(&self) -> HRESULT;
    fn get_share_mode(&self) -> HRESULT;
    fn set_share_mode(&self) -> HRESULT;
    fn get_property_value(&self) -> HRESULT;
    fn set_property_value(&self) -> HRESULT;
    fn set_default_endpoint(&self, endpoint: PCWSTR, role: i32) -> HRESULT;
}

pub fn select_audio(id: &str) -> Result<bool> {
    let device_id: Vec<_> = id.encode_utf16().chain([0]).collect();
    let enumerator = enumerator()?;
    unsafe {
        let device = enumerator.GetDevice(PCWSTR(device_id.as_ptr()))?;
        if device.GetState()?.0 & DEVICE_STATE_ACTIVE.0 == 0 {
            return Ok(false);
        }
        if current_audio(&enumerator).as_deref() == Some(id) {
            return Ok(true);
        }
        let clsid = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
        let policy: IPolicyConfig = CoCreateInstance(&clsid, None, CLSCTX_INPROC_SERVER)?;
        policy
            .set_default_endpoint(PCWSTR(device_id.as_ptr()), eMultimedia.0)
            .ok()?;
    }
    for _ in 0..8 {
        if current_audio(&enumerator).as_deref() == Some(id) {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Ok(false)
}

#[derive(Clone, Copy, Default)]
pub struct Radios {
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
}

pub fn radios() -> Result<Radios> {
    let mut output = Radios::default();
    for radio in Radio::GetRadiosAsync()?.join()? {
        let is_on = match radio.State()? {
            RadioState::On => Some(true),
            RadioState::Off => Some(false),
            _ => None,
        };
        if let Some(is_on) = is_on {
            let target = match radio.Kind()? {
                RadioKind::WiFi => &mut output.wifi,
                RadioKind::Bluetooth => &mut output.bluetooth,
                _ => continue,
            };
            *target = Some(target.unwrap_or_default() || is_on);
        }
    }
    Ok(output)
}

pub fn set_radio(kind: RadioKind, enabled: bool, access: RadioAccessStatus) -> Result<bool> {
    if access != RadioAccessStatus::Allowed {
        return Ok(false);
    }
    let state = if enabled {
        RadioState::On
    } else {
        RadioState::Off
    };
    let mut changed = false;
    for radio in Radio::GetRadiosAsync()?.join()? {
        if radio.Kind()? == kind && matches!(radio.State()?, RadioState::On | RadioState::Off) {
            changed |= radio.SetStateAsync(state)?.join()? == RadioAccessStatus::Allowed;
        }
    }
    Ok(changed)
}

#[derive(Clone)]
pub struct Wifi {
    pub name: String,
    pub profile: String,
    pub adapter: GUID,
    pub encrypted: bool,
    pub connected: bool,
    pub quality: u32,
    ssid: DOT11_SSID,
    connectable: bool,
    authentication: i32,
    cipher: i32,
}

impl Wifi {
    pub fn needs_password(&self) -> bool {
        self.encrypted && self.profile.is_empty() && !self.connected
    }

    pub fn can_connect(&self) -> bool {
        self.connected
            || self.connectable && (!self.profile.is_empty() || self.security().is_some())
    }

    fn security(&self) -> Option<(&'static str, &'static str)> {
        match (self.authentication, self.cipher, self.encrypted) {
            (1, 0, false) => Some(("open", "none")),
            (4, 2, true) => Some(("WPAPSK", "TKIP")),
            (4, 4, true) => Some(("WPAPSK", "AES")),
            (7, 2, true) => Some(("WPA2PSK", "TKIP")),
            (7, 4, true) => Some(("WPA2PSK", "AES")),
            (9, 4, true) => Some(("WPA3SAE", "AES")),
            _ => None,
        }
    }

    fn ssid_bytes(&self) -> &[u8] {
        &self.ssid.ucSSID[..self.ssid.uSSIDLength as usize]
    }

    fn temporary_profile(&self, password: &[u8]) -> Option<(String, Zeroizing<String>)> {
        let (authentication, cipher) = self.security()?;
        let raw = self.authentication != 9
            && password.len() == 64
            && password.iter().all(u8::is_ascii_hexdigit);
        if self.encrypted
            && !raw
            && (!(8..=63).contains(&password.len())
                || !password.iter().all(|b| (b' '..=b'~').contains(b)))
        {
            return None;
        }
        let hex = self
            .ssid_bytes()
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<String>();
        let name = if self.name.trim().is_empty() || self.name.chars().any(char::is_control) {
            hex.clone()
        } else {
            self.name.clone()
        };
        let mut document = Zeroizing::new(format!(
            "<WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{}</name><SSIDConfig><SSID><hex>{hex}</hex></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>manual</connectionMode><MSM><security><authEncryption><authentication>{authentication}</authentication><encryption>{cipher}</encryption><useOneX>false</useOneX></authEncryption>",
            xml(&name).as_str()
        ));
        if self.encrypted {
            let escaped = xml(std::str::from_utf8(password).ok()?);
            let key_type = if raw { "networkKey" } else { "passPhrase" };
            document.push_str("<sharedKey><keyType>");
            document.push_str(key_type);
            document.push_str("</keyType><protected>false</protected><keyMaterial>");
            document.push_str(&escaped);
            document.push_str("</keyMaterial></sharedKey>");
        }
        document.push_str("</security></MSM></WLANProfile>");
        Some((name, document))
    }
}

fn xml(text: &str) -> Zeroizing<String> {
    let mut output = Zeroizing::new(String::with_capacity(text.len()));
    for ch in text.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&apos;"),
            _ => output.push(ch),
        }
    }
    output
}

struct Wlan(HANDLE);
struct WlanBuffer<T>(*mut T);
impl Wlan {
    fn open() -> Option<Self> {
        let mut version = 0;
        let mut handle = HANDLE::default();
        (unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) } == 0).then_some(Self(handle))
    }
}
impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.0, None);
        }
    }
}
impl<T> Drop for WlanBuffer<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WlanFreeMemory(self.0.cast()) };
        }
    }
}

pub fn wifi() -> Vec<Wifi> {
    wifi_rows(true)
}

pub fn connected_wifi() -> Option<String> {
    wifi_rows(false)
        .into_iter()
        .find(|network| network.connected)
        .map(|network| network.name)
}

fn wifi_rows(scan: bool) -> Vec<Wifi> {
    let Some(client) = Wlan::open() else {
        return Vec::new();
    };
    let mut interfaces = WlanBuffer::<WLAN_INTERFACE_INFO_LIST>(std::ptr::null_mut());
    let mut output = Vec::new();
    unsafe {
        if WlanEnumInterfaces(client.0, None, &mut interfaces.0) != 0 || interfaces.0.is_null() {
            return output;
        }
        let count = (*interfaces.0).dwNumberOfItems.min(64) as usize;
        let items = std::ptr::addr_of!((*interfaces.0).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>();
        for adapter in std::slice::from_raw_parts(items, count) {
            if scan {
                let _ = wifi_event(
                    &client,
                    adapter.InterfaceGuid,
                    None,
                    Duration::from_secs(5),
                    || WlanScan(client.0, &adapter.InterfaceGuid, None, None, None),
                );
            }
            let mut networks = WlanBuffer::<WLAN_AVAILABLE_NETWORK_LIST>(std::ptr::null_mut());
            if WlanGetAvailableNetworkList(
                client.0,
                &adapter.InterfaceGuid,
                0,
                None,
                &mut networks.0,
            ) != 0
                || networks.0.is_null()
            {
                continue;
            }
            let count = (*networks.0).dwNumberOfItems.min(2048) as usize;
            let items = std::ptr::addr_of!((*networks.0).Network).cast::<WLAN_AVAILABLE_NETWORK>();
            for network in std::slice::from_raw_parts(items, count) {
                let ssid = network.dot11Ssid;
                if network.dot11BssType != dot11_BSS_type_infrastructure
                    || !(1..=32).contains(&ssid.uSSIDLength)
                {
                    continue;
                }
                let name =
                    String::from_utf8_lossy(&ssid.ucSSID[..ssid.uSSIDLength as usize]).into_owned();
                output.push(Wifi {
                    name,
                    profile: text(&network.strProfileName),
                    adapter: adapter.InterfaceGuid,
                    encrypted: network.bSecurityEnabled.as_bool(),
                    connected: network.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
                    quality: network.wlanSignalQuality,
                    ssid,
                    connectable: network.bNetworkConnectable.as_bool(),
                    authentication: network.dot11DefaultAuthAlgorithm.0,
                    cipher: network.dot11DefaultCipherAlgorithm.0,
                });
            }
        }
    }
    output.sort_by_key(|row| {
        (
            std::cmp::Reverse(row.connected),
            std::cmp::Reverse(!row.profile.is_empty()),
            std::cmp::Reverse(row.connectable),
            std::cmp::Reverse(row.quality),
        )
    });
    let mut seen = HashSet::new();
    output
        .retain(|row| seen.insert((row.ssid_bytes().to_vec(), row.authentication, row.encrypted)));
    output.sort_by_cached_key(|row| {
        (
            !row.connected,
            std::cmp::Reverse(row.quality),
            row.name.to_lowercase(),
        )
    });
    output
}

enum WifiWait<'a> {
    Connect(&'a str),
    Disconnect,
}

fn wifi_event(
    client: &Wlan,
    adapter: GUID,
    wait: Option<WifiWait<'_>>,
    timeout: Duration,
    start: impl FnOnce() -> u32,
) -> bool {
    struct Context<'a> {
        adapter: GUID,
        wait: Option<WifiWait<'a>>,
        completed: mpsc::SyncSender<bool>,
    }
    unsafe extern "system" fn callback(
        data: *mut L2_NOTIFICATION_DATA,
        context: *mut std::ffi::c_void,
    ) {
        let (Some(data), Some(context)) = (unsafe { data.as_ref() }, unsafe {
            context.cast::<Context>().as_ref()
        }) else {
            return;
        };
        if data.InterfaceGuid != context.adapter
            || data.NotificationSource != WLAN_NOTIFICATION_SOURCE_ACM
        {
            return;
        }
        let code = WLAN_NOTIFICATION_ACM(data.NotificationCode as i32);
        let success = match &context.wait {
            Some(WifiWait::Connect(profile))
                if code == wlan_notification_acm_connection_complete =>
            {
                if (data.dwDataSize as usize)
                    < std::mem::offset_of!(WLAN_CONNECTION_NOTIFICATION_DATA, strProfileXml)
                {
                    return;
                }
                let result = data.pData.cast::<WLAN_CONNECTION_NOTIFICATION_DATA>();
                if result.is_null() || text(unsafe { &(*result).strProfileName }) != *profile {
                    return;
                }
                unsafe { (*result).wlanReasonCode == 0 }
            }
            Some(WifiWait::Disconnect) if code == wlan_notification_acm_disconnected => true,
            None if code == wlan_notification_acm_scan_complete => true,
            None if code == wlan_notification_acm_scan_fail => false,
            _ => return,
        };
        let _ = context.completed.try_send(success);
    }
    let (completed, result) = mpsc::sync_channel(1);
    let context = Context {
        adapter,
        wait,
        completed,
    };
    unsafe {
        if WlanRegisterNotification(
            client.0,
            WLAN_NOTIFICATION_SOURCE_ACM,
            false,
            Some(callback),
            Some((&context as *const Context).cast()),
            None,
            None,
        ) != 0
        {
            return false;
        }
        let success = start() == 0 && result.recv_timeout(timeout).unwrap_or(false);
        WlanRegisterNotification(
            client.0,
            WLAN_NOTIFICATION_SOURCE_NONE,
            false,
            None,
            None,
            None,
            None,
        );
        success
    }
}

pub fn toggle_wifi(network: &Wifi, password: &[u8]) -> bool {
    let Some(client) = Wlan::open() else {
        return false;
    };
    if network.connected {
        return wifi_event(
            &client,
            network.adapter,
            Some(WifiWait::Disconnect),
            Duration::from_secs(10),
            || unsafe { WlanDisconnect(client.0, &network.adapter, None) },
        );
    }
    if !network.can_connect() {
        return false;
    }
    let temporary = network.profile.is_empty();
    let (name, profile) = if temporary {
        let Some((name, profile)) = network.temporary_profile(password) else {
            return false;
        };
        (name, profile)
    } else {
        (
            network.profile.clone(),
            Zeroizing::new(network.profile.clone()),
        )
    };
    let profile = Zeroizing::new(profile.encode_utf16().chain([0]).collect::<Vec<_>>());
    let parameters = WLAN_CONNECTION_PARAMETERS {
        wlanConnectionMode: if temporary {
            wlan_connection_mode_temporary_profile
        } else {
            wlan_connection_mode_profile
        },
        strProfile: PCWSTR(profile.as_ptr()),
        dot11BssType: dot11_BSS_type_infrastructure,
        ..Default::default()
    };
    wifi_event(
        &client,
        network.adapter,
        Some(WifiWait::Connect(&name)),
        Duration::from_secs(24),
        || unsafe { WlanConnect(client.0, &network.adapter, &parameters, None) },
    )
}

pub fn verify_saved_wifi() -> serde_json::Value {
    use serde_json::json;
    let networks = wifi();
    let Some(mut original) = networks
        .iter()
        .find(|row| row.connected && !row.profile.is_empty())
        .cloned()
    else {
        return json!({"passed":false,"reason":"未找到当前正在使用的已保存 Wi-Fi 配置。"});
    };
    let alternate = networks.iter().find(|row| {
        row.adapter == original.adapter
            && !row.connected
            && !row.profile.is_empty()
            && row.can_connect()
    });
    let connected = |saved: &Wifi| {
        wifi_rows(false).into_iter().any(|row| {
            row.connected
                && row.adapter == saved.adapter
                && row.profile == saved.profile
                && row.ssid_bytes() == saved.ssid_bytes()
        })
    };
    let disconnected = if alternate.is_none() {
        toggle_wifi(&original, &[]) && !connected(&original)
    } else {
        false
    };
    original.connected = false;
    let target = alternate.unwrap_or(&original);
    let tested = if alternate.is_some() || disconnected {
        toggle_wifi(target, &[]) && connected(target)
    } else {
        false
    };
    let restored = connected(&original)
        || (0..2).any(|_| {
            let _ = toggle_wifi(&original, &[]);
            connected(&original)
        });
    json!({"passed":tested&&restored,"switched_network":alternate.is_some(),
        "original_disconnected":disconnected,"connected_through_dock":tested,"original_restored":restored})
}

#[derive(Clone)]
pub struct Bluetooth {
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    pub id: HSTRING,
    device: DeviceInformation,
    container: GUID,
    low_energy: bool,
}

pub fn bluetooth() -> Vec<Bluetooth> {
    const CONNECTED: &str = "System.Devices.Aep.IsConnected";
    const CONTAINER: &str = "System.Devices.Aep.ContainerId";
    let mut output = Vec::new();
    let scans = [
        BluetoothDevice::GetDeviceSelector(),
        BluetoothLEDevice::GetDeviceSelector(),
    ]
    .into_iter()
    .enumerate()
    .filter_map(|(index, selector)| {
        let properties: IIterable<HSTRING> = vec![
            CONNECTED.into(),
            CONTAINER.into(),
            "System.Devices.Aep.CanPair".into(),
        ]
        .into();
        let scan = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
            &selector.ok()?,
            &properties,
            DeviceInformationKind::AssociationEndpoint,
        )
        .ok()?;
        Some((index == 1, scan))
    })
    .collect::<Vec<_>>();
    let deadline = Instant::now() + Duration::from_secs(10);
    for (low_energy, scan) in scans {
        while Instant::now() < deadline && scan.Status().ok() == Some(AsyncStatus::Started) {
            thread::sleep(Duration::from_millis(50));
        }
        if scan.Status().ok() != Some(AsyncStatus::Completed) {
            let _ = scan.Cancel();
            continue;
        }
        if let Ok(devices) = scan.GetResults() {
            for device in devices {
                let name = device
                    .Name()
                    .map(|name| name.to_string_lossy())
                    .unwrap_or_default();
                let Some(pairing) = device.Pairing().ok() else {
                    continue;
                };
                let paired = pairing.IsPaired().unwrap_or(false);
                if name.trim().is_empty() || !(paired || pairing.CanPair().unwrap_or(false)) {
                    continue;
                }
                let Ok(id) = device.Id() else {
                    continue;
                };
                let properties = device.Properties().ok();
                let property = |name: &str| {
                    properties
                        .as_ref()?
                        .Lookup(&HSTRING::from(name))
                        .ok()?
                        .cast::<IPropertyValue>()
                        .ok()
                };
                let connected = property(CONNECTED)
                    .and_then(|value| value.GetBoolean().ok())
                    .unwrap_or(false);
                let container = property(CONTAINER)
                    .and_then(|value| value.GetGuid().ok())
                    .unwrap_or_default();
                output.push(Bluetooth {
                    name,
                    paired,
                    connected,
                    id,
                    device,
                    container,
                    low_energy,
                });
            }
        }
    }
    output.sort_by_cached_key(|device| {
        (
            !device.connected,
            !device.paired,
            device.low_energy,
            device.name.to_lowercase(),
        )
    });
    let mut seen_id = HashSet::new();
    let mut seen_container = HashSet::new();
    output.retain(|device| {
        if device.container == GUID::zeroed() {
            seen_id.insert(device.id.clone())
        } else {
            seen_container.insert(device.container)
        }
    });
    output.sort_by_cached_key(|device| {
        (
            !device.connected,
            !device.paired,
            device.name.to_lowercase(),
        )
    });
    output
}

pub struct LowEnergySession(pub GattSession);
impl Drop for LowEnergySession {
    fn drop(&mut self) {
        let _ = self.0.SetMaintainConnection(false);
        let _ = self.0.Close();
    }
}

pub fn connect_bluetooth(entry: &Bluetooth) -> Result<(&'static str, Option<LowEnergySession>)> {
    if !entry.paired {
        match entry.device.Pairing()?.PairAsync()?.join()?.Status()? {
            DevicePairingResultStatus::Paired | DevicePairingResultStatus::AlreadyPaired => {}
            DevicePairingResultStatus::PairingCanceled => return Ok(("已取消配对。", None)),
            _ => return Ok(("配对未完成，请确认设备仍在配对模式。", None)),
        }
    }
    if entry.low_energy {
        let device = BluetoothLEDevice::FromIdAsync(&entry.id)?.join()?;
        if device.ConnectionStatus()? == BluetoothConnectionStatus::Connected {
            return Ok(("已连接。", None));
        }
        let deadline = Instant::now() + Duration::from_secs(12);
        let request = GattSession::FromDeviceIdAsync(&device.BluetoothDeviceId()?)?;
        while request.Status()? == AsyncStatus::Started && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(100));
        }
        if request.Status()? != AsyncStatus::Completed {
            let _ = request.Cancel();
            return Ok(("设备未响应连接请求。", None));
        }
        let session = LowEnergySession(request.GetResults()?);
        if !session.0.CanMaintainConnection()? {
            return Ok(("已配对，此设备需在设备端发起连接。", None));
        }
        session.0.SetMaintainConnection(true)?;
        while Instant::now() < deadline {
            if session.0.SessionStatus()? == GattSessionStatus::Active {
                return Ok(("已连接。", Some(session)));
            }
            thread::sleep(Duration::from_millis(250));
        }
        return Ok(("设备未响应连接请求。", None));
    }
    let classic = BluetoothDevice::FromIdAsync(&entry.id)?.join()?;
    if classic.ConnectionStatus()? == BluetoothConnectionStatus::Connected {
        return Ok(("已连接。", None));
    }
    if !request_classic_audio(entry.container).unwrap_or(false) {
        return Ok(("设备已配对。请在设备端唤醒并发起连接。", None));
    }
    for _ in 0..20 {
        thread::sleep(Duration::from_millis(500));
        if classic.ConnectionStatus()? == BluetoothConnectionStatus::Connected {
            return Ok(("已连接。", None));
        }
    }
    Ok(("已请求连接，设备还未响应。", None))
}

fn request_classic_audio(container: GUID) -> Result<bool> {
    if container == GUID::zeroed() {
        return Ok(false);
    }
    let enumerator = enumerator()?;
    let endpoints = unsafe {
        enumerator.EnumAudioEndpoints(
            eRender,
            DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0),
        )?
    };
    let key = PROPERTYKEY {
        fmtid: GUID::from_u128(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c),
        pid: 2,
    };
    for index in 0..unsafe { endpoints.GetCount()? } {
        let action = || -> Result<bool> {
            let endpoint = unsafe { endpoints.Item(index)? };
            let store = unsafe { endpoint.OpenPropertyStore(STGM_READ)? };
            let mut value = unsafe { store.GetValue(&key)? };
            let id = unsafe { PropVariantToGUID(&value) };
            let _ = unsafe { PropVariantClear(&mut value) };
            if id.ok() != Some(container) {
                return Ok(false);
            }
            let topology = unsafe { endpoint.Activate::<IDeviceTopology>(CLSCTX_ALL, None)? };
            let connector = unsafe { topology.GetConnector(0)? };
            let id = unsafe { connector.GetDeviceIdConnectedTo()? };
            let adapter = unsafe { enumerator.GetDevice(PCWSTR(id.0)) };
            unsafe { CoTaskMemFree(Some(id.0.cast())) };
            let control = unsafe { adapter?.Activate::<IKsControl>(CLSCTX_ALL, None)? };
            let property = KSIDENTIFIER {
                Anonymous: KSIDENTIFIER_0 {
                    Anonymous: KSIDENTIFIER_0_0 {
                        Set: GUID::from_u128(0x7fa06c40_b8f6_4c7e_8556_e8c33a12e54d),
                        Id: 0,
                        Flags: KSPROPERTY_TYPE_GET,
                    },
                },
            };
            unsafe {
                control.KsProperty(
                    &property,
                    size_of::<KSIDENTIFIER>() as u32,
                    std::ptr::null_mut(),
                    0,
                    &mut 0,
                )?;
            }
            Ok(true)
        };
        if action().unwrap_or(false) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn text(buffer: &[u16]) -> String {
    String::from_utf16_lossy(
        &buffer[..buffer
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(buffer.len())],
    )
}

const NIGHT_KEY: PCWSTR = w!(
    "Software\\Microsoft\\Windows\\CurrentVersion\\CloudStore\\Store\\DefaultAccount\\Current\\default$windows.data.bluelightreduction.bluelightreductionstate\\windows.data.bluelightreduction.bluelightreductionstate"
);
const ENVELOPE: &[u8] = &[0x43, 0x42, 1, 0, 0x0a, 2, 1, 0, 0x2a, 6];
const PAYLOAD: &[u8] = &[0x2a, 0x2b, 0x0e];
const HEADER: &[u8] = &[0x43, 0x42, 1, 0];
const END: &[u8] = &[0, 0, 0];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Night {
    enabled: bool,
    usable: Option<bool>,
    timestamp: u64,
}

fn decode(data: &[u8]) -> Option<Night> {
    let mut data = data.strip_prefix(ENVELOPE)?;
    let timestamp = vint(&mut data)?;
    if timestamp > i64::MAX as u64 - 2 {
        return None;
    }
    let mut body = data.strip_prefix(PAYLOAD)?;
    let size = vint(&mut body)?;
    let body = body.strip_suffix(END)?;
    if body.len() as u64 != size {
        return None;
    }
    let mut body = body.strip_prefix(HEADER)?;
    let enabled = take(&mut body, &[0x10, 0]);
    if take(&mut body, &[0xd0, 10]) && !matches!(vint(&mut body)?, 0 | 2) {
        return None;
    }
    if take(&mut body, &[0xc6, 20]) {
        vint(&mut body)?;
    }
    let usable = if take(&mut body, &[0xc2, 30]) {
        let (&value, rest) = body.split_first()?;
        body = rest;
        if value > 1 {
            return None;
        }
        Some(value == 1)
    } else {
        None
    };
    (body == [0]).then_some(Night {
        enabled,
        usable,
        timestamp,
    })
}

fn encode(state: Night, enabled: bool, unix_seconds: u64, file_time: u64) -> Vec<u8> {
    let mut body = HEADER.to_vec();
    if enabled {
        body.extend_from_slice(&[0x10, 0]);
    }
    body.extend_from_slice(&[0xd0, 10, 2, 0xc6, 20]);
    write_vint(&mut body, file_time);
    if let Some(usable) = state.usable {
        body.extend_from_slice(&[0xc2, 30, u8::from(usable)]);
    }
    body.push(0);
    let mut data = ENVELOPE.to_vec();
    write_vint(&mut data, unix_seconds.max(state.timestamp + 2));
    data.extend_from_slice(PAYLOAD);
    write_vint(&mut data, body.len() as u64);
    data.extend_from_slice(&body);
    data.extend_from_slice(END);
    data
}

fn take(data: &mut &[u8], prefix: &[u8]) -> bool {
    if let Some(rest) = data.strip_prefix(prefix) {
        *data = rest;
        true
    } else {
        false
    }
}

fn vint(data: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for shift in (0..=63).step_by(7) {
        let (&byte, rest) = data.split_first()?;
        *data = rest;
        if shift == 63 && byte > 1 {
            return None;
        }
        n |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return Some(n);
        }
    }
    None
}

fn write_vint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 128 {
        out.push((n as u8 & 127) | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

fn night_state() -> Option<Night> {
    let mut buffer = [0u8; 256];
    let mut len = buffer.len() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            NIGHT_KEY,
            w!("Data"),
            RRF_RT_REG_BINARY,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    (result == ERROR_SUCCESS)
        .then(|| decode(&buffer[..len as usize]))
        .flatten()
}

pub fn night_light() -> Option<bool> {
    night_state()
        .filter(|state| state.usable != Some(false))
        .map(|state| state.enabled)
}

pub fn set_night_light(enabled: bool) -> bool {
    let Some(state) = night_state().filter(|state| state.usable != Some(false)) else {
        return false;
    };
    if enabled == state.enabled {
        return true;
    }
    let time = unsafe { GetSystemTimeAsFileTime() };
    let file_time = (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let bytes = encode(state, enabled, seconds, file_time);
    let mut key = HKEY::default();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, NIGHT_KEY, None, KEY_SET_VALUE, &mut key)
            != ERROR_SUCCESS
        {
            return false;
        }
        let result = RegSetValueExW(key, w!("Data"), None, REG_BINARY, Some(&bytes));
        let _ = RegCloseKey(key);
        result == ERROR_SUCCESS && night_light() == Some(enabled)
    }
}

const PERSONALIZE_KEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

pub fn system_dark_mode() -> Option<bool> {
    let mut light = 1u32;
    let mut len = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PERSONALIZE_KEY,
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut light as *mut u32).cast()),
            Some(&mut len),
        )
    };
    (status == ERROR_SUCCESS).then_some(light == 0)
}

pub fn set_system_dark_mode(dark: bool) -> bool {
    let value: u32 = u32::from(!dark);
    let bytes = value.to_le_bytes();
    let mut key = HKEY::default();
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PERSONALIZE_KEY,
            None,
            KEY_SET_VALUE,
            &mut key,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let r1 = RegSetValueExW(
            key,
            w!("AppsUseLightTheme"),
            None,
            REG_DWORD,
            Some(&bytes),
        );
        let r2 = RegSetValueExW(
            key,
            w!("SystemUsesLightTheme"),
            None,
            REG_DWORD,
            Some(&bytes),
        );
        let _ = RegCloseKey(key);
        if r1 != ERROR_SUCCESS && r2 != ERROR_SUCCESS {
            return false;
        }
        let param = w!("ImmersiveColorSet");
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(param.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        );
        system_dark_mode() == Some(dark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_wifi_profile_preserves_raw_ssid_and_escapes_the_key() {
        let mut ssid = DOT11_SSID {
            uSSIDLength: 3,
            ..Default::default()
        };
        ssid.ucSSID[..3].copy_from_slice(b"A<&");
        let mut network = Wifi {
            name: "A<&".into(),
            profile: String::new(),
            adapter: GUID::zeroed(),
            encrypted: true,
            connected: false,
            quality: 100,
            ssid,
            connectable: true,
            authentication: 7,
            cipher: 4,
        };
        let (_, xml) = network.temporary_profile(b"pass<&>!").unwrap();
        assert!(xml.contains("<name>A&lt;&amp;</name>"));
        assert!(xml.contains("<hex>413C26</hex>"));
        assert!(xml.contains("<keyMaterial>pass&lt;&amp;&gt;!</keyMaterial>"));
        let hex = [b'f'; 64];
        assert!(
            network
                .temporary_profile(&hex)
                .unwrap()
                .1
                .contains("<keyType>networkKey</keyType>")
        );
        network.authentication = 9;
        assert!(network.temporary_profile(&hex).is_none());
        assert!(network.temporary_profile(b"1234567").is_none());
    }

    #[test]
    fn changes_only_supported_night_light_state() {
        let initial = Night {
            enabled: false,
            usable: Some(true),
            timestamp: 400,
        };
        let bytes = encode(initial, true, 390, 150);
        assert_eq!(
            decode(&bytes),
            Some(Night {
                enabled: true,
                usable: Some(true),
                timestamp: 402
            })
        );
        assert_eq!(decode(&bytes[..bytes.len() - 1]), None);
    }
}
