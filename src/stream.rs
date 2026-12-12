//! DTLS 1.2 PSK transport to the bridge's entertainment port, in-process.

use openssl::ssl::{HandshakeError, Ssl, SslContext, SslMethod, SslOptions, SslStream, SslVerifyMode, SslVersion};
use std::io::{self, Read, Write};
use std::net::UdpSocket;
use std::time::Duration;

/// A connected UDP socket as a byte stream: one write is one datagram.
#[derive(Debug)]
struct Udp(UdpSocket);

impl Read for Udp {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.recv(buf)
    }
}

impl Write for Udp {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.send(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct Streamer {
    tls: SslStream<Udp>,
}

impl Streamer {
    pub fn connect(ip: &str, identity: &str, psk: Vec<u8>) -> Result<Streamer, String> {
        let mut ctx = SslContext::builder(SslMethod::dtls_client()).map_err(|e| e.to_string())?;
        ctx.set_min_proto_version(Some(SslVersion::DTLS1_2)).map_err(|e| e.to_string())?;
        ctx.set_max_proto_version(Some(SslVersion::DTLS1_2)).map_err(|e| e.to_string())?;
        ctx.set_cipher_list("PSK-AES128-GCM-SHA256").map_err(|e| e.to_string())?;
        ctx.set_verify(SslVerifyMode::NONE);
        ctx.set_options(SslOptions::NO_QUERY_MTU);
        let id = identity.as_bytes().to_vec();
        ctx.set_psk_client_callback(move |_ssl, _hint, id_out, psk_out| {
            if id.len() >= id_out.len() || psk.len() > psk_out.len() {
                return Ok(0);
            }
            id_out[..id.len()].copy_from_slice(&id);
            id_out[id.len()] = 0;
            psk_out[..psk.len()].copy_from_slice(&psk);
            Ok(psk.len())
        });
        let ctx = ctx.build();
        let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
        sock.connect((ip, crate::bridge::port("TINGE_DTLS_PORT", 2100))).map_err(|e| e.to_string())?;
        sock.set_read_timeout(Some(Duration::from_millis(700))).ok();
        let mut ssl = Ssl::new(&ctx).map_err(|e| e.to_string())?;
        ssl.set_mtu(1200).map_err(|e| e.to_string())?;
        let mut attempt = ssl.connect(Udp(sock));
        for _ in 0..10 {
            match attempt {
                Ok(tls) => return Ok(Streamer { tls }),
                Err(HandshakeError::WouldBlock(mid)) => attempt = mid.handshake(),
                Err(e) => return Err(format!("DTLS handshake failed: {e}")),
            }
        }
        Err("DTLS handshake timed out (is the area started and the client key right?)".into())
    }

    pub fn send(&mut self, datagram: &[u8]) -> Result<(), String> {
        self.tls.ssl_write(datagram).map(|_| ()).map_err(|e| format!("stream send failed: {e}"))
    }

    pub fn close(mut self) {
        let _ = self.tls.shutdown();
    }
}
