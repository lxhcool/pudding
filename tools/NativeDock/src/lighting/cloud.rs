use super::{Result, unprotect};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use flate2::read::GzDecoder;
use serde::Deserialize;
use serde_json::Value;
use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::{
    ffi::c_void,
    io::Read,
    path::Path,
    ptr,
    time::{SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::{
        Networking::WinHttp::*,
        Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom},
    },
    core::{HSTRING, PCWSTR, w},
};
use zeroize::{Zeroize, Zeroizing};

const FAILED: &str = "无法读取米家灯具，请确认灯具在线。";
const ACCOUNT: &str = "米家登录已过期，请重新扫码连接。";
const LIMIT: usize = 1 << 20;

pub fn urlencode(value: &str) -> String {
    let mut encoded = String::new();
    append_encoded(&mut encoded, value);
    encoded
}

fn append_encoded(encoded: &mut String, value: &str) {
    const HEX: &[u8] = b"0123456789ABCDEF";
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push(HEX[(byte >> 4) as usize] as char);
            encoded.push(HEX[(byte & 15) as usize] as char);
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    ssecurity: String,
    c_user_id: String,
    device_id: String,
    service_token: String,
    ua: String,
}

impl Drop for Account {
    fn drop(&mut self) {
        self.ssecurity.zeroize();
        self.c_user_id.zeroize();
        self.device_id.zeroize();
        self.service_token.zeroize();
        self.ua.zeroize();
    }
}

pub fn request(directory: &Path, path: &str, data: Value) -> Result<Value> {
    let result = request_once(directory, path, &data);
    if matches!(result, Err(ACCOUNT)) && super::auth::refresh(directory).is_ok() {
        return request_once(directory, path, &data);
    }
    result
}

fn request_once(directory: &Path, path: &str, data: &Value) -> Result<Value> {
    let clear = unprotect(&directory.join("account.dat")).ok_or(ACCOUNT)?;
    let account: Account = serde_json::from_slice(&clear).map_err(|_| ACCOUNT)?;
    let mut nonce = [0; 12];
    unsafe { BCryptGenRandom(None, &mut nonce, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .map_err(|_| FAILED)?;
    let minutes = (SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| FAILED)?
        .as_secs()
        / 60) as u32;
    nonce[8..].copy_from_slice(&minutes.to_be_bytes());
    let secret = Zeroizing::new(BASE64.decode(&account.ssecurity).map_err(|_| ACCOUNT)?);
    let mut digest = Sha256::new();
    digest.update(secret.as_slice());
    digest.update(nonce);
    let key: Zeroizing<[u8; 32]> = Zeroizing::new(digest.finalize().into());
    let mut fields = [("data", data.to_string()), ("rc4_hash__", String::new())];
    fields[1].1 = signature(path, &key[..], &fields[..1]);
    for (_, field) in &mut fields {
        *field = BASE64.encode(rc4(&key[..], field.as_bytes()));
    }
    let signature = signature(path, &key[..], &fields);
    let fields = fields.into_iter().chain([
        ("signature", signature),
        ("ssecurity", account.ssecurity.clone()),
        ("_nonce", BASE64.encode(nonce)),
    ]);
    let mut form = Zeroizing::new(String::new());
    for (name, value) in fields {
        let value = Zeroizing::new(value);
        if !form.is_empty() {
            form.push('&');
        }
        form.push_str(name);
        form.push('=');
        append_encoded(&mut form, &value);
    }
    let body = post(&account, path, &form)?;
    let mut parsed: Value = match serde_json::from_slice(&body) {
        Ok(json) => json,
        Err(_) => {
            let mut data = rc4(
                &key[..],
                &BASE64.decode(body.trim_ascii()).map_err(|_| FAILED)?,
            );
            if data.starts_with(&[0x1f, 0x8b]) {
                let mut plain = Vec::new();
                GzDecoder::new(data.as_slice())
                    .take((LIMIT + 1) as u64)
                    .read_to_end(&mut plain)
                    .map_err(|_| FAILED)?;
                if plain.len() > LIMIT {
                    return Err(FAILED);
                }
                data = plain;
            }
            serde_json::from_slice(&data).map_err(|_| FAILED)?
        }
    };
    match parsed["code"].as_i64().unwrap_or(0) {
        0 => parsed
            .as_object_mut()
            .and_then(|row| row.remove("result"))
            .ok_or(FAILED),
        -10000 | -3 | 401 | -10001 => Err(ACCOUNT),
        _ => Err(FAILED),
    }
}

fn signature(path: &str, key: &[u8], fields: &[(&str, String)]) -> String {
    let encoded = Zeroizing::new(BASE64.encode(key));
    let mut hash = Sha1::new();
    hash.update(b"POST&");
    hash.update(path);
    for (name, value) in fields {
        hash.update(b"&");
        hash.update(name);
        hash.update(b"=");
        hash.update(value);
    }
    hash.update(b"&");
    hash.update(encoded.as_bytes());
    BASE64.encode(hash.finalize())
}

fn rc4(key: &[u8], bytes: &[u8]) -> Vec<u8> {
    let mut state = Zeroizing::new(std::array::from_fn::<_, 256, _>(|i| i as u8));
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(state[i]).wrapping_add(key[i % key.len()]);
        state.swap(i, j as usize);
    }
    let mut i = 0u8;
    j = 0;
    let mut next = || {
        i = i.wrapping_add(1);
        j = j.wrapping_add(state[i as usize]);
        state.swap(i as usize, j as usize);
        state[state[i as usize].wrapping_add(state[j as usize]) as usize]
    };
    for _ in 0..1024 {
        next();
    }
    bytes.iter().map(|byte| byte ^ next()).collect()
}

