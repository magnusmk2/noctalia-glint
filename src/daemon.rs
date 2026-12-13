//! The daemon: a control socket, one sync session thread, and the status files the
//! Noctalia plugin reads. Idle, it blocks in poll() and costs nothing.

use crate::auto::{Auto, Sticky};
use crate::bars::Detector;
use crate::bridge::{Bridge, unhex};
use crate::capture::Capturer;
use crate::color::{self, Rect, Rgb, Smoother};
use crate::config::{self, Capture, OnStop, Settings};
use crate::huestream;
use crate::hypr;
use crate::mapping::{self, Area, Region};
use crate::preview;
use crate::stream::Streamer;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

static TERM: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    TERM.store(true, Ordering::SeqCst);
}

#[derive(Clone, Default)]
pub struct Status {
    pub state: &'static str,
    pub message: String,
    pub area_id: String,
    pub area_name: String,
    pub output: String,
    pub fps: f32,
    pub colors: Vec<String>,
    pub widths: Vec<f32>,
    pub content: Option<Rect>,
    pub capture_ms: f32,
    pub cpu: f32,
    /// Sampled zones and their colours, for the preview (not in the status file).
    pub bands: Vec<(Rect, [u8; 3])>,
}

struct Shared {
    dir: PathBuf,
    run: PathBuf,
    settings: Mutex<Settings>,
    rev: AtomicU64,
    status: Mutex<Status>,
    stop: AtomicBool,
    session: Mutex<Option<JoinHandle<()>>>,
    /// Set when Identify interrupted a running sync; an explicit stop clears it.
    resume: AtomicBool,
    /// Box being dragged in the panel, shown in the preview until it is set or 3 s pass.
    draft: Mutex<Option<(Rect, Instant)>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Sync,
    Identify,
}

pub fn transform_name(t: u32) -> &'static str {
    ["normal", "90", "180", "270", "flipped", "flipped-90", "flipped-180", "flipped-270"].get(t as usize).copied().unwrap_or("normal")
}

/// Status as key=value lines: the contract with the plugin. No secrets.
pub fn format_status(st: &Status, s: &Settings, paired: bool) -> String {
    let content = st.content.map(|r| format!("{:.3},{:.3},{:.3},{:.3}", r.x0, r.y0, r.x1, r.y1)).unwrap_or_default();
    let word = |v: &dyn erased::Word| v.word();
    let mut out = String::from("v=1\n");
    let mut kv = |k: &str, v: String| {
        out.push_str(k);
        out.push('=');
        out.push_str(&v.replace('\n', " "));
        out.push('\n');
    };
    kv("state", if st.state.is_empty() { "idle".into() } else { st.state.into() });
    kv("message", st.message.clone());
    kv("paired", (paired as u8).to_string());
    kv("area", st.area_id.clone());
    kv("area_name", st.area_name.clone());
    kv("output", st.output.clone());
    kv("fps", format!("{:.1}", st.fps));
    kv("colors", st.colors.join(","));
    kv("widths", st.widths.iter().map(|w| format!("{w:.4}")).collect::<Vec<_>>().join(","));
    kv("content", content);
    kv("capture_ms", format!("{:.2}", st.capture_ms));
    kv("cpu", format!("{:.1}", st.cpu));
    kv("set_area", s.area.clone().unwrap_or_default());
    kv("set_output", s.output.clone().unwrap_or_default());
    kv("set_fps", s.fps.to_string());
    kv("intensity", word(&s.intensity));
    kv("brightness", s.brightness.to_string());
    kv("saturation", s.saturation.to_string());
    kv("gamma", s.gamma.to_string());
    kv("mode", word(&s.mode));
    kv("black_bars", if s.black_bars { "on" } else { "off" }.into());
    kv("on_stop", word(&s.on_stop));
    kv("edge", word(&s.layout.edge));
    kv("depth", ((s.layout.depth * 100.0).round() as u32).to_string());
    kv("reverse", if s.layout.reverse { "on" } else { "off" }.into());
    kv("widths_mode", word(&s.layout.widths));
    kv("channels", if s.single { "single" } else { "each" }.into());
    kv("region", word(&s.capture));
    kv("redetect", s.redetect.to_string());
    kv("box", s.custom.iter().map(|v| format!("{v:.3}")).collect::<Vec<_>>().join(","));
    out
}

