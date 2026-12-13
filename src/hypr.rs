//! Hyprland IPC: is a window fullscreen on a display, and where its windows are.
//! Outside Hyprland (or if the socket does not answer) every call returns None.

use crate::color::Rect;
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

#[derive(Debug, Default, PartialEq)]
pub struct Windows {
    /// A window really fills the display (not merely maximised).
    pub fullscreen: bool,
    /// Windows on the display's visible workspace, normalised to the display.
    pub rects: Vec<Rect>,
}

impl Windows {
    /// The smallest window holding the middle of `r`, so a box never spills past its window.
    pub fn around(&self, r: Rect) -> Option<Rect> {
        let (cx, cy) = ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0);
        self.rects
            .iter()
            .filter(|w| (w.x0..=w.x1).contains(&cx) && (w.y0..=w.y1).contains(&cy))
            .min_by(|a, b| (a.w() * a.h()).total_cmp(&(b.w() * b.h())))
            .copied()
    }
}

fn request(cmd: &str) -> Option<String> {
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let path = std::path::Path::new(&std::env::var_os("XDG_RUNTIME_DIR")?).join("hypr").join(sig).join(".socket.sock");
    let mut s = UnixStream::connect(path).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(200))).ok()?;
    s.set_write_timeout(Some(Duration::from_millis(200))).ok()?;
    s.write_all(cmd.as_bytes()).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

/// The windows on `output`, asked of Hyprland.
pub fn windows(output: &str) -> Option<Windows> {
    parse(output, &request("j/monitors")?, &request("j/clients")?)
}

fn parse(output: &str, monitors: &str, clients: &str) -> Option<Windows> {
    let mons: Value = serde_json::from_str(monitors).ok()?;
    let m = mons.as_array()?.iter().find(|m| m["name"] == output)?;
    let f = |v: &Value| v.as_f64().unwrap_or(0.0) as f32;
    // A special workspace (scratchpad) shown on top wins over the normal one.
    let ws = m["specialWorkspace"]["id"].as_i64().filter(|&id| id != 0).or(m["activeWorkspace"]["id"].as_i64())?;
    let scale = f(&m["scale"]).max(0.1);
    let (pw, ph) = (f(&m["width"]), f(&m["height"]));
    let (lw, lh) = if m["transform"].as_i64().unwrap_or(0) % 2 == 1 { (ph, pw) } else { (pw, ph) };
    let (lw, lh, mx, my) = ((lw / scale).max(1.0), (lh / scale).max(1.0), f(&m["x"]), f(&m["y"]));
    let mut out = Windows::default();
    for c in serde_json::from_str::<Value>(clients).ok()?.as_array()? {
        if c["workspace"]["id"].as_i64() != Some(ws) || c["mapped"] == false || c["hidden"] == true {
            continue;
        }
        // 0 none, 1 maximised, 2 fullscreen, 3 both; older Hyprland sent a bool.
        out.fullscreen |= c["fullscreen"].as_i64().is_some_and(|v| v >= 2) || c["fullscreen"] == true;
        let (x, y) = (f(&c["at"][0]) - mx, f(&c["at"][1]) - my);
        let (w, h) = (f(&c["size"][0]), f(&c["size"][1]));
        out.rects.push(Rect::new(x / lw, y / lh, (x + w) / lw, (y + h) / lh));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITORS: &str = r#"[
      {"id":1,"name":"DP-2","x":0,"y":0,"width":2560,"height":1440,"scale":1,"transform":1,
       "activeWorkspace":{"id":2},"specialWorkspace":{"name":""}},
      {"id":2,"name":"DP-3","x":1440,"y":200,"width":3840,"height":2160,"scale":2,"transform":0,
       "activeWorkspace":{"id":3},"specialWorkspace":{"name":""}}]"#;

    fn clients(fs: i64) -> String {
        format!(
            r#"[{{"at":[1440,200],"size":[960,1080],"workspace":{{"id":3}},"fullscreen":{fs},"mapped":true,"hidden":false}},
               {{"at":[1440,200],"size":[1920,1080],"workspace":{{"id":7}},"fullscreen":2,"mapped":true,"hidden":false}},
               {{"at":[0,0],"size":[720,1280],"workspace":{{"id":2}},"fullscreen":0,"mapped":true,"hidden":false}}]"#
        )
    }

    #[test]
    fn scaled_display_and_other_workspaces() {
        let w = parse("DP-3", MONITORS, &clients(0)).unwrap();
        assert_eq!(w, Windows { fullscreen: false, rects: vec![Rect::new(0.0, 0.0, 0.5, 1.0)] });
        assert!(parse("DP-3", MONITORS, &clients(2)).unwrap().fullscreen);
        assert!(!parse("DP-3", MONITORS, &clients(1)).unwrap().fullscreen, "maximised is not fullscreen");
        assert_eq!(parse("HDMI-1", MONITORS, &clients(0)), None);
    }

    #[test]
    fn rotated_display() {
        let w = parse("DP-2", MONITORS, &clients(0)).unwrap();
        assert_eq!(w.rects, vec![Rect::new(0.0, 0.0, 0.5, 0.5)]);
    }

    #[test]
    fn around_picks_the_smallest_window() {
        let w = Windows { fullscreen: false, rects: vec![Rect::FULL, Rect::new(0.0, 0.0, 0.5, 0.5)] };
        assert_eq!(w.around(Rect::new(0.1, 0.1, 0.2, 0.2)), Some(Rect::new(0.0, 0.0, 0.5, 0.5)));
        assert_eq!(w.around(Rect::new(0.6, 0.6, 0.9, 0.9)), Some(Rect::FULL));
    }
}
