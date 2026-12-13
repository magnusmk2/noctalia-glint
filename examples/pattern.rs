//! Test pattern on the background layer of the first output (for capture tests).
//! pattern BAR [top=F:RRGGBB] [bottom=F:RRGGBB] STOP:RRGGBB [STOP:RRGGBB ...]
//! Stops are right edges 0..1 of vertical stripes; BAR is the black letterbox height as a
//! fraction; top/bottom paint a solid band of that height over the stripes.
//! video=X0,Y0,X1,Y1:RRGGBB redraws that box with noise around the colour 10 times a second
//! (a moving picture for Auto mode). Runs until killed.

use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1 as shell, zwlr_layer_surface_v1 as layer};

#[derive(Default)]
struct S {
    size: Option<(u32, u32)>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for S {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<layer::ZwlrLayerSurfaceV1, ()> for S {
    fn event(s: &mut Self, l: &layer::ZwlrLayerSurfaceV1, e: layer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let layer::Event::Configure { serial, width, height } = e {
            l.ack_configure(serial);
            s.size = Some((width, height));
        }
    }
}
wayland_client::delegate_noop!(S: ignore wl_compositor::WlCompositor);
wayland_client::delegate_noop!(S: ignore wl_surface::WlSurface);
wayland_client::delegate_noop!(S: ignore wl_shm::WlShm);
wayland_client::delegate_noop!(S: ignore wl_shm_pool::WlShmPool);
wayland_client::delegate_noop!(S: ignore wl_buffer::WlBuffer);
wayland_client::delegate_noop!(S: ignore shell::ZwlrLayerShellV1);

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let bar: f32 = a[0].parse().unwrap();
    let hex = |c: &str| {
        let v = u32::from_str_radix(c, 16).unwrap();
        [(v >> 16) as u8, (v >> 8) as u8, v as u8]
    };
    let band = |key: &str| {
        a[1..].iter().find_map(|s| s.strip_prefix(key)).map(|s| {
            let (f, c) = s.split_once(':').unwrap();
            (f.parse::<f32>().unwrap(), hex(c))
        })
    };
    let (top, bottom) = (band("top="), band("bottom="));
    let video = a[1..].iter().find_map(|s| s.strip_prefix("video=")).map(|s| {
        let (r, c) = s.split_once(':').unwrap();
        let v: Vec<f32> = r.split(',').map(|x| x.parse().unwrap()).collect();
        ([v[0], v[1], v[2], v[3]], hex(c))
    });
    let stops: Vec<(f32, [u8; 3])> = a[1..]
        .iter()
        .filter(|s| !s.contains('='))
        .map(|s| {
            let (p, c) = s.split_once(':').unwrap();
            (p.parse().unwrap(), hex(c))
        })
        .collect();
    let conn = Connection::connect_to_env().unwrap();
    let (globals, mut q) = registry_queue_init::<S>(&conn).unwrap();
    let qh = q.handle();
    let comp: wl_compositor::WlCompositor = globals.bind(&qh, 4..=4, ()).unwrap();
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).unwrap();
    let sh: shell::ZwlrLayerShellV1 = globals.bind(&qh, 1..=4, ()).unwrap();
    let surf = comp.create_surface(&qh, ());
    let l = sh.get_layer_surface(&surf, None, shell::Layer::Background, "glint-pattern".into(), &qh, ());
    l.set_anchor(layer::Anchor::all());
    l.set_exclusive_zone(-1);
    l.set_size(0, 0);
    surf.commit();
    let mut s = S::default();
    while s.size.is_none() {
        q.blocking_dispatch(&mut s).unwrap();
    }
    let (w, h) = s.size.unwrap();
    let (w, h) = (w as usize, h as usize);
    let len = w * h * 4;
    let fd = unsafe { OwnedFd::from_raw_fd(libc::memfd_create(c"pattern".as_ptr(), libc::MFD_CLOEXEC)) };
    unsafe { libc::ftruncate(fd.as_raw_fd(), len as libc::off_t) };
    let ptr = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), 0) } as *mut u8;
    let px = unsafe { std::slice::from_raw_parts_mut(ptr, len) };
    for y in 0..h {
        let black = (y as f32) < bar * h as f32 || (y as f32) >= h as f32 - bar * h as f32;
        for x in 0..w {
            let fy = y as f32 / h as f32;
            let c = if black {
                [0, 0, 0]
            } else if let Some((_, c)) = top.filter(|(f, _)| fy < *f) {
                c
            } else if let Some((_, c)) = bottom.filter(|(f, _)| fy >= 1.0 - *f) {
                c
            } else {
                stops.iter().find(|(p, _)| (x as f32) < p * w as f32 || *p >= 1.0).map(|s| s.1).unwrap_or([0, 0, 0])
            };
            px[(y * w + x) * 4..][..4].copy_from_slice(&[c[2], c[1], c[0], 0xff]);
        }
    }
    let pool = shm.create_pool(fd.as_fd(), len as i32, &qh, ());
    let buf = pool.create_buffer(0, w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Xrgb8888, &qh, ());
    surf.attach(Some(&buf), 0, 0);
    surf.damage_buffer(0, 0, w as i32, h as i32);
    surf.commit();
    eprintln!("pattern: {w}x{h}");
    let Some((r, c)) = video else {
        loop {
            q.blocking_dispatch(&mut s).unwrap();
        }
    };
    let (x0, y0, x1, y1) = ((r[0] * w as f32) as usize, (r[1] * h as f32) as usize, (r[2] * w as f32) as usize, (r[3] * h as f32) as usize);
    let mut seed = 0x9e37_79b9_u32;
    loop {
        for y in y0..y1 {
            for x in x0..x1 {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let n = |k: u32, base: u8| (base as i32 + ((seed >> k) & 0x7f) as i32 - 64).clamp(0, 255) as u8;
                px[(y * w + x) * 4..][..4].copy_from_slice(&[n(0, c[2]), n(8, c[1]), n(16, c[0]), 0xff]);
            }
        }
        surf.attach(Some(&buf), 0, 0);
        surf.damage_buffer(x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32);
        surf.commit();
        conn.flush().unwrap();
        q.dispatch_pending(&mut s).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}
