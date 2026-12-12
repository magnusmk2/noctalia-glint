//! Screen capture through wlr-screencopy into shared memory, in-process.
//!
//! Only the requested region of one output is copied, so a 20 % band costs about a
//! fifth of a full-frame readback. Buffers are reused while the region size is unchanged.

use crate::color::{FrameView, PixelFormat, Rect};
use memmap2::MmapMut;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::xdg::xdg_output::zv1::client::{zxdg_output_manager_v1, zxdg_output_v1};
use wayland_protocols_wlr::screencopy::v1::client::{zwlr_screencopy_frame_v1, zwlr_screencopy_manager_v1};

#[derive(Default, Clone, Debug)]
pub struct OutputInfo {
    pub name: String,
    pub logical_w: i32,
    pub logical_h: i32,
    /// wl_output transform: 0 normal, 1 90, 2 180, 3 270, 4..7 flipped variants.
    pub transform: u32,
}

struct Output {
    wl: wl_output::WlOutput,
    info: OutputInfo,
}

#[derive(Default)]
struct FrameState {
    shm: Option<(wl_shm::Format, u32, u32, u32)>,
    info_done: bool,
    y_invert: bool,
    ready: bool,
    failed: bool,
}

struct State {
    outputs: Vec<Output>,
    frame: FrameState,
    manager_version: u32,
}

struct Buffer {
    key: (u32, u32, u32, u32),
    map: MmapMut,
    wl: wl_buffer::WlBuffer,
    _pool: wl_shm_pool::WlShmPool,
}

pub struct Capturer {
    _conn: Connection,
    queue: EventQueue<State>,
    qh: QueueHandle<State>,
    state: State,
    shm: wl_shm::WlShm,
    manager: zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
    buffers: Vec<Buffer>,
}

pub struct Captured<'a> {
    pub view: FrameView<'a>,
}

fn format_of(f: wl_shm::Format) -> Option<PixelFormat> {
    use wl_shm::Format as F;
    match f {
        F::Xrgb8888 | F::Argb8888 => Some(PixelFormat::Xrgb8888),
        F::Xbgr8888 | F::Abgr8888 => Some(PixelFormat::Xbgr8888),
        F::Xrgb2101010 | F::Argb2101010 => Some(PixelFormat::Xrgb2101010),
        F::Xbgr2101010 | F::Abgr2101010 => Some(PixelFormat::Xbgr2101010),
        _ => None,
    }
}

