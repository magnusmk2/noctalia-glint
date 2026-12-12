//! Test double for a Hue bridge: HTTPS CLIP v2 (areas, services, start/stop, pairing)
//! and a DTLS-PSK Entertainment receiver that decodes and checks HueStream packets.
//!
//! fakebridge <https-port> <dtls-port> <stats-file> [--active] [--link]
//! Also serves one light, so restore-on-stop and lights-off can be checked.
//! App key "test-app-key", client key 00112233445566778899aabbccddeeff.
//! The stats file is rewritten every 200 ms: status, packets, bad packets, last colours.

use openssl::asn1::Asn1Time;
use openssl::ec::{EcGroup, EcKey};
use openssl::hash::MessageDigest;
use openssl::nid::Nid;
use openssl::pkey::PKey;
use openssl::ssl::{Ssl, SslAcceptor, SslContextBuilder, SslMethod, SslVerifyMode, SslVersion};
use openssl::x509::{X509, X509NameBuilder};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const APP_KEY: &str = "test-app-key";
const PSK: [u8; 16] = [0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff];
const AREA: &str = "00000000-0000-4000-8000-0000000000aa";
/// A second area: one channel on a single-segment bulb.
const AREA2: &str = "00000000-0000-4000-8000-0000000000ab";
const SVC2: &str = "00000000-0000-4000-8000-0000000000e2";
const SVC: &str = "00000000-0000-4000-8000-0000000000e1";
const LIGHT: &str = "00000000-0000-4000-8000-0000000000f1";

#[derive(Default)]
struct St {
    active: bool,
    active2: bool,
    /// Area id of the last decoded packet.
    last_area: String,
    packets: u64,
    bad: u64,
    last: String,
    last_packet: Option<Instant>,
    starts: u32,
    stops: u32,
    /// PUTs to the light resource (restore or turn off after a stop).
    light_puts: u32,
    last_light_put: String,
}

fn area(active: bool) -> Value {
    let m = |i: u32| json!({"service": {"rid": SVC, "rtype": "entertainment"}, "index": i});
    json!({
        "id": AREA, "type": "entertainment_configuration", "metadata": {"name": "Test monitor"},
        "configuration_type": "monitor", "status": if active { "active" } else { "inactive" },
        "light_services": [{"rid": LIGHT, "rtype": "light"}],
        "channels": [
            {"channel_id": 0, "position": {"x": 0.6, "y": 0.8, "z": -0.4}, "members": [m(0), m(1)]},
            {"channel_id": 1, "position": {"x": 0.0, "y": 0.8, "z": -0.4}, "members": [m(2), m(3)]},
            {"channel_id": 2, "position": {"x": -0.6, "y": 0.8, "z": -0.4}, "members": [m(4), m(5), m(6)]}
        ]
    })
}

fn area2(active: bool) -> Value {
    json!({
        "id": AREA2, "type": "entertainment_configuration", "metadata": {"name": "Bulb corner"},
        "configuration_type": "screen", "status": if active { "active" } else { "inactive" },
        "light_services": [],
        "channels": [{"channel_id": 0, "position": {"x": 0.0, "y": 0.5, "z": 0.0}, "members": [{"service": {"rid": SVC2, "rtype": "entertainment"}, "index": 0}]}]
    })
}

fn services() -> Value {
    let segs: Vec<Value> = [(0, 1), (1, 2), (3, 3), (6, 4), (10, 3), (13, 2), (15, 1)]
        .iter()
        .map(|(s, l)| json!({"start": s, "length": l}))
        .collect();
    json!([
        {"id": SVC, "type": "entertainment", "renderer": true, "segments": {"configurable": false, "max_segments": 10, "segments": segs}},
        {"id": SVC2, "type": "entertainment", "renderer": true, "segments": {"configurable": false, "max_segments": 1, "segments": [{"start": 0, "length": 1}]}}
    ])
}

fn reply(status: u16, body: &Value) -> Vec<u8> {
    let b = body.to_string();
    format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len()).into_bytes()
}