mod erased {
    /// Serialise a unit enum to its lowercase serde name.
    pub trait Word {
        fn word(&self) -> String;
    }
    impl<T: serde::Serialize> Word for T {
        fn word(&self) -> String {
            serde_json::to_value(self).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
        }
    }
}

impl Shared {
    fn set_status(&self, f: impl FnOnce(&mut Status)) {
        f(&mut self.status.lock().unwrap());
        self.write_status();
    }

    fn write_status(&self) {
        let st = self.status.lock().unwrap().clone();
        let s = self.settings.lock().unwrap().clone();
        let paired = self.dir.join("bridge.toml").exists();
        let _ = config::write_atomic(&self.run.join("status"), &format_status(&st, &s, paired), false);
    }

    fn running(&self) -> bool {
        self.session.lock().unwrap().as_ref().is_some_and(|h| !h.is_finished())
    }
}

fn bridge_from(dir: &std::path::Path) -> Result<(Bridge, config::Credentials), String> {
    let c = config::load_credentials(dir)?;
    Ok((Bridge { ip: c.bridge_ip.clone(), app_key: c.app_key.clone(), pin: c.cert_sha256.clone() }, c))
}

/// Areas and displays for the plugin's pickers:
/// `area\t<id>\t<name>\t<channels>\t<status>` and `output\t<name>\t<WxH>\t<transform>` (normal, 90, 180, 270, flipped, flipped-90…).
/// Displays are written even when the bridge cannot be reached; its error is returned after.
fn write_catalog(sh: &Shared) -> Result<(), String> {
    let mut out = String::from("v=1\n");
    let areas = bridge_from(&sh.dir).and_then(|(b, _)| b.get("entertainment_configuration"));
    for a in areas.as_deref().unwrap_or_default() {
        let name = a["metadata"]["name"].as_str().unwrap_or("?").replace(['\t', '\n'], " ");
        let n = a["channels"].as_array().map_or(0, |c| c.len());
        out.push_str(&format!("area\t{}\t{}\t{}\t{}\n", a["id"].as_str().unwrap_or(""), name, n, a["status"].as_str().unwrap_or("")));
    }
    if let Ok(c) = Capturer::new() {
        for o in c.outputs() {
            out.push_str(&format!("output\t{}\t{}x{}\t{}\n", o.name, o.logical_w, o.logical_h, transform_name(o.transform)));
        }
    }
    config::write_atomic(&sh.run.join("catalog"), &out, false).map_err(|e| e.to_string())?;
    areas.map(|_| ())
}

pub fn run() -> Result<(), String> {
    let dir = config::config_dir();
    let run = config::runtime_dir();
    std::fs::create_dir_all(&run).map_err(|e| e.to_string())?;
    let sock = run.join("control.sock");
    if UnixStream::connect(&sock).is_ok() {
        eprintln!("glint daemon already running");
        return Ok(());
    }
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).map_err(|e| format!("{}: {e}", sock.display()))?;
    unsafe {
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
    }
    let sh = Arc::new(Shared {
        settings: Mutex::new(config::load_settings(&dir)),
        dir,
        run,
        rev: AtomicU64::new(0),
        status: Mutex::new(Status::default()),
        stop: AtomicBool::new(false),
        session: Mutex::new(None),
        resume: AtomicBool::new(false),
        draft: Mutex::new(None),
    });
    let view_sh = sh.clone();
    if let Err(e) = preview::serve(&sh.run.join("preview.sock"), move || preview_view(&view_sh)) {
        eprintln!("{e}");
    }
    sh.write_status();
    if let Err(e) = write_catalog(&sh) {
        eprintln!("catalog: {e}");
    }
    let fd = listener.as_raw_fd();
    while !TERM.load(Ordering::SeqCst) {
        let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        if unsafe { libc::poll(&mut pfd, 1, -1) } <= 0 {
            continue; // EINTR from a signal: the loop condition decides
        }
        let Ok((conn, _)) = listener.accept() else { continue };
        if handle(&sh, conn) {
            break;
        }
    }
    stop_session(&sh);
    let _ = std::fs::remove_file(&sock);
    let _ = std::fs::remove_file(sh.run.join("preview.sock"));
    sh.set_status(|s| *s = Status { state: "stopped", ..Default::default() });
    Ok(())
}

