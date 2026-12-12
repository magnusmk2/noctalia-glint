//! Entertainment area topology and screen-region mapping. Pure.
//!
//! A channel's members point at segments of an entertainment service; the union of
//! those segment intervals, over the service's total extent, is the share of a strip
//! the channel lights. Channel order on screen comes from position x, not channel id.

use crate::color::Rect;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub id: u8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// Entertainment service of the first member (the device that renders it).
    pub service: String,
    /// Share of that service's extent, if its members form one contiguous interval.
    pub coverage: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub channels: Vec<Channel>,
    pub lights: Vec<String>,
}

fn f(v: &Value) -> f32 {
    v.as_f64().unwrap_or(0.0) as f32
}

/// Build an `Area` from an `entertainment_configuration` resource and the list of
/// `entertainment` services. Unknown or inconsistent segment data gives `coverage: None`.
pub fn parse_area(conf: &Value, services: &[Value]) -> Option<Area> {
    let segs: HashMap<&str, Vec<(u32, u32)>> = services
        .iter()
        .filter_map(|s| {
            let id = s["id"].as_str()?;
            let list = s["segments"]["segments"].as_array()?;
            let v = list.iter().map(|g| (g["start"].as_u64().unwrap_or(0) as u32, g["length"].as_u64().unwrap_or(0) as u32)).collect();
            Some((id, v))
        })
        .collect();
    let mut channels = Vec::new();
    for ch in conf["channels"].as_array()? {
        let id = ch["channel_id"].as_u64()? as u8;
        let p = &ch["position"];
        let members = ch["members"].as_array().cloned().unwrap_or_default();
        let service = members.first().and_then(|m| m["service"]["rid"].as_str()).unwrap_or("").to_string();
        channels.push(Channel { id, x: f(&p["x"]), y: f(&p["y"]), z: f(&p["z"]), coverage: coverage(&members, &service, &segs), service });
    }
    let lights = conf["light_services"].as_array().map(|l| l.iter().filter_map(|x| x["rid"].as_str().map(String::from)).collect()).unwrap_or_default();
    Some(Area {
        id: conf["id"].as_str()?.to_string(),
        name: conf["metadata"]["name"].as_str().unwrap_or("").to_string(),
        active: conf["status"].as_str() == Some("active"),
        channels,
        lights,
    })
}