struct Internet(*mut c_void);
impl Internet {
    fn new(handle: *mut c_void) -> Result<Self> {
        if handle.is_null() {
            Err(FAILED)
        } else {
            Ok(Self(handle))
        }
    }
}

pub fn get_public(host: &str, route: &str) -> Result<Vec<u8>> {
    let client = Http::new("Pudding")?;
    let result = client.get(host, route, "", 6500)?;
    if result.status == 200 {
        Ok(result.body)
    } else {
        Err(FAILED)
    }
}

pub(super) struct Http(Internet);

pub(super) struct Response {
    pub status: u32,
    pub body: Vec<u8>,
    pub location: Option<String>,
    pub cookies: Vec<String>,
}

impl Http {
    pub fn new(agent: &str) -> Result<Self> {
        let agent = HSTRING::from(agent);
        let null = PCWSTR::null();
        let session = unsafe {
            Internet::new(WinHttpOpen(
                &agent,
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null,
                null,
                0,
            ))?
        };
        Ok(Self(session))
    }

    pub fn get(
        &self,
        host: &str,
        route: &str,
        headers: &str,
        receive_timeout: i32,
    ) -> Result<Response> {
        let host = HSTRING::from(host);
        let route = HSTRING::from(route);
        let headers = Zeroizing::new(headers.encode_utf16().collect::<Vec<_>>());
        let null = PCWSTR::null();
        unsafe {
            WinHttpSetTimeouts(self.0.0, 3500, 4500, 4500, receive_timeout).map_err(|_| FAILED)?;
            let connect = Internet::new(WinHttpConnect(self.0.0, &host, 443, 0))?;
            let request = Internet::new(WinHttpOpenRequest(
                connect.0,
                w!("GET"),
                &route,
                null,
                null,
                ptr::null(),
                WINHTTP_FLAG_SECURE,
            ))?;
            WinHttpSetOption(
                Some(request.0),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()),
            )
            .map_err(|_| FAILED)?;
            let decompression =
                WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
            let _ = WinHttpSetOption(
                Some(request.0),
                WINHTTP_OPTION_DECOMPRESSION,
                Some(&decompression.to_ne_bytes()),
            );
            WinHttpSendRequest(
                request.0,
                (!headers.is_empty()).then_some(headers.as_slice()),
                None,
                0,
                0,
                0,
            )
            .map_err(|_| FAILED)?;
            WinHttpReceiveResponse(request.0, ptr::null_mut()).map_err(|_| FAILED)?;
            let status = read_status(&request)?;
            let location = header(&request, WINHTTP_QUERY_LOCATION, 0);
            let cookies = (0..64)
                .map_while(|index| header(&request, WINHTTP_QUERY_SET_COOKIE, index))
                .collect();
            let body = read_body(&request)?;
            Ok(Response {
                status,
                body,
                location,
                cookies,
            })
        }
    }
}