impl Capturer {
    pub fn new() -> Result<Capturer, String> {
        let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland session: {e}"))?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let qh = queue.handle();
        let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).map_err(|_| "compositor has no wl_shm")?;
        let manager: zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 =
            globals.bind(&qh, 1..=3, ()).map_err(|_| "compositor does not offer wlr-screencopy")?;
        let xdg: Option<zxdg_output_manager_v1::ZxdgOutputManagerV1> = globals.bind(&qh, 2..=3, ()).ok();
        let mut state = State { outputs: Vec::new(), frame: FrameState::default(), manager_version: manager.version() };
        let wanted: Vec<(u32, u32)> = globals.contents().with_list(|l| l.iter().filter(|g| g.interface == "wl_output").map(|g| (g.name, g.version)).collect());
        for (i, (name, version)) in wanted.into_iter().enumerate() {
            let wl = globals.registry().bind::<wl_output::WlOutput, _, _>(name, version.min(4), &qh, i);
            state.outputs.push(Output { wl, info: OutputInfo::default() });
        }
        queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
        if let Some(x) = &xdg {
            for (i, o) in state.outputs.iter().enumerate() {
                x.get_xdg_output(&o.wl, &qh, i);
            }
            queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
        }
        Ok(Capturer { _conn: conn, queue, qh, state, shm, manager, buffers: Vec::new() })
    }

    pub fn outputs(&self) -> Vec<OutputInfo> {
        self.state.outputs.iter().map(|o| o.info.clone()).collect()
    }

    fn dispatch_until(&mut self, done: impl Fn(&FrameState) -> bool, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            self.queue.dispatch_pending(&mut self.state).map_err(|e| e.to_string())?;
            if done(&self.state.frame) || self.state.frame.failed {
                return Ok(());
            }
            self.queue.flush().map_err(|e| e.to_string())?;
            let Some(guard) = self.queue.prepare_read() else { continue };
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("compositor did not answer the capture request".into());
            }
            let mut pfd = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
            let n = unsafe { libc::poll(&mut pfd, 1, left.as_millis().min(i32::MAX as u128) as i32) };
            if n > 0 {
                guard.read().map_err(|e| e.to_string())?;
            }
        }
    }

    /// Capture `rect` (normalised to the output) of the named output.
    pub fn capture(&mut self, output: &str, rect: Rect) -> Result<Captured<'_>, String> {
        let o = self.state.outputs.iter().find(|o| o.info.name == output).ok_or_else(|| format!("display {output} not found"))?;
        let transform = o.info.transform;
        let (lw, lh) = (o.info.logical_w.max(1), o.info.logical_h.max(1));
        let x = (rect.x0 * lw as f32).floor() as i32;
        let y = (rect.y0 * lh as f32).floor() as i32;
        let w = ((rect.x1 * lw as f32).ceil() as i32 - x).max(1);
        let h = ((rect.y1 * lh as f32).ceil() as i32 - y).max(1);
        self.state.frame = FrameState::default();
        let frame = self.manager.capture_output_region(0, &o.wl, x, y, w, h, &self.qh, ());
        let v3 = self.state.manager_version >= 3;
        let res = self.finish(&frame, v3);
        frame.destroy();
        let idx = res?;
        let b = &self.buffers[idx];
        let (format, width, height, stride) = b.key;
        let format = format_of(wl_shm::Format::try_from(format).map_err(|_| "unknown format")?).ok_or("unsupported pixel format")?;
        Ok(Captured { view: FrameView { data: &b.map[..], width, height, stride, format, y_invert: self.state.frame.y_invert, transform } })
    }

    fn finish(&mut self, frame: &zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1, v3: bool) -> Result<usize, String> {
        let t = Duration::from_millis(500);
        self.dispatch_until(|f| if v3 { f.info_done } else { f.shm.is_some() }, t)?;
        let (format, width, height, stride) = self.state.frame.shm.ok_or("compositor offered no shared-memory buffer")?;
        if self.state.frame.failed {
            return Err("capture failed".into());
        }
        format_of(format).ok_or_else(|| format!("unsupported pixel format {format:?}"))?;
        let key = (u32::from(format), width, height, stride);
        let idx = match self.buffers.iter().position(|b| b.key == key) {
            Some(i) => i,
            None => {
                if self.buffers.len() >= 3 {
                    let old = self.buffers.remove(0);
                    old.wl.destroy();
                }
                self.buffers.push(self.alloc(format, width, height, stride)?);
                self.buffers.len() - 1
            }
        };
        frame.copy(&self.buffers[idx].wl);
        self.dispatch_until(|f| f.ready, t)?;
        if self.state.frame.failed {
            return Err("capture failed".into());
        }
        Ok(idx)
    }

    fn alloc(&self, format: wl_shm::Format, width: u32, height: u32, stride: u32) -> Result<Buffer, String> {
        let size = (stride * height) as usize;
        let fd = unsafe { libc::memfd_create(c"glint-capture".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err("memfd_create failed".into());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let file = std::fs::File::from(fd);
        file.set_len(size as u64).map_err(|e| e.to_string())?;
        let map = unsafe { MmapMut::map_mut(&file) }.map_err(|e| e.to_string())?;
        let pool = self.shm.create_pool(file.as_fd(), size as i32, &self.qh, ());
        let wl = pool.create_buffer(0, width as i32, height as i32, stride as i32, format, &self.qh, ());
        Ok(Buffer { key: (u32::from(format), width, height, stride), map, wl, _pool: pool })
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<wl_output::WlOutput, usize> for State {
    fn event(s: &mut Self, _: &wl_output::WlOutput, e: wl_output::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        let Some(o) = s.outputs.get_mut(*i) else { return };
        match e {
            wl_output::Event::Name { name } => o.info.name = name,
            wl_output::Event::Geometry { transform: WEnum::Value(t), .. } => o.info.transform = u32::from(t),
            wl_output::Event::Mode { width, height, .. } if o.info.logical_w == 0 => {
                o.info.logical_w = width;
                o.info.logical_h = height;
            }
            _ => {}
        }
    }
}

impl Dispatch<zxdg_output_v1::ZxdgOutputV1, usize> for State {
    fn event(s: &mut Self, _: &zxdg_output_v1::ZxdgOutputV1, e: zxdg_output_v1::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let (Some(o), zxdg_output_v1::Event::LogicalSize { width, height }) = (s.outputs.get_mut(*i), e) {
            o.info.logical_w = width;
            o.info.logical_h = height;
        }
    }
}

impl Dispatch<zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1, ()> for State {
    fn event(s: &mut Self, _: &zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1, e: zwlr_screencopy_frame_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use zwlr_screencopy_frame_v1::Event as E;
        let f = &mut s.frame;
        match e {
            E::Buffer { format: WEnum::Value(format), width, height, stride } if format_of(format).is_some() || f.shm.is_none() => {
                f.shm = Some((format, width, height, stride));
            }
            E::BufferDone => f.info_done = true,
            E::Flags { flags: WEnum::Value(fl) } => f.y_invert = fl.contains(zwlr_screencopy_frame_v1::Flags::YInvert),
            E::Ready { .. } => f.ready = true,
            E::Failed => f.failed = true,
            _ => {}
        }
    }
}

macro_rules! ignore {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for State {
            fn event(_: &mut Self, _: &$t, _: <$t as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore!(
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_buffer::WlBuffer,
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
    zxdg_output_manager_v1::ZxdgOutputManagerV1
);