fn coverage(members: &[Value], service: &str, segs: &HashMap<&str, Vec<(u32, u32)>>) -> Option<f32> {
    let table = segs.get(service)?;
    let extent = table.iter().map(|(s, l)| s + l).max()?;
    if extent == 0 || table.iter().any(|(_, l)| *l == 0) {
        return None;
    }
    let mut iv: Vec<(u32, u32)> = Vec::new();
    for m in members {
        if m["service"]["rid"].as_str() != Some(service) {
            return None; // a channel shared across devices has no single coverage
        }
        let (s, l) = *table.get(m["index"].as_u64()? as usize)?;
        iv.push((s, s + l));
    }
    iv.sort();
    let mut end = iv.first()?.0;
    let start = end;
    for (s, e) in iv {
        if s != end {
            return None; // gap or overlap: not one contiguous interval
        }
        end = e;
    }
    Some((end - start) as f32 / extent as f32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    /// Bottom if the lights sit below screen centre (z < 0), else top.
    Auto,
    Bottom,
    Top,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Widths {
    Coverage,
    Equal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub edge: Edge,
    /// Band depth as a fraction of screen height.
    pub depth: f32,
    pub reverse: bool,
    pub widths: Widths,
    /// Manual rectangles by channel id: [x0, y0, x1, y1], normalised.
    pub manual: HashMap<String, [f32; 4]>,
}

impl Default for Layout {
    fn default() -> Self {
        Layout { edge: Edge::Auto, depth: 0.2, reverse: false, widths: Widths::Coverage, manual: HashMap::new() }
    }
}

/// One output channel: its id and screen rectangle (normalised to the picture).
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub channel: u8,
    pub rect: Rect,
}

/// Regions in left-to-right screen order. Multi-channel devices become a band along
/// the chosen edge; single-channel lights get a box around their projected position.
pub fn resolve(area: &Area, layout: &Layout) -> Vec<Region> {
    let mut by_service: Vec<(&str, Vec<&Channel>)> = Vec::new();
    for ch in &area.channels {
        match by_service.iter_mut().find(|(s, _)| *s == ch.service) {
            Some((_, v)) => v.push(ch),
            None => by_service.push((&ch.service, vec![ch])),
        }
    }
    let depth = layout.depth.clamp(0.02, 1.0);
    let mut out = Vec::new();
    for (_, mut chans) in by_service {
        chans.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.id.cmp(&b.id)));
        if layout.reverse {
            chans.reverse();
        }
        if chans.len() == 1 {
            let c = chans[0];
            let u = ((c.x + 1.0) / 2.0).clamp(0.0, 1.0);
            let u = if layout.reverse { 1.0 - u } else { u };
            let v = ((1.0 - c.z) / 2.0).clamp(0.0, 1.0);
            out.push(Region { channel: c.id, rect: Rect::new(u - 0.15, v - 0.15, u + 0.15, v + 0.15) });
            continue;
        }
        let bottom = match layout.edge {
            Edge::Bottom => true,
            Edge::Top => false,
            Edge::Auto => chans.iter().map(|c| c.z).sum::<f32>() <= 0.0,
        };
        let (y0, y1) = if bottom { (1.0 - depth, 1.0) } else { (0.0, depth) };
        let cov: Option<Vec<f32>> = if layout.widths == Widths::Coverage { chans.iter().map(|c| c.coverage).collect() } else { None };
        let total: f32 = cov.as_ref().map(|v| v.iter().sum()).unwrap_or(0.0);
        let mut x = 0.0;
        for (i, c) in chans.iter().enumerate() {
            let w = match &cov {
                Some(v) if total > 0.0 => v[i] / total,
                _ => 1.0 / chans.len() as f32,
            };
            let x1 = if i + 1 == chans.len() { 1.0 } else { x + w };
            out.push(Region { channel: c.id, rect: Rect::new(x, y0, x1, y1) });
            x = x1;
        }
    }
    for r in &mut out {
        if let Some(m) = layout.manual.get(&r.channel.to_string()) {
            r.rect = Rect::new(m[0], m[1], m[2], m[3]);
        }
    }
    out.sort_by(|a, b| a.rect.x0.total_cmp(&b.rect.x0).then(a.channel.cmp(&b.channel)));
    out
}

