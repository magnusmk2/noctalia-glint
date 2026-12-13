//! glint: native screen-to-Hue sync for Wayland, controlled from a Noctalia panel.

mod auto;
mod bars;
mod bridge;
mod capture;
mod color;
mod config;
mod daemon;
mod huestream;
mod hypr;
mod mapping;
mod preview;
mod stream;

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

const USAGE: &str = "usage: glint <command>

  start | stop | toggle     sync the screen to the selected entertainment area
  identify                  light each channel in turn, left to right
  status                    print the daemon status (key=value)
  set <key> <value>         change a setting live (see `glint keys`)
  draft <x0,y0,x1,y1|clear> show a box in the panel preview without saving it
  refresh                   re-read areas and displays for the panel
  probe [display]           read-only diagnostics: displays, area, regions, capture speed, sampled colours
  pair --ip <address>       pair with a bridge (press its link button first)
  import-huectl [file]      reuse a Lumen/huectl pairing and its sync settings
  daemon                    run the daemon (normally started on demand)
  quit                      stop syncing and exit the daemon";

const KEYS: &str = "area <id>  output <name>  fps 10..60
intensity instant|subtle|moderate|high|intense
brightness 1..100  saturation 0..300  gamma 50..300  mode vivid|natural
black_bars on|off  on_stop restore|leave|off
edge auto|bottom|top  depth 2..100  reverse on|off  widths coverage|equal
channels each|single  region band|auto|custom  box x0,y0,x1,y1 (0..1, sets custom)
redetect 5..300 (Auto: seconds before the box shrinks or, with nothing moving, resets)";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    let res = match argv.as_slice() {
        ["daemon"] => daemon::run().map(|_| String::new()),
        ["keys"] => Ok(format!("{KEYS}\n")),
        ["status"] => Ok(status()),
        // Tell a running daemon to re-read credentials and settings (best effort).
        ["pair", "--ip", ip] => pair(ip).inspect(|_| drop(request("refresh"))),
        ["import-huectl"] => import_huectl(None).inspect(|_| drop(request("refresh"))),
        ["import-huectl", path] => import_huectl(Some(path)).inspect(|_| drop(request("refresh"))),
        ["probe"] => probe(None),
        ["probe", display] => probe(Some(display)),
        [cmd @ ("start" | "stop" | "toggle" | "identify" | "refresh" | "quit")] => control(cmd, *cmd != "stop" && *cmd != "quit"),
        ["set", key, value @ ..] if !value.is_empty() => control(&format!("set {key} {}", value.join(" ")), true),
        // Preview-only box while dragging in the panel; never starts the daemon.
        ["draft", value @ ..] if !value.is_empty() => control(&format!("draft {}", value.join(" ")), false),
        _ => Err(USAGE.to_string()),
    };
    match res {
        Ok(out) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("glint: {e}");
            ExitCode::FAILURE
        }
    }
}

fn sock() -> std::path::PathBuf {
    config::runtime_dir().join("control.sock")
}

fn status() -> String {
    match request("status") {
        Ok(body) => body,
        Err(_) => "v=1\nstate=stopped\n".into(),
    }
}

fn request(line: &str) -> Result<String, String> {
    let mut s = UnixStream::connect(sock()).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(15))).ok();
    s.write_all(format!("{line}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut out = String::new();
    s.read_to_string(&mut out).map_err(|e| e.to_string())?;
    match out.split_once('\n') {
        Some(("ok", body)) => Ok(body.to_string()),
        Some((head, _)) => Err(head.strip_prefix("error ").unwrap_or(head).to_string()),
        None => Err("daemon closed the connection".into()),
    }
}

/// Send a command, starting the daemon first if `spawn` and it is not running.
fn control(line: &str, spawn: bool) -> Result<String, String> {
    if UnixStream::connect(sock()).is_err() {
        if !spawn {
            return Ok(String::new()); // nothing running: stop/quit are already true
        }
        start_daemon()?;
    }
    request(line)
}

fn start_daemon() -> Result<(), String> {
    // Prefer the user unit (journal logs, systemd lifecycle); fall back to a detached child.
    let unit = Command::new("systemctl").args(["--user", "start", "glint.service"]).stderr(Stdio::null()).status();
    if !matches!(unit, Ok(s) if s.success()) {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let log_dir = std::env::var_os("XDG_STATE_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state"))
            .join("glint");
        std::fs::create_dir_all(&log_dir).map_err(|e| e.to_string())?;
        let log = std::fs::File::create(log_dir.join("daemon.log")).map_err(|e| e.to_string())?;
        let mut cmd = Command::new(exe);
        cmd.arg("daemon").stdin(Stdio::null()).stdout(log.try_clone().map_err(|e| e.to_string())?).stderr(log);
        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        cmd.spawn().map_err(|e| format!("could not start the daemon: {e}"))?;
    }
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if UnixStream::connect(sock()).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("the daemon did not start; see `journalctl --user -u glint` or ~/.local/state/glint/daemon.log".into())
}

