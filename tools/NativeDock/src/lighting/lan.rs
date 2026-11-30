use super::{protect, unprotect};
use aes::{
    Aes128,
    cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit, block_padding::Pkcs7},
};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    net::{Ipv4Addr, UdpSocket},
    path::Path,
    time::{Duration, Instant},
};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use zeroize::Zeroizing;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Hint {
    device_id: String,
    address: Ipv4Addr,
    token: String,
}

impl Drop for Hint {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.token.zeroize();
    }
}

struct Endpoint {
    address: Ipv4Addr,
    token: Zeroizing<[u8; 16]>,
    session: Option<Session>,
    retry: Option<Instant>,
}

struct Session {
    socket: UdpSocket,
    stamp: u32,
    received: Instant,
    handshake: Instant,
}

pub struct Client {
    endpoints: HashMap<u32, Endpoint>,
    next_id: u32,
    changed: bool,
}

impl Client {
    pub fn new(directory: &Path) -> Self {
        let hints = unprotect(&directory.join("lan.dat"))
            .and_then(|data| serde_json::from_slice::<Vec<Hint>>(&data).ok())
            .unwrap_or_default();
        let mut seed = [0; 4];
        let _ = unsafe { BCryptGenRandom(None, &mut seed, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
        let mut client = Self {
            endpoints: HashMap::new(),
            next_id: u32::from_ne_bytes(seed) % 10000,
            changed: false,
        };
        for hint in hints {
            client.register(&hint.device_id, &hint.address.to_string(), &hint.token);
        }
        client.changed = false;
        client
    }

    pub fn register(&mut self, id: &str, address: &str, token: &str) {
        let (Ok(id), Ok(address), Some(token)) = (
            id.parse::<u32>(),
            address.parse::<Ipv4Addr>(),
            hex::<16>(token),
        ) else {
            return;
        };
        let token = Zeroizing::new(token);
        if !(address.is_private() || address.is_link_local())
            || token.iter().all(|&b| b == 0)
            || token.iter().all(|&b| b == 255)
        {
            return;
        }
        if self
            .endpoints
            .get(&id)
            .is_some_and(|endpoint| endpoint.address == address && endpoint.token[..] == token[..])
        {
            return;
        }
        self.endpoints.insert(
            id,
            Endpoint {
                address,
                token,
                session: None,
                retry: None,
            },
        );
        self.changed = true;
    }

    pub fn save(&mut self, directory: &Path) {
        if !self.changed {
            return;
        }
        let hints: Vec<_> = self
            .endpoints
            .iter()
            .map(|(id, endpoint)| Hint {
                device_id: id.to_string(),
                address: endpoint.address,
                token: endpoint
                    .token
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect(),
            })
            .collect();
        if let Ok(data) = serde_json::to_vec(&hints) {
            let mut data = Zeroizing::new(data);
            self.changed = protect(&directory.join("lan.dat"), &mut data).is_err();
        }
    }

    pub fn send(&mut self, id: &str, method: &str, parameters: &[Value]) -> Option<Value> {
        let id = id.parse().ok()?;
        let endpoint = self.endpoints.get_mut(&id)?;
        if endpoint.retry.is_some_and(|retry| Instant::now() < retry) {
            return None;
        }
        self.next_id = self.next_id.wrapping_add(1);
        let body = json!({"id":self.next_id,"method":method,"params":parameters});
        let result = exchange(endpoint, id, self.next_id, &body.to_string());
        if result.is_none() {
            endpoint.session = None;
            endpoint.retry = Some(Instant::now() + Duration::from_secs(10));
        }
        result
    }
}

fn exchange(endpoint: &mut Endpoint, id: u32, request_id: u32, body: &str) -> Option<Value> {
    let end = Instant::now() + Duration::from_millis(850);
    let mut buf = [0; 8192];
    if endpoint
        .session
        .as_ref()
        .is_none_or(|session| session.handshake.elapsed() > Duration::from_secs(120))
    {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        socket.connect((endpoint.address, 54321)).ok()?;
        socket
            .set_write_timeout(Some(Duration::from_millis(200)))
            .ok()?;
        let mut hello = [255; 32];
        hello[..4].copy_from_slice(&[0x21, 0x31, 0, 32]);
        socket.send(&hello).ok()?;
        loop {
            let reply = receive(&socket, end, &mut buf)?;
            if reply.len() != 32 || reply[..4] != hello[..4] {
                continue;
            }
            if word(reply, 8) != id {
                return None;
            }
            let now = Instant::now();
            endpoint.session = Some(Session {
                socket,
                stamp: word(reply, 12),
                received: now,
                handshake: now,
            });
            break;
        }
    }
    let session = endpoint.session.as_mut()?;
    let stamp = session
        .stamp
        .wrapping_add(session.received.elapsed().as_secs() as u32 + 1);
    session
        .socket
        .send(&encode(id, stamp, body, &endpoint.token)?)
        .ok()?;
    loop {
        let reply = receive(&session.socket, end, &mut buf)?;
        if reply.len() <= 32 {
            continue;
        }
        let mut value = decode(reply, id, &endpoint.token)?;
        if value["id"].as_u64() != Some(u64::from(request_id)) {
            continue;
        }
        session.stamp = word(reply, 12);
        session.received = Instant::now();
        return value.as_object_mut()?.remove("result");
    }
}

fn receive<'a>(socket: &UdpSocket, end: Instant, buf: &'a mut [u8]) -> Option<&'a [u8]> {
    let timeout = end.checked_duration_since(Instant::now())?;
    socket
        .set_read_timeout(Some(timeout.max(Duration::from_millis(1))))
        .ok()?;
    let read = socket.recv(buf).ok()?;
    Some(&buf[..read])
}