/// Smallest rect covering every region.
pub fn bounds(regions: &[Region]) -> Option<Rect> {
    regions.iter().map(|r| r.rect).reduce(Rect::union)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    /// Anonymised copy of the observed gradient-strip topology: 3 channels over 7
    /// segments of a 16-unit strip, channel 0 on the right.
    pub fn strip_area() -> Area {
        let svc = json!({"id": "svc-strip", "segments": {"segments": [
            {"start":0,"length":1},{"start":1,"length":2},{"start":3,"length":3},{"start":6,"length":4},
            {"start":10,"length":3},{"start":13,"length":2},{"start":15,"length":1}]}});
        let m = |i: u32| json!({"service": {"rid": "svc-strip", "rtype": "entertainment"}, "index": i});
        let conf = json!({"id": "00000000-0000-4000-8000-000000000001", "metadata": {"name": "Desk"}, "status": "inactive",
            "channels": [
                {"channel_id": 0, "position": {"x": 0.4, "y": 0.8, "z": -0.4}, "members": [m(0), m(1)]},
                {"channel_id": 1, "position": {"x": 0.0, "y": 0.8, "z": -0.4}, "members": [m(2), m(3)]},
                {"channel_id": 2, "position": {"x": -0.4, "y": 0.8, "z": -0.4}, "members": [m(4), m(5), m(6)]}],
            "light_services": [{"rid": "light-strip", "rtype": "light"}]});
        parse_area(&conf, &[svc]).unwrap()
    }

    fn widths(r: &[Region]) -> Vec<(u8, f32)> {
        r.iter().map(|r| (r.channel, (r.rect.w() * 10000.0).round() / 10000.0)).collect()
    }

    #[test]
    fn coverage_from_segments() {
        let a = strip_area();
        let cov: Vec<_> = a.channels.iter().map(|c| c.coverage.unwrap()).collect();
        assert_eq!(cov, vec![3.0 / 16.0, 7.0 / 16.0, 6.0 / 16.0]);
        assert_eq!(a.lights, vec!["light-strip"]);
    }

    #[test]
    fn bottom_band_left_to_right_by_coverage() {
        let r = resolve(&strip_area(), &Layout::default());
        assert_eq!(widths(&r), vec![(2, 0.375), (1, 0.4375), (0, 0.1875)]);
        assert!(r.iter().all(|r| r.rect.y0 == 0.8 && r.rect.y1 == 1.0));
        assert_eq!(r.last().unwrap().rect.x1, 1.0);
    }

    #[test]
    fn reverse_equal_top_and_manual() {
        let layout = Layout { reverse: true, widths: Widths::Equal, edge: Edge::Top, depth: 0.1, ..Layout::default() };
        let r = resolve(&strip_area(), &layout);
        assert_eq!(r.iter().map(|r| r.channel).collect::<Vec<_>>(), vec![0, 1, 2]);
        assert!((r[0].rect.w() - 1.0 / 3.0).abs() < 1e-5 && r[0].rect.y1 == 0.1);
        let mut layout = Layout::default();
        layout.manual.insert("1".into(), [0.4, 0.4, 0.6, 0.6]);
        let r = resolve(&strip_area(), &layout);
        assert_eq!(r.iter().find(|r| r.channel == 1).unwrap().rect, Rect::new(0.4, 0.4, 0.6, 0.6));
    }

    #[test]
    fn inconsistent_segments_fall_back_to_equal() {
        let svc = json!({"id": "s", "segments": {"segments": [{"start":0,"length":2},{"start":5,"length":2}]}});
        let m = |i: u32| json!({"service": {"rid": "s"}, "index": i});
        let conf = json!({"id": "a", "channels": [
            {"channel_id": 0, "position": {"x": -0.5, "z": 0.5}, "members": [m(0)]},
            {"channel_id": 1, "position": {"x": 0.5, "z": 0.5}, "members": [m(1), m(9)]}]});
        let a = parse_area(&conf, &[svc]).unwrap();
        assert_eq!(a.channels[1].coverage, None);
        let r = resolve(&a, &Layout::default());
        assert_eq!(widths(&r), vec![(0, 0.5), (1, 0.5)]);
        assert_eq!(r[0].rect.y0, 0.0); // z > 0: top edge
    }

    #[test]
    fn single_lights_are_boxes_and_bounds_cover_all() {
        let conf = json!({"id": "a", "channels": [
            {"channel_id": 4, "position": {"x": -1.0, "z": 0.0}, "members": [{"service": {"rid": "lamp1"}, "index": 0}]},
            {"channel_id": 5, "position": {"x": 1.0, "z": 1.0}, "members": [{"service": {"rid": "lamp2"}, "index": 0}]}]});
        let a = parse_area(&conf, &[]).unwrap();
        let r = resolve(&a, &Layout::default());
        assert_eq!(r[0].channel, 4);
        assert_eq!(r[0].rect, Rect::new(0.0, 0.35, 0.15, 0.65));
        assert_eq!(bounds(&r).unwrap(), Rect::new(0.0, 0.0, 1.0, 0.65));
    }
}