fn pair(ip: &str) -> Result<String, String> {
    let host = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
    let device = format!("glint#{}", host.trim().chars().take(19).collect::<String>());
    eprintln!("Press the link button on the bridge, then wait (30 s)...");
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        match bridge::pair(ip, &device) {
            Ok((app_key, client_key, fp)) => {
                let c = config::Credentials { bridge_ip: ip.into(), app_key, client_key, cert_sha256: Some(fp) };
                config::save_credentials(&config::config_dir(), &c).map_err(|e| e.to_string())?;
                return Ok("paired\n".into());
            }
            Err(e) if Instant::now() > until => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_secs(1)),
        }
    }
}

/// Reuse a huectl (Lumen) pairing and carry over its sync settings. The key is
/// copied into glint's own 0600 file and never printed.
fn import_huectl(path: Option<&str>) -> Result<String, String> {
    let path = path.map(std::path::PathBuf::from).unwrap_or_else(|| {
        std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/huectl/config.json")
    });
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?)
        .map_err(|e| e.to_string())?;
    let field = |k: &str| v[k].as_str().map(String::from).ok_or(format!("{k} missing in {}", path.display()));
    let ip = field("bridge_ip")?;
    let b = bridge::Bridge { ip: ip.clone(), app_key: field("app_key")?, pin: None };
    let fp = b.request("GET", "/clip/v2/resource/bridge", None)?.cert_sha256;
    let c = config::Credentials { bridge_ip: ip, app_key: b.app_key, client_key: field("client_key")?, cert_sha256: Some(fp) };
    let dir = config::config_dir();
    config::save_credentials(&dir, &c).map_err(|e| e.to_string())?;
    let mut s = config::load_settings(&dir);
    let mut notes = Vec::new();
    if let Some(a) = v["sync_area_id"].as_str() {
        s.area = Some(a.into());
    }
    if let Some(o) = v["sync_output"].as_str() {
        s.output = Some(o.into());
    }
    if let Some(f) = v["sync_fps"].as_u64() {
        s.fps = (f as u32).clamp(10, 60);
    }
    if let Some(x) = v["sync_saturation"].as_f64() {
        s.saturation = ((x * 100.0).round() as u32).min(300);
    }
    if let Some(x) = v["sync_brightness"].as_f64() {
        s.brightness = ((if x <= 1.0 { x * 100.0 } else { x }).round() as u32).clamp(1, 100);
    }
    if let Some(x) = v["sync_gamma"].as_f64() {
        s.gamma = ((x * 100.0).round() as u32).clamp(50, 300);
    }
    if let Some(ms) = v["sync_response_ms"].as_f64() {
        s.intensity = match ms as u32 {
            0..=15 => config::Intensity::Instant,
            16..=60 => config::Intensity::Intense,
            61..=140 => config::Intensity::High,
            141..=300 => config::Intensity::Moderate,
            _ => config::Intensity::Subtle,
        };
    }
    s.on_stop = match v["sync_stop_behavior"].as_str() {
        Some("leave") => config::OnStop::Leave,
        Some("off") => config::OnStop::Off,
        _ => config::OnStop::Restore,
    };
    if let Some(p) = v["sync_mapping"].as_object().and_then(|m| m.values().next()).map(|m| &m["profile"]) {
        if let Some(h) = p["height"].as_f64() {
            s.layout.depth = (h as f32).clamp(0.02, 1.0);
        }
        if let Some(b) = p["ignore_black_bars"].as_bool() {
            s.black_bars = b;
        }
        if p["overrides"].as_object().is_some_and(|o| !o.is_empty()) {
            notes.push("manual per-channel rectangles were not imported");
        }
    }
    config::save_settings(&dir, &s).map_err(|e| e.to_string())?;
    let _ = control("refresh", false);
    let mut out = "imported pairing and sync settings\n".to_string();
    for n in notes {
        out.push_str(&format!("note: {n}\n"));
    }
    Ok(out)
}