fn stop_session(sh: &Arc<Shared>) {
    sh.resume.store(false, Ordering::SeqCst);
    sh.stop.store(true, Ordering::SeqCst);
    // Take the handle first: joining while holding the lock would block every `running()`.
    let h = sh.session.lock().unwrap().take();
    if let Some(h) = h {
        let _ = h.join();
    }
}

fn start_session(sh: &Arc<Shared>, kind: Kind) -> Result<(), String> {
    if sh.running() {
        return Err("already running".into());
    }
    let h = sh.session.lock().unwrap().take();
    if let Some(h) = h {
        let _ = h.join();
    }
    config::load_credentials(&sh.dir)?;
    sh.stop.store(false, Ordering::SeqCst);
    let s2 = sh.clone();
    let h = std::thread::Builder::new()
        .name("glint-session".into())
        .spawn(move || {
            s2.set_status(|s| *s = Status { state: "starting", ..Default::default() });
            // A bug must not leave the status claiming "streaming": report it instead.
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| session(&s2, kind)))
                .unwrap_or_else(|_| Err("internal error in the sync session (see the log)".into()));
            s2.set_status(|s| {
                let keep = std::mem::take(&mut s.area_name);
                *s = Status { area_name: keep, ..Default::default() };
                match res {
                    Ok(()) => s.state = "idle",
                    Err(e) => {
                        eprintln!("session: {e}");
                        s.state = "error";
                        s.message = e;
                    }
                }
            });
        })
        .map_err(|e| e.to_string())?;
    *sh.session.lock().unwrap() = Some(h);
    Ok(())
}

/// Identify the channels. If sync was running, it pauses and resumes afterwards.
fn identify(sh: &Arc<Shared>) -> Result<String, String> {
    let was_running = sh.running();
    if was_running {
        stop_session(sh);
    }
    start_session(sh, Kind::Identify)?;
    if was_running {
        sh.resume.store(true, Ordering::SeqCst);
        let sh = sh.clone();
        std::thread::spawn(move || {
            while sh.running() {
                std::thread::sleep(Duration::from_millis(100));
            }
            if sh.resume.swap(false, Ordering::SeqCst) {
                let _ = start_session(&sh, Kind::Sync);
            }
        });
    }
    Ok(String::new())
}

/// The preview shows the synced display with its zones; idle, the chosen display and the box.
fn preview_view(sh: &Shared) -> preview::View {
    let st = sh.status.lock().unwrap().clone();
    let s = sh.settings.lock().unwrap().clone();
    let live = st.state == "streaming" && !st.output.is_empty();
    let mut outlines = Vec::new();
    if live {
        if let Some(c) = st.content.filter(|c| *c != Rect::FULL) {
            outlines.push((c, [255, 255, 255], true));
        }
        outlines.extend(st.bands.iter().map(|(r, c)| (*r, *c, false)));
    } else if s.capture == Capture::Custom {
        outlines.push((s.custom_rect(), [255, 255, 255], true));
    }
    let draft = *sh.draft.lock().unwrap();
    if let Some((r, _)) = draft.filter(|(_, at)| at.elapsed() < Duration::from_secs(3)) {
        outlines.push((r, [255, 210, 0], false));
    }
    preview::View { output: if live { Some(st.output) } else { s.output }, outlines }
}