fn handle_http(req: &str, st: &Mutex<St>, link: bool) -> Vec<u8> {
    let (head, body) = req.split_once("\r\n\r\n").unwrap_or((req, ""));
    let first = head.lines().next().unwrap_or("");
    let mut it = first.split_whitespace();
    let (method, path) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
    if method == "POST" && path == "/api" {
        return if link {
            reply(200, &json!([{"success": {"username": APP_KEY, "clientkey": "00112233445566778899AABBCCDDEEFF"}}]))
        } else {
            reply(200, &json!([{"error": {"type": 101, "address": "", "description": "link button not pressed"}}]))
        };
    }
    let key_ok = head.lines().any(|l| l.to_ascii_lowercase().starts_with("hue-application-key:") && l[20..].trim() == APP_KEY);
    if !key_ok {
        return reply(403, &json!({"errors": [{"description": "unauthorized user"}], "data": []}));
    }
    let area_path = format!("/clip/v2/resource/entertainment_configuration/{AREA}");
    let area2_path = format!("/clip/v2/resource/entertainment_configuration/{AREA2}");
    let light_path = format!("/clip/v2/resource/light/{LIGHT}");
    if path == light_path {
        if method == "GET" {
            return reply(200, &json!({"errors": [], "data": [{"id": LIGHT, "type": "light",
                "on": {"on": true}, "dimming": {"brightness": 42.0}, "color": {"xy": {"x": 0.3, "y": 0.3}},
                "color_temperature": {"mirek": null, "mirek_valid": false}}]}));
        }
        if method == "PUT" {
            let mut s = st.lock().unwrap();
            s.light_puts += 1;
            s.last_light_put = body.replace(['\n', '\r'], "");
            return reply(200, &json!({"errors": [], "data": [{"rid": LIGHT, "rtype": "light"}]}));
        }
    }
    match (method, path) {
        ("GET", "/clip/v2/resource/entertainment_configuration") => {
            let s = st.lock().unwrap();
            reply(200, &json!({"errors": [], "data": [area(s.active), area2(s.active2)]}))
        }
        ("GET", p) if p == area2_path => reply(200, &json!({"errors": [], "data": [area2(st.lock().unwrap().active2)]})),
        ("PUT", p) if p == area2_path => {
            let v: Value = serde_json::from_str(body).unwrap_or_default();
            let mut s = st.lock().unwrap();
            match v["action"].as_str() {
                Some("start") => { s.active2 = true; s.starts += 1; s.last_packet = Some(Instant::now()); }
                Some("stop") => { s.active2 = false; s.stops += 1; }
                _ => return reply(400, &json!({"errors": [{"description": "bad action"}], "data": []})),
            }
            reply(200, &json!({"errors": [], "data": [{"rid": AREA2, "rtype": "entertainment_configuration"}]}))
        }
        ("GET", p) if p == area_path => reply(200, &json!({"errors": [], "data": [area(st.lock().unwrap().active)]})),
        ("GET", "/clip/v2/resource/entertainment") => reply(200, &json!({"errors": [], "data": services()})),
        ("PUT", p) if p == area_path => {
            let v: Value = serde_json::from_str(body).unwrap_or_default();
            let mut s = st.lock().unwrap();
            match v["action"].as_str() {
                Some("start") => { s.active = true; s.starts += 1; s.last_packet = Some(Instant::now()); }
                Some("stop") => { s.active = false; s.stops += 1; }
                _ => return reply(400, &json!({"errors": [{"description": "bad action"}], "data": []})),
            }
            reply(200, &json!({"errors": [], "data": [{"rid": AREA, "rtype": "entertainment_configuration"}]}))
        }
        _ => reply(404, &json!({"errors": [{"description": "not found"}], "data": []})),
    }
}

/// Decode one HueStream datagram into "id:r,g,b" (8-bit) entries; None when malformed.
fn decode(p: &[u8]) -> Option<(String, String)> {
    if p.len() < 52 || &p[..9] != b"HueStream" || p[9..11] != [2, 0] || p[14] != 0 {
        return None;
    }
    let area = std::str::from_utf8(&p[16..52]).ok()?.to_string();
    if area != AREA && area != AREA2 {
        return None;
    }
    let body = &p[52..];
    if body.is_empty() || !body.len().is_multiple_of(7) {
        return None;
    }
    Some((
        area,
        body.chunks(7)
            .map(|c| {
                let v = |i: usize| u16::from_be_bytes([c[i], c[i + 1]]) >> 8;
                format!("{}:{},{},{}", c[0], v(1), v(3), v(5))
            })
            .collect::<Vec<_>>()
            .join(" "),
    ))
}

