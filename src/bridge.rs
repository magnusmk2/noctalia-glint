//! Minimal HTTPS client for the Hue bridge CLIP v2 API.
//!
//! The bridge uses a self-signed certificate, so it is pinned by SHA-256 on first
//! use and checked on every later connection. Requests are short-lived and only
//! used for discovery, start/stop and restoring light state, never per frame.

use openssl::hash::MessageDigest;
use openssl::ssl::{SslConnector, SslMethod, SslVerifyMode};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

pub struct Bridge {
    pub ip: String,
    pub app_key: String,
    pub pin: Option<String>,
}

#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub body: Value,
    /// Certificate fingerprint seen on this connection.
    pub cert_sha256: String,
}

impl Bridge {
    pub fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Reply, String> {
        let addr = (self.ip.as_str(), port("GLINT_BRIDGE_PORT", 443)).to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("bad bridge address")?;
        let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|e| format!("bridge unreachable: {e}"))?;
        tcp.set_read_timeout(Some(Duration::from_secs(8))).ok();
        tcp.set_write_timeout(Some(Duration::from_secs(4))).ok();
        let mut b = SslConnector::builder(SslMethod::tls_client()).map_err(|e| e.to_string())?;
        b.set_verify(SslVerifyMode::NONE); // replaced by the fingerprint pin below
        let mut conf = b.build().configure().map_err(|e| e.to_string())?;
        conf.set_verify_hostname(false);
        let mut tls = conf.use_server_name_indication(false).connect(&self.ip, tcp).map_err(|e| format!("TLS to bridge failed: {e}"))?;
        let cert = tls.ssl().peer_certificate().ok_or("bridge sent no certificate")?;
        let fp = hex(&cert.digest(MessageDigest::sha256()).map_err(|e| e.to_string())?);
        if let Some(pin) = &self.pin
            && !pin.eq_ignore_ascii_case(&fp)
        {
            return Err("bridge certificate changed since pairing; refusing to send the key (re-pair to trust it)".into());
        }
        let payload = body.map(|v| v.to_string()).unwrap_or_default();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nhue-application-key: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            self.ip,
            self.app_key,
            payload.len()
        );
        tls.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        let mut raw = Vec::new();
        // The bridge may close without close_notify; keep what arrived.
        let _ = tls.read_to_end(&mut raw);
        let (status, body) = parse_http(&raw)?;
        let body = if body.is_empty() { Value::Null } else { serde_json::from_slice(&body).map_err(|e| format!("bad JSON from bridge: {e}"))? };
        Ok(Reply { status, body, cert_sha256: fp })
    }

    /// GET a CLIP v2 resource collection's `data` array.
    pub fn get(&self, resource: &str) -> Result<Vec<Value>, String> {
        let r = self.request("GET", &format!("/clip/v2/resource/{resource}"), None)?;
        check(&r)?;
        Ok(r.body["data"].as_array().cloned().unwrap_or_default())
    }

    pub fn put(&self, resource: &str, body: &Value) -> Result<(), String> {
        let r = self.request("PUT", &format!("/clip/v2/resource/{resource}"), Some(body))?;
        check(&r)
    }
}

fn check(r: &Reply) -> Result<(), String> {
    if r.status < 300 {
        return Ok(());
    }
    let detail = r.body["errors"][0]["description"].as_str().unwrap_or("");
    Err(match r.status {
        403 | 401 => "bridge refused the application key (re-pair)".to_string(),
        s => format!("bridge error {s} {detail}").trim().to_string(),
    })
}

/// A port, overridable by an environment variable (used by the fake-bridge tests).
pub fn port(var: &str, default: u16) -> u16 {
    std::env::var(var).ok().and_then(|p| p.parse().ok()).unwrap_or(default)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// Split an HTTP/1.1 response into status and (de-chunked) body.
pub fn parse_http(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("incomplete reply from bridge")?;
    let head = std::str::from_utf8(&raw[..split]).map_err(|_| "bad reply header")?;
    let status = head.split(' ').nth(1).and_then(|s| s.parse().ok()).ok_or("bad status line")?;
    let body = &raw[split + 4..];
    let chunked = head.lines().any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:") && l.to_ascii_lowercase().contains("chunked"));
    if !chunked {
        return Ok((status, body.to_vec()));
    }
    let mut out = Vec::new();
    let mut rest = body;
    loop {
        let eol = rest.windows(2).position(|w| w == b"\r\n").ok_or("bad chunk")?;
        let size_txt = std::str::from_utf8(&rest[..eol]).map_err(|_| "bad chunk")?;
        let size = usize::from_str_radix(size_txt.split(';').next().unwrap_or("").trim(), 16).map_err(|_| "bad chunk size")?;
        rest = &rest[eol + 2..];
        if size == 0 {
            return Ok((status, out));
        }
        out.extend_from_slice(rest.get(..size).ok_or("truncated chunk")?);
        rest = rest.get(size + 2..).unwrap_or(&[]);
    }
}

/// One-time pairing (the bridge's link button must be pressed). Uses the v1 endpoint,
/// which is still how Hue issues application and client keys.
pub fn pair(ip: &str, device: &str) -> Result<(String, String, String), String> {
    let b = Bridge { ip: ip.to_string(), app_key: String::new(), pin: None };
    let body = serde_json::json!({"devicetype": device, "generateclientkey": true});
    let r = b.request("POST", "/api", Some(&body))?;
    let first = &r.body[0];
    if let (Some(u), Some(k)) = (first["success"]["username"].as_str(), first["success"]["clientkey"].as_str()) {
        return Ok((u.to_string(), k.to_string(), r.cert_sha256));
    }
    Err(first["error"]["description"].as_str().unwrap_or("pairing refused").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_chunked() {
        let (s, b) = parse_http(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}").unwrap();
        assert_eq!((s, b.as_slice()), (200, &b"{}"[..]));
        let raw = b"HTTP/1.1 207 Multi\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n{\"a\r\n4;x=y\r\n\":1}\r\n0\r\n\r\n";
        let (s, b) = parse_http(raw).unwrap();
        assert_eq!((s, b.as_slice()), (207, &b"{\"a\":1}"[..]));
        assert!(parse_http(b"HTTP/1.1 200").is_err());
    }

    #[test]
    fn hex_roundtrip() {
        assert_eq!(unhex("00ff10"), Some(vec![0, 255, 16]));
        assert_eq!(hex(&[0, 255, 16]), "00ff10");
        assert_eq!(unhex("abc"), None);
        assert_eq!(unhex("zz"), None);
    }
}