fn area_regions(dir: &std::path::Path, s: &config::Settings) -> Result<(String, Vec<mapping::Region>), String> {
    let c = config::load_credentials(dir)?;
    let b = bridge::Bridge { ip: c.bridge_ip, app_key: c.app_key, pin: c.cert_sha256 };
    let confs = b.get("entertainment_configuration")?;
    let services = b.get("entertainment")?;
    let conf = s.area.as_ref().and_then(|id| confs.iter().find(|c| c["id"].as_str() == Some(id))).or(confs.first()).ok_or("no areas")?;
    let area = mapping::parse_area(conf, &services).ok_or("unreadable area")?;
    let mut out = format!("area {} ({} channels{})\n", area.name, area.channels.len(), if area.active { ", streaming elsewhere" } else { "" });
    let regions = mapping::resolve(&area, &s.layout);
    for r in &regions {
        out.push_str(&format!("  channel {} -> x {:.3}..{:.3} y {:.3}..{:.3}\n", r.channel, r.rect.x0, r.rect.x1, r.rect.y0, r.rect.y1));
    }
    Ok((out, regions))
}

/// Read-only diagnostics: changes no light and does not start streaming.
fn probe(display: Option<&str>) -> Result<String, String> {
    let dir = config::config_dir();
    let s = config::load_settings(&dir);
    let mut out = String::new();
    let mut cap = capture::Capturer::new()?;
    for o in cap.outputs() {
        out.push_str(&format!("display {} {}x{} {}\n", o.name, o.logical_w, o.logical_h, daemon::transform_name(o.transform)));
    }
    let output = display.map(String::from).or_else(|| s.output.clone()).or_else(|| cap.outputs().first().map(|o| o.name.clone())).ok_or("no display")?;
    let mut regions = Vec::new();
    match area_regions(&dir, &s) {
        Ok((text, r)) => {
            out.push_str(&text);
            regions = r;
        }
        Err(e) => out.push_str(&format!("bridge: {e}\n")),
    }
    let union = mapping::bounds(&regions).unwrap_or(color::Rect::new(0.0, 0.8, 1.0, 1.0));
    for (label, rect) in [("full frame", color::Rect::FULL), ("sampled band", union)] {
        let n = 30;
        let t = Instant::now();
        let mut size = (0, 0);
        for _ in 0..n {
            let c = cap.capture(&output, rect)?;
            size = (c.view.width, c.view.height);
            std::hint::black_box(color::sample(&c.view, color::Rect::FULL, color::SampleMode::Vivid));
        }
        out.push_str(&format!("capture {output} {label} {}x{}: {:.2} ms/frame\n", size.0, size.1, t.elapsed().as_secs_f32() * 1000.0 / n as f32));
    }
    // Plain linear mean of each region as displayed, for checking orientation and mapping.
    let c = cap.capture(&output, union)?;
    for r in &regions {
        let rel = union.relative(r.rect);
        let rgb = color::sample(&c.view, rel, color::SampleMode::Natural);
        out.push_str(&format!("sample channel {} x {:.3}..{:.3} y {:.3}..{:.3} -> {}\n", r.channel, r.rect.x0, r.rect.x1, r.rect.y0, r.rect.y1, rgb.hex()));
    }
    Ok(out)
}