fn dtls_loop(port: u16, st: Arc<Mutex<St>>) {
    loop {
        let sock = UdpSocket::bind(("127.0.0.1", port)).expect("dtls bind");
        let mut buf = [0u8; 1];
        let Ok((_, peer)) = sock.peek_from(&mut buf) else { continue };
        sock.connect(peer).unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut b = SslContextBuilder::new(SslMethod::dtls()).unwrap();
        b.set_min_proto_version(Some(SslVersion::DTLS1_2)).unwrap();
        b.set_cipher_list("PSK-AES128-GCM-SHA256").unwrap();
        b.set_verify(SslVerifyMode::NONE);
        b.set_psk_server_callback(|_ssl, identity, out| {
            if identity != Some(APP_KEY.as_bytes()) {
                return Ok(0);
            }
            out[..16].copy_from_slice(&PSK);
            Ok(16)
        });
        let ctx = b.build();
        let ssl = Ssl::new(&ctx).unwrap();
        let mut tls = match ssl.accept(UdpWrap(sock)) {
            Ok(t) => t,
            Err(e) => { eprintln!("fakebridge: handshake failed: {e}"); continue }
        };
        let mut p = [0u8; 2048];
        loop {
            match tls.read(&mut p) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut s = st.lock().unwrap();
                    match decode(&p[..n]) {
                        Some((area, d)) if (area == AREA && s.active) || (area == AREA2 && s.active2) => {
                            s.packets += 1;
                            s.last = d;
                            s.last_area = area;
                            s.last_packet = Some(Instant::now());
                        }
                        _ => s.bad += 1,
                    }
                }
            }
        }
    }
}

#[derive(Debug)]
struct UdpWrap(UdpSocket);
impl Read for UdpWrap {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.0.recv(b) }
}
impl Write for UdpWrap {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.0.send(b) }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

fn self_signed() -> (X509, PKey<openssl::pkey::Private>) {
    let key = PKey::from_ec_key(EcKey::generate(&EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap()).unwrap()).unwrap();
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", "fakebridge").unwrap();
    let name = name.build();
    let mut c = X509::builder().unwrap();
    c.set_version(2).unwrap();
    c.set_subject_name(&name).unwrap();
    c.set_issuer_name(&name).unwrap();
    c.set_pubkey(&key).unwrap();
    c.set_not_before(&Asn1Time::days_from_now(0).unwrap()).unwrap();
    c.set_not_after(&Asn1Time::days_from_now(30).unwrap()).unwrap();
    c.sign(&key, MessageDigest::sha256()).unwrap();
    (c.build(), key)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (https, dtls, stats) = (a[1].parse::<u16>().unwrap(), a[2].parse::<u16>().unwrap(), a[3].clone());
    let link = a.iter().any(|x| x == "--link");
    let st = Arc::new(Mutex::new(St { active: a.iter().any(|x| x == "--active"), ..Default::default() }));
    let (cert, key) = self_signed();
    let fp: String = cert.digest(MessageDigest::sha256()).unwrap().iter().map(|b| format!("{b:02x}")).collect();
    let mut acc = SslAcceptor::mozilla_intermediate_v5(SslMethod::tls_server()).unwrap();
    acc.set_certificate(&cert).unwrap();
    acc.set_private_key(&key).unwrap();
    let acc = Arc::new(acc.build());
    { let st = st.clone(); std::thread::spawn(move || dtls_loop(dtls, st)); }
    {
        let st = st.clone();
        std::thread::spawn(move || loop {
            {
                let mut s = st.lock().unwrap();
                // A real bridge drops an area after ~10 s without stream data.
                if (s.active || s.active2) && s.last_packet.is_some_and(|t| t.elapsed() > Duration::from_secs(10)) {
                    s.active = false;
                    s.active2 = false;
                }
                let text = format!("status={}\nstatus2={}\nlast_area={}\npackets={}\nbad={}\nstarts={}\nstops={}\nlast={}\nlight_puts={}\nlast_light_put={}\ncert={fp}\n",
                    if s.active { "active" } else { "inactive" }, if s.active2 { "active" } else { "inactive" }, s.last_area,
                    s.packets, s.bad, s.starts, s.stops, s.last, s.light_puts, s.last_light_put);
                let _ = std::fs::write(&stats, text);
            }
            std::thread::sleep(Duration::from_millis(200));
        });
    }
    let listener = TcpListener::bind(("127.0.0.1", https)).expect("https bind");
    eprintln!("fakebridge: https {https}, dtls {dtls}");
    for conn in listener.incoming().flatten() {
        let (acc, st) = (acc.clone(), st.clone());
        std::thread::spawn(move || {
            let Ok(mut tls) = acc.accept(conn) else { return };
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = tls.read(&mut buf) {
                if n == 0 { break }
                req.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&req);
                if let Some(i) = text.find("\r\n\r\n") {
                    let len = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                    if req.len() >= i + 4 + len { break }
                }
            }
            let resp = handle_http(&String::from_utf8_lossy(&req), &st, link);
            let _ = tls.write_all(&resp);
            let _ = tls.shutdown();
        });
    }
}