/// Handle one client; returns true to quit.
fn handle(sh: &Arc<Shared>, conn: UnixStream) -> bool {
    conn.set_read_timeout(Some(Duration::from_secs(2))).ok();
    let mut line = String::new();
    let mut r = BufReader::new(&conn);
    if r.read_line(&mut line).is_err() {
        return false;
    }
    let args: Vec<&str> = line.split_whitespace().collect();
    let reply = |res: Result<String, String>| {
        let text = match res {
            Ok(body) => format!("ok\n{body}"),
            Err(e) => format!("error {e}\n"),
        };
        let _ = (&conn).write_all(text.as_bytes());
    };
    match args.as_slice() {
        ["start"] => reply(start_session(sh, Kind::Sync).map(|_| String::new())),
        ["identify"] => reply(identify(sh)),
        ["stop"] => {
            stop_session(sh);
            // Stopping also clears a previous error back to idle.
            sh.set_status(|st| if st.state == "error" { *st = Status { state: "idle", ..Default::default() } });
            reply(Ok(String::new()))
        }
        ["toggle"] => {
            if sh.running() {
                stop_session(sh);
                reply(Ok("stopped\n".into()))
            } else {
                reply(start_session(sh, Kind::Sync).map(|_| "started\n".into()))
            }
        }
        ["status"] => {
            sh.write_status();
            reply(Ok(std::fs::read_to_string(sh.run.join("status")).unwrap_or_default()))
        }
        ["refresh"] => {
            // Re-read settings too: `pair` and `import-huectl` write them outside the daemon.
            *sh.settings.lock().unwrap() = config::load_settings(&sh.dir);
            sh.rev.fetch_add(1, Ordering::SeqCst);
            let res = write_catalog(sh).map(|_| String::new());
            sh.write_status();
            reply(res)
        }
        ["set", key, value @ ..] => {
            let value = value.join(" ");
            let res = {
                let mut s = sh.settings.lock().unwrap();
                let before = s.area.clone();
                s.set(key, &value).map(|_| (s.clone(), before != s.area))
            };
            match res {
                Ok((s, area_changed)) => {
                    let saved = config::save_settings(&sh.dir, &s).map_err(|e| format!("saved live but not to disk: {e}"));
                    sh.rev.fetch_add(1, Ordering::SeqCst);
                    if area_changed && sh.running() {
                        stop_session(sh);
                        let _ = start_session(sh, Kind::Sync);
                    }
                    sh.write_status();
                    reply(saved.map(|_| String::new()))
                }
                Err(e) => reply(Err(e)),
            }
        }
        ["draft", value @ ..] => {
            let res = match value.join(" ").as_str() {
                "clear" => Ok(None),
                v => config::parse_box(v).map(|[x0, y0, x1, y1]| Some((Rect::new(x0, y0, x1, y1), Instant::now()))),
            };
            reply(res.map(|d| {
                *sh.draft.lock().unwrap() = d;
                String::new()
            }))
        }
        ["quit"] => {
            reply(Ok(String::new()));
            return true;
        }
        _ => reply(Err(format!("unknown command: {}", line.trim()))),
    }
    false
}

/// Light state saved before streaming, for restore-on-stop.
fn snapshot(b: &Bridge, lights: &[String]) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for id in lights {
        let Ok(v) = b.get(&format!("light/{id}")) else { continue };
        let Some(l) = v.first() else { continue };
        let on = l["on"]["on"].as_bool().unwrap_or(false);
        let mut body = json!({"on": {"on": on}});
        if on {
            if let Some(br) = l["dimming"]["brightness"].as_f64() {
                body["dimming"] = json!({"brightness": br});
            }
            let points = l["gradient"]["points"].as_array().filter(|p| p.len() >= 2);
            if let Some(p) = points {
                body["gradient"] = json!({"points": p.iter().map(|x| json!({"color": {"xy": x["color"]["xy"]}})).collect::<Vec<_>>()});
            } else if l["color_temperature"]["mirek_valid"].as_bool() == Some(true) {
                body["color_temperature"] = json!({"mirek": l["color_temperature"]["mirek"]});
            } else if l["color"]["xy"].is_object() {
                body["color"] = json!({"xy": l["color"]["xy"]});
            }
        }
        out.push((id.clone(), body));
    }
    out
}

fn proc_cpu_ticks() -> u64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let after = s.rsplit(')').next().unwrap_or("");
    let f: Vec<&str> = after.split_whitespace().collect();
    f.get(11).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) + f.get(12).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0)
}

fn pick_area(b: &Bridge, wanted: Option<&str>) -> Result<Area, String> {
    let confs = b.get("entertainment_configuration")?;
    let conf = match wanted {
        Some(id) => confs.iter().find(|c| c["id"].as_str() == Some(id)).ok_or("the saved entertainment area no longer exists")?,
        None => confs.first().ok_or("the bridge has no entertainment areas; create one in the Hue app")?,
    };
    let services = b.get("entertainment")?;
    mapping::parse_area(conf, &services).ok_or_else(|| "could not read the entertainment area".to_string())
}