fn header(request: &Internet, query: u32, index: u32) -> Option<String> {
    let mut length = 0;
    let mut first = index;
    let null = PCWSTR::null();
    unsafe {
        let _ = WinHttpQueryHeaders(request.0, query, null, None, &mut length, &mut first);
        if length == 0 || length > 65536 || length % 2 != 0 {
            return None;
        }
        let mut buffer = Zeroizing::new(vec![0u16; length as usize / 2]);
        let mut index = index;
        WinHttpQueryHeaders(
            request.0,
            query,
            null,
            Some(buffer.as_mut_ptr().cast()),
            &mut length,
            &mut index,
        )
        .ok()?;
        let text = String::from_utf16_lossy(&buffer[..length as usize / 2]);
        Some(text.trim_end_matches('\0').to_string())
    }
}

fn read_status(request: &Internet) -> Result<u32> {
    let mut status = 0u32;
    let mut len = 4;
    let mut index = 0;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut len,
            &mut index,
        )
    }
    .map_err(|_| FAILED)?;
    Ok(status)
}

fn read_body(request: &Internet) -> Result<Vec<u8>> {
    let mut buffer = [0u8; 4096];
    let mut body = Vec::new();
    loop {
        let mut received = 0;
        unsafe {
            WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut received,
            )
        }
        .map_err(|_| FAILED)?;
        if received == 0 {
            return Ok(body);
        }
        if body.len() + received as usize > LIMIT {
            return Err(FAILED);
        }
        body.extend_from_slice(&buffer[..received as usize]);
    }
}
impl Drop for Internet {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn post(account: &Account, path: &str, form: &str) -> Result<Vec<u8>> {
    for value in [
        &account.c_user_id,
        &account.service_token,
        &account.device_id,
        &account.ua,
    ] {
        if value.is_empty() || value.contains(['\r', '\n', '\0']) {
            return Err(ACCOUNT);
        }
    }
    let headers = Zeroizing::new(format!(
        "Content-Type: application/x-www-form-urlencoded\r\nCookie: cUserId={};yetAnotherServiceToken={};serviceToken={};timezone_id=Asia/Shanghai;timezone=GMT+08:00;is_daylight=0;dst_offset=0;channel=MI_APP_STORE;countryCode=CN;PassportDeviceId={};locale=zh_CN\r\nmiot-accept-encoding: GZIP\r\nmiot-encrypt-algorithm: ENCRYPT-RC4\r\nx-xiaomi-protocal-flag-cli: PROTOCAL-HTTP2\r\n",
        account.c_user_id, account.service_token, account.service_token, account.device_id
    ));
    let headers = Zeroizing::new(headers.encode_utf16().collect::<Vec<_>>());
    let object = HSTRING::from(format!("/app{path}"));
    let agent = HSTRING::from(&account.ua);
    let null = PCWSTR::null();
    unsafe {
        let session = Internet::new(WinHttpOpen(
            &agent,
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null,
            null,
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 3000, 3500, 3500, 4500).map_err(|_| FAILED)?;
        let connection = Internet::new(WinHttpConnect(session.0, w!("api.mijia.tech"), 443, 0))?;
        let request = Internet::new(WinHttpOpenRequest(
            connection.0,
            w!("POST"),
            &object,
            null,
            null,
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()),
        )
        .map_err(|_| FAILED)?;
        let len = u32::try_from(form.len()).map_err(|_| FAILED)?;
        WinHttpSendRequest(
            request.0,
            Some(&headers),
            Some(form.as_ptr().cast()),
            len,
            len,
            0,
        )
        .map_err(|_| FAILED)?;
        WinHttpReceiveResponse(request.0, ptr::null_mut()).map_err(|_| FAILED)?;
        match read_status(&request)? {
            200 => {}
            401 | 403 => return Err(ACCOUNT),
            _ => return Err(FAILED),
        }
        read_body(&request)
    }
}