fn word(packet: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(packet[offset..offset + 4].try_into().unwrap())
}

fn digest(parts: &[&[u8]]) -> [u8; 16] {
    let mut hash = Md5::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

fn encode(id: u32, stamp: u32, body: &str, token: &[u8; 16]) -> Option<Vec<u8>> {
    let key = Zeroizing::new(digest(&[token]));
    let iv = Zeroizing::new(digest(&[&key[..], token]));
    let mut clear = body.as_bytes().to_vec();
    clear.push(0);
    let data = cbc::Encryptor::<Aes128>::new((&*key).into(), (&*iv).into())
        .encrypt_padded_vec_mut::<Pkcs7>(&clear);
    let length = u16::try_from(32 + data.len()).ok()?;
    let mut packet = vec![0; 32];
    packet[..2].copy_from_slice(&[0x21, 0x31]);
    packet[2..4].copy_from_slice(&length.to_be_bytes());
    packet[8..12].copy_from_slice(&id.to_be_bytes());
    packet[12..16].copy_from_slice(&stamp.to_be_bytes());
    let signature = digest(&[&packet[..16], token, &data]);
    packet[16..].copy_from_slice(&signature);
    packet.extend_from_slice(&data);
    Some(packet)
}

fn decode(packet: &[u8], id: u32, token: &[u8; 16]) -> Option<Value> {
    if packet.len() <= 32
        || packet[..2] != [0x21, 0x31]
        || usize::from(u16::from_be_bytes(packet[2..4].try_into().ok()?)) != packet.len()
        || word(packet, 8) != id
    {
        return None;
    }
    let signature = digest(&[&packet[..16], token, &packet[32..]]);
    if signature
        .iter()
        .zip(&packet[16..32])
        .fold(0, |diff, (a, b)| diff | (a ^ b))
        != 0
    {
        return None;
    }
    let key = Zeroizing::new(digest(&[token]));
    let iv = Zeroizing::new(digest(&[&key[..], token]));
    let clear = cbc::Decryptor::<Aes128>::new((&*key).into(), (&*iv).into())
        .decrypt_padded_vec_mut::<Pkcs7>(&packet[32..])
        .ok()?;
    serde_json::from_str(std::str::from_utf8(&clear).ok()?.trim_end_matches('\0')).ok()
}

pub fn hex<const N: usize>(value: &str) -> Option<[u8; N]> {
    let value = value.as_bytes();
    if value.len() != 2 * N {
        return None;
    }
    let mut data = [0; N];
    for (out, pair) in data.iter_mut().zip(value.chunks_exact(2)) {
        *out = ((pair[0] as char).to_digit(16)? * 16 + (pair[1] as char).to_digit(16)?) as u8;
    }
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_matches_original_reference_and_rejects_modified_packets() {
        let token = std::array::from_fn(|n| n as u8);
        let fixture = hex::<128>("213100800000000000bc614e6553f100904af8908e96a442af7ca98e5757a86cb8657c7e35ad4bba388b5df0fd395909d41a1d3ab6f3bacfc75c2804e7a05c7933ccb076367af4cb5c141f0ca54429d2a05dc21fac69c5d750fc2b715b7aa4769ca2246251b09676ded14154152980153b13102432816a1363556a3d2d61d641").unwrap();
        let body =
            r#"{"id":7,"method":"get_properties","params":[{"did":"12345678","siid":2,"piid":2}]}"#;
        let mut packet = encode(12345678, 1700000000, body, &token).unwrap();
        assert_eq!(packet, fixture);
        assert_eq!(decode(&packet, 12345678, &token).unwrap()["id"], 7);
        assert!(decode(&packet, 12345679, &token).is_none());
        packet[127] ^= 1;
        assert!(decode(&packet, 12345678, &token).is_none());
    }
}