fn session(sh: &Arc<Shared>, kind: Kind) -> Result<(), String> {
    let (b, creds) = bridge_from(&sh.dir)?;
    let mut s = sh.settings.lock().unwrap().clone();
    let area = pick_area(&b, s.area.as_deref())?;
    if area.active {
        return Err(format!("{} is already streaming from another app", area.name));
    }
    let on_stop = if kind == Kind::Identify { OnStop::Restore } else { s.on_stop };
    let saved = if on_stop == OnStop::Restore { snapshot(&b, &area.lights) } else { Vec::new() };
    let mut capturer = if kind == Kind::Sync { Some(Capturer::new()?) } else { None };
    let output = match (&capturer, &s.output) {
        (Some(c), Some(o)) if c.outputs().iter().any(|x| &x.name == o) => o.clone(),
        (Some(c), _) => c.outputs().iter().find(|o| o.transform == 0).or(c.outputs().first()).map(|o| o.name.clone()).ok_or("no display found")?,
        (None, _) => String::new(),
    };
    let target = format!("entertainment_configuration/{}", area.id);
    b.put(&target, &json!({"action": "start"}))?;
    let psk = unhex(&creds.client_key).ok_or("client key is not hex")?;
    let mut streamer = match Streamer::connect(&creds.bridge_ip, &creds.app_key, psk) {
        Ok(st) => st,
        Err(e) => {
            let _ = b.put(&target, &json!({"action": "stop"}));
            return Err(e);
        }
    };
    let regions = mapping::resolve(&area, &s.layout);
    sh.set_status(|st| {
        st.state = if kind == Kind::Sync { "streaming" } else { "identifying" };
        st.area_id = area.id.clone();
        st.area_name = area.name.clone();
        st.output = output.clone();
        st.widths = regions.iter().map(|r| r.rect.w()).collect();
    });
    let result = match kind {
        Kind::Sync => sync_loop(sh, &mut s, &area, &output, capturer.as_mut().unwrap(), &mut streamer),
        Kind::Identify => identify_loop(sh, &area, &regions, &mut streamer),
    };
    let owned = result.is_ok();
    streamer.close();
    let stopped = b.put(&target, &json!({"action": "stop"}));
    // Restore only after a clean, owned session: never over another controller.
    if owned && stopped.is_ok() {
        match on_stop {
            OnStop::Restore => {
                for (id, body) in &saved {
                    let _ = b.put(&format!("light/{id}"), body);
                }
            }
            OnStop::Off => {
                for id in &area.lights {
                    let _ = b.put(&format!("light/{id}"), &json!({"on": {"on": false}}));
                }
            }
            OnStop::Leave => {}
        }
    }
    result.and(stopped)
}

fn send(streamer: &mut Streamer, buf: &mut Vec<u8>, area: &Area, seq: &mut u8, chans: &[(u8, [u16; 3])]) -> Result<(), String> {
    huestream::encode_rgb(buf, &area.id, *seq, chans);
    *seq = seq.wrapping_add(1);
    streamer.send(buf)
}

fn identify_loop(sh: &Shared, area: &Area, regions: &[Region], streamer: &mut Streamer) -> Result<(), String> {
    let (mut buf, mut seq) = (Vec::new(), 0u8);
    let on = color::to_wire(Rgb { r: 0.6, g: 0.6, b: 0.6 }, 1.0);
    for (i, r) in regions.iter().enumerate() {
        let chans: Vec<_> = area.channels.iter().map(|c| (c.id, if c.id == r.channel { on } else { [0; 3] })).collect();
        sh.set_status(|st| st.colors = regions.iter().enumerate().map(|(j, _)| if i == j { "#c8c8c8".into() } else { "#000000".into() }).collect());
        let until = Instant::now() + Duration::from_millis(900);
        while Instant::now() < until {
            if sh.stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            send(streamer, &mut buf, area, &mut seq, &chans)?;
            std::thread::sleep(Duration::from_millis(40));
        }
    }
    Ok(())
}

/// Feed Auto a full-display frame; every fourth frame (~2 s) look for the picture again,
/// kept inside its window when Hyprland says where the windows are.
fn look_for_picture(cap: &mut Capturer, output: &str, auto: &mut Auto, sticky: &mut Sticky, windows: Option<&hypr::Windows>, redetect: u32) {
    let Ok(c) = cap.capture(output, Rect::FULL) else { return };
    auto.feed(&c.view);
    if auto.frames() < 4 || !auto.frames().is_multiple_of(4) {
        return;
    }
    let found = auto.find().map(|f| windows.and_then(|w| w.around(f)).and_then(|w| f.intersect(w)).unwrap_or(f));
    sticky.offer(found, (redetect / 2).max(2)); // looks are ~2 s apart
}

