//! Live preview for the panel: a Noctalia pixel-stream companion on a SOCK_SEQPACKET socket.
//!
//! Noctalia connects while the panel shows the preview and sends REQUEST when it wants the
//! next frame, so nothing is captured while the panel is closed. Each frame is the display
//! scaled to fit 480 px, with the capture zones outlined in their live colours. Protocol:
//! little-endian u32 messages; HELLO (1, 1) and REQUEST (2, 0) in, BUFFER (1, id, w, h)
//! with a sealed memfd and FRAME (2, id) out.

use crate::capture::Capturer;
use crate::color::Rect;
use memmap2::MmapMut;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::Path;
use std::time::{Duration, Instant};

const SIZE: f32 = 480.0;
const MIN_PERIOD: Duration = Duration::from_millis(250);

/// What to show: the display and outlines (rect, colour, dashed).
pub struct View {
    pub output: Option<String>,
    pub outlines: Vec<(Rect, [u8; 3], bool)>,
}

/// Serve previews at `path` until the process exits. `view` is asked before every frame.
pub fn serve(path: &Path, view: impl Fn() -> View + Send + 'static) -> Result<(), String> {
    let _ = std::fs::remove_file(path);
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err("preview socket".into());
    }
    let sock = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let p = path.as_os_str().as_encoded_bytes();
    if p.len() >= addr.sun_path.len() {
        return Err("preview socket path too long".into());
    }
    for (d, s) in addr.sun_path.iter_mut().zip(p) {
        *d = *s as libc::c_char;
    }
    let len = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    if unsafe { libc::bind(fd, (&raw const addr).cast(), len) } < 0 || unsafe { libc::listen(fd, 2) } < 0 {
        return Err(format!("preview socket {}: {}", path.display(), std::io::Error::last_os_error()));
    }
    std::thread::Builder::new()
        .name("glint-preview".into())
        .spawn(move || {
            loop {
                let c = unsafe { libc::accept4(sock.as_raw_fd(), std::ptr::null_mut(), std::ptr::null_mut(), libc::SOCK_CLOEXEC) };
                if c < 0 {
                    continue;
                }
                let conn = unsafe { OwnedFd::from_raw_fd(c) };
                if let Err(e) = stream(conn.as_raw_fd(), &view) {
                    eprintln!("preview: {e}");
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

struct Buf {
    map: MmapMut,
    fd: OwnedFd,
    w: u32,
    h: u32,
    sent: bool,
}

fn stream(fd: RawFd, view: &impl Fn() -> View) -> Result<(), String> {
    if recv(fd)? != [1, 1] {
        return Err("unsupported pixel-stream version".into());
    }
    let mut cap: Option<Capturer> = None;
    let mut bufs: [Option<Buf>; 2] = [None, None];
    let (mut next, mut last) = (0usize, Instant::now() - MIN_PERIOD);
    loop {
        match recv(fd)?.as_slice() {
            [2, 0] => {}
            [] => return Ok(()), // Noctalia closed the connection
            m => return Err(format!("unexpected message {m:?}")),
        }
        if let Some(wait) = MIN_PERIOD.checked_sub(last.elapsed()) {
            std::thread::sleep(wait);
        }
        last = Instant::now();
        let v = view();
        let c = match &mut cap {
            Some(c) => c,
            None => cap.insert(Capturer::new()?),
        };
        let outputs = c.outputs();
        let Some(out) = v.output.as_ref().and_then(|n| outputs.iter().find(|o| &o.name == n)).or(outputs.first()) else {
            cap = None; // displays changed: rescan on the next request
            continue;
        };
        let name = out.name.clone();
        let Ok(frame) = c.capture(&name, Rect::FULL) else {
            cap = None;
            continue;
        };
        let (lw, lh) = frame.view.logical_size();
        let scale = (lw.max(lh) as f32 / SIZE).max(1.0);
        let (w, h) = (((lw as f32 / scale) as u32).max(1), ((lh as f32 / scale) as u32).max(1));
        let slot = &mut bufs[next];
        if slot.as_ref().is_none_or(|b| (b.w, b.h) != (w, h)) {
            *slot = Some(alloc(w, h)?);
        }
        let b = slot.as_mut().unwrap();
        let px = &mut b.map[..];
        for y in 0..h {
            let ly = (((y as f32 + 0.5) * scale) as u32).min(lh - 1);
            for x in 0..w {
                let lx = (((x as f32 + 0.5) * scale) as u32).min(lw - 1);
                let (bx, by) = frame.view.to_buffer(lx, ly);
                let [r, g, bl] = frame.view.rgb8(bx, by);
                px[((y * w + x) * 4) as usize..][..4].copy_from_slice(&[r, g, bl, 255]);
            }
        }
        for (r, colour, dashed) in &v.outlines {
            outline(px, w, h, *r, *colour, *dashed);
        }
        if !b.sent {
            send(fd, &[1, next as u32, w, h], Some(b.fd.as_raw_fd()))?;
            b.sent = true;
        }
        send(fd, &[2, next as u32], None)?;
        next ^= 1;
    }
}

/// A 2 px outline in `c` with a 1 px dark edge on both sides, so it shows on any picture.
fn outline(px: &mut [u8], w: u32, h: u32, r: Rect, c: [u8; 3], dashed: bool) {
    let (x0, y0) = ((r.x0 * w as f32) as i32, (r.y0 * h as f32) as i32);
    let (x1, y1) = ((r.x1 * w as f32) as i32 - 1, (r.y1 * h as f32) as i32 - 1);
    let mut put = |x: i32, y: i32, c: [u8; 3]| {
        if (0..w as i32).contains(&x) && (0..h as i32).contains(&y) {
            px[((y as u32 * w + x as u32) * 4) as usize..][..3].copy_from_slice(&c);
        }
    };
    for (d, col) in [(-1, [0, 0, 0]), (2, [0, 0, 0]), (0, c), (1, c)] {
        for x in x0 - 1..=x1 + 1 {
            if !dashed || (x / 6) % 2 == 0 {
                put(x, y0 + d, col);
                put(x, y1 - d, col);
            }
        }
        for y in y0 - 1..=y1 + 1 {
            if !dashed || (y / 6) % 2 == 0 {
                put(x0 + d, y, col);
                put(x1 - d, y, col);
            }
        }
    }
}

fn alloc(w: u32, h: u32) -> Result<Buf, String> {
    let size = (w * h * 4) as usize;
    let fd = unsafe { libc::memfd_create(c"glint-preview".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING) };
    if fd < 0 {
        return Err("memfd_create failed".into());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let file = std::fs::File::from(fd.try_clone().map_err(|e| e.to_string())?);
    file.set_len(size as u64).map_err(|e| e.to_string())?;
    if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_ADD_SEALS, libc::F_SEAL_SHRINK) } < 0 {
        return Err("sealing the preview buffer failed".into());
    }
    let map = unsafe { MmapMut::map_mut(&file) }.map_err(|e| e.to_string())?;
    Ok(Buf { map, fd, w, h, sent: false })
}

/// One message as u32 fields; empty when the peer closed.
fn recv(fd: RawFd) -> Result<Vec<u32>, String> {
    let mut b = [0u8; 64];
    let n = unsafe { libc::recv(fd, b.as_mut_ptr().cast(), b.len(), 0) };
    if n < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(b[..n as usize].as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect())
}

/// Send u32 fields, optionally with one file descriptor (SCM_RIGHTS).
fn send(fd: RawFd, fields: &[u32], pass: Option<RawFd>) -> Result<(), String> {
    let mut data: Vec<u8> = fields.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut iov = libc::iovec { iov_base: data.as_mut_ptr().cast(), iov_len: data.len() };
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &raw mut iov;
    msg.msg_iovlen = 1;
    let space = unsafe { libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) } as usize;
    let mut control = vec![0u8; space];
    if let Some(pfd) = pass {
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = space;
        unsafe {
            let cm = libc::CMSG_FIRSTHDR(&raw const msg);
            (*cm).cmsg_level = libc::SOL_SOCKET;
            (*cm).cmsg_type = libc::SCM_RIGHTS;
            (*cm).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as usize;
            std::ptr::write_unaligned(libc::CMSG_DATA(cm).cast::<RawFd>(), pfd);
        }
    }
    if unsafe { libc::sendmsg(fd, &raw const msg, libc::MSG_NOSIGNAL) } < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_marks_the_edge_and_leaves_the_inside() {
        let (w, h) = (40u32, 30u32);
        let mut px = vec![9u8; (w * h * 4) as usize];
        outline(&mut px, w, h, Rect::new(0.25, 0.2, 0.75, 0.8), [255, 0, 0], false);
        let at = |x: u32, y: u32| [px[((y * w + x) * 4) as usize], px[((y * w + x) * 4 + 1) as usize]];
        assert_eq!(at(20, 6), [255, 0]); // top edge, colour
        assert_eq!(at(20, 5), [0, 0]); // dark edge outside
        assert_eq!(at(20, 15), [9, 9]); // inside untouched
    }

    #[test]
    fn send_and_recv_fields_with_a_descriptor() {
        let mut sv = [0; 2];
        assert_eq!(unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET, 0, sv.as_mut_ptr()) }, 0);
        let b = alloc(4, 2).unwrap();
        send(sv[0], &[1, 0, 4, 2], Some(b.fd.as_raw_fd())).unwrap();
        assert_eq!(recv(sv[1]).unwrap(), vec![1, 0, 4, 2]);
        unsafe { libc::close(sv[0]) };
        assert_eq!(recv(sv[1]).unwrap(), Vec::<u32>::new());
        unsafe { libc::close(sv[1]) };
    }
}