fn sync_loop(sh: &Shared, s: &mut Settings, area: &Area, output: &str, cap: &mut Capturer, streamer: &mut Streamer) -> Result<(), String> {
    let mut rev = sh.rev.load(Ordering::SeqCst);
    let mut regions = mapping::resolve(area, &s.layout);
    let mut output = output.to_string();
    let mut auto_output = output.clone();
    let mut look = s.look();
    let mut mode = s.sample_mode();
    let mut smoother = Smoother::default();
    let mut detector = Detector::default();
    let (mut buf, mut seq) = (Vec::new(), 0u8);
    let mut targets: Vec<Rgb> = vec![Rgb::BLACK; regions.len()];
    let mut last_wire: Vec<(u8, [u16; 3])> = regions.iter().map(|r| (r.channel, [0; 3])).collect();
    let t0 = Instant::now();
    let mut last = t0;
    let mut last_probe = t0.checked_sub(Duration::from_secs(1)).unwrap_or(t0);
    let (mut probe_rows, mut bar_rows, mut bar_cols) = (false, Vec::new(), Vec::new());
    let (mut auto, mut sticky, mut last_look) = (Auto::default(), Sticky::default(), t0.checked_sub(Duration::from_secs(1)).unwrap_or(t0));
    // Hyprland's view of the display, asked once a second while in Auto.
    let (mut windows, mut last_ask) = (None::<hypr::Windows>, last_look);
    let mut next_frame = t0;
    let mut last_status = t0;
    let mut failing_since: Option<Instant> = None;
    let (mut frames, mut cap_total) = (0u32, 0f32);
    let mut cpu_mark = (t0, proc_cpu_ticks());
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f32;

    while !sh.stop.load(Ordering::SeqCst) {
        let frame_start = Instant::now();
        let r = sh.rev.load(Ordering::SeqCst);
        if r != rev {
            rev = r;
            *s = sh.settings.lock().unwrap().clone();
            regions = mapping::resolve(area, &s.layout);
            look = s.look();
            mode = s.sample_mode();
            if let Some(wanted) = s.output.clone() {
                // A display plugged in after sync started is unknown to this capturer: rescan.
                if !cap.outputs().iter().any(|x| x.name == wanted) {
                    *cap = Capturer::new()?;
                }
                if cap.outputs().iter().any(|x| x.name == wanted) {
                    output = wanted;
                    sh.set_status(|st| { st.output = output.clone(); st.message.clear(); });
                } else {
                    let msg = format!("display {wanted} not found; still syncing {output}");
                    sh.set_status(|st| st.message = msg);
                }
            }
            if !s.black_bars {
                detector = Detector::default();
            }
            if s.capture != Capture::Auto || output != auto_output {
                (auto, sticky, windows) = (Auto::default(), Sticky::default(), None);
                auto_output = output.clone();
            }
            targets.resize(regions.len(), Rgb::BLACK);
        }
        let now_ms = t0.elapsed().as_secs_f32() * 1000.0;
        // The part of the display the band is laid out in.
        let frame = match s.capture {
            Capture::Band => Rect::FULL,
            Capture::Custom => s.custom_rect(),
            Capture::Auto => {
                if frame_start - last_ask >= Duration::from_secs(1) {
                    last_ask = frame_start;
                    let was = windows.as_ref().is_some_and(|w| w.fullscreen);
                    windows = hypr::windows(&output);
                    if was && !windows.as_ref().is_some_and(|w| w.fullscreen) {
                        detector = Detector::default();
                    }
                }
                if windows.as_ref().is_some_and(|w| w.fullscreen) {
                    Rect::FULL // a fullscreen window is the picture; only black bars come off
                } else {
                    if frame_start - last_look >= Duration::from_millis(500) {
                        last_look = frame_start;
                        look_for_picture(cap, &output, &mut auto, &mut sticky, windows.as_ref(), s.redetect);
                    }
                    sticky.current().unwrap_or(Rect::FULL)
                }
            }
        };
        // Auto leaves bars out itself (they do not move), except over a fullscreen window.
        let bars = s.black_bars && (s.capture != Capture::Auto || windows.as_ref().is_some_and(|w| w.fullscreen));
        // Each capture waits for a compositor frame, so probe one axis per tick, alternating.
        if bars && frame_start - last_probe >= Duration::from_millis(250) {
            last_probe = frame_start;
            probe_rows = !probe_rows;
            let (strip, rows, cols) = if probe_rows { (Rect::new(0.45, 0.0, 0.55, 1.0), 120, 1) } else { (Rect::new(0.0, 0.45, 1.0, 0.55), 1, 120) };
            if let Ok(c) = cap.capture(&output, frame.place(strip)) {
                let (r, c) = color::profiles(&c.view, Rect::FULL, rows, cols);
                if probe_rows { bar_rows = r } else { bar_cols = c }
                if !bar_rows.is_empty() && !bar_cols.is_empty() {
                    detector.update(now_ms, &bar_rows, &bar_cols);
                }
            }
        }
        let content = frame.place(if bars { detector.applied() } else { Rect::FULL });
        let placed: Vec<Rect> = regions.iter().map(|r| content.place(r.rect)).collect();
        let union = placed.iter().copied().reduce(Rect::union).unwrap_or(Rect::FULL);
        let cap_start = Instant::now();
        match cap.capture(&output, union) {
            Ok(c) => {
                if s.single {
                    // One colour for the whole band, sent to every channel.
                    let one = color::adjust(color::sample(&c.view, Rect::FULL, mode), &look);
                    targets.iter_mut().for_each(|t| *t = one);
                } else {
                    for (t, p) in targets.iter_mut().zip(&placed) {
                        *t = color::adjust(color::sample(&c.view, union.relative(*p), mode), &look);
                    }
                }
                cap_total += cap_start.elapsed().as_secs_f32() * 1000.0;
                frames += 1;
                failing_since = None;
            }
            Err(e) => {
                let since = *failing_since.get_or_insert(frame_start);
                if since.elapsed() > Duration::from_secs(10) {
                    return Err(format!("screen capture keeps failing: {e}"));
                }
            }
        }
        let dt = (frame_start - last).as_secs_f32() * 1000.0;
        last = frame_start;
        let out = smoother.step(&targets, dt, &look);
        last_wire = regions.iter().zip(out).map(|(r, c)| (r.channel, color::to_wire(*c, look.gamma))).collect();
        send(streamer, &mut buf, area, &mut seq, &last_wire)?;

        if frame_start - last_status >= Duration::from_millis(250) {
            let elapsed = (frame_start - last_status).as_secs_f32();
            last_status = frame_start;
            let (fps, cms) = (frames as f32 / elapsed, if frames > 0 { cap_total / frames as f32 } else { 0.0 });
            frames = 0;
            cap_total = 0.0;
            let mut cpu = None;
            if cpu_mark.0.elapsed() >= Duration::from_secs(2) {
                let t = proc_cpu_ticks();
                cpu = Some((t - cpu_mark.1) as f32 / ticks / cpu_mark.0.elapsed().as_secs_f32() * 100.0);
                cpu_mark = (Instant::now(), t);
            }
            let colors: Vec<String> = out.iter().map(|c| c.hex()).collect();
            let bands: Vec<(Rect, [u8; 3])> = placed.iter().zip(out).map(|(r, c)| (*r, c.srgb8())).collect();
            let widths: Vec<f32> = regions.iter().map(|r| r.rect.w()).collect();
            let out_name = output.clone();
            sh.set_status(|st| {
                st.fps = fps;
                st.capture_ms = cms;
                st.colors = colors;
                st.widths = widths;
                st.output = out_name;
                st.content = Some(content);
                st.bands = bands;
                if let Some(c) = cpu {
                    st.cpu = c;
                }
            });
        }
        // Absolute schedule: a slow frame is made up by the next instead of drifting the rate.
        next_frame += Duration::from_secs_f32(1.0 / s.fps.max(1) as f32);
        let now = Instant::now();
        match next_frame.checked_duration_since(now) {
            Some(left) => std::thread::sleep(left),
            None if now - next_frame > Duration::from_millis(100) => next_frame = now,
            None => {}
        }
    }
    let _ = last_wire;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_is_flat_kv_without_secrets() {
        let st = Status { state: "streaming", message: "a\nb".into(), colors: vec!["#ff0000".into()], widths: vec![0.375], ..Default::default() };
        let text = format_status(&st, &Settings::default(), true);
        assert!(text.starts_with("v=1\nstate=streaming\nmessage=a b\npaired=1\n"));
        assert!(text.contains("\nintensity=high\n") && text.contains("\nwidths=0.3750\n") && text.contains("\nedge=auto\n"));
        assert!(text.contains("\non_stop=restore\n") && text.contains("\ndepth=20\n"));
        assert!(text.lines().all(|l| l.contains('=')));
        assert!(!text.contains("key"));
    }
}
