//! Settings (no secrets) and bridge credentials (0600), both TOML.

use crate::color::{Look, SampleMode};
use crate::mapping::{Edge, Layout, Widths};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Intensity {
    Instant,
    Subtle,
    Moderate,
    High,
    Intense,
}

impl Intensity {
    /// (smoothing time constant ms, scene-cut boost)
    pub fn response(self) -> (f32, f32) {
        match self {
            Intensity::Instant => (0.0, 0.0),
            Intensity::Subtle => (450.0, 2.0),
            Intensity::Moderate => (200.0, 4.0),
            Intensity::High => (90.0, 6.0),
            Intensity::Intense => (30.0, 8.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnStop {
    Restore,
    Leave,
    Off,
}

/// Which part of the display is sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Capture {
    /// The edge band of the whole display (layout `edge` and `depth`).
    Band,
    /// The band of the moving picture Glint finds on screen.
    Auto,
    /// The band of a box the user drew.
    Custom,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub area: Option<String>,
    pub output: Option<String>,
    pub fps: u32,
    pub intensity: Intensity,
    /// Percent, 1..=100.
    pub brightness: u32,
    /// Percent, 0..=300 (100 = unchanged).
    pub saturation: u32,
    /// Percent, 50..=300 (100 = unchanged).
    pub gamma: u32,
    pub mode: Mode,
    pub black_bars: bool,
    pub on_stop: OnStop,
    pub layout: Layout,
    /// One colour (the whole band) on every channel instead of one region per channel.
    pub single: bool,
    #[serde(rename = "region")]
    pub capture: Capture,
    /// Custom box x0, y0, x1, y1, normalised to the display.
    #[serde(rename = "box")]
    pub custom: [f32; 4],
    /// Auto: seconds before a smaller box applies, and before nothing moving falls back
    /// to the whole display.
    pub redetect: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Vivid,
    Natural,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            area: None,
            output: None,
            fps: 30,
            intensity: Intensity::High,
            brightness: 100,
            saturation: 130,
            gamma: 100,
            mode: Mode::Vivid,
            black_bars: true,
            on_stop: OnStop::Restore,
            layout: Layout::default(),
            single: false,
            capture: Capture::Band,
            custom: [0.0, 0.0, 1.0, 1.0],
            redetect: 30,
        }
    }
}

/// `x0,y0,x1,y1` (commas or spaces), normalised; at least 5 % on each side.
pub fn parse_box(value: &str) -> Result<[f32; 4], String> {
    let v: Vec<f32> = value.split([',', ' ']).filter(|p| !p.is_empty()).map(str::parse).collect::<Result<_, _>>().map_err(|_| format!("'{value}' is not four numbers"))?;
    let [x0, y0, x1, y1] = v[..] else { return Err(format!("'{value}' is not four numbers x0,y0,x1,y1")) };
    let r = crate::color::Rect::new(x0, y0, x1, y1);
    if r.w() < 0.05 || r.h() < 0.05 {
        return Err("the box must be at least 5 % wide and high".into());
    }
    Ok([r.x0, r.y0, r.x1, r.y1])
}

impl Settings {
    /// The custom box as a rect.
    pub fn custom_rect(&self) -> crate::color::Rect {
        let [x0, y0, x1, y1] = self.custom;
        crate::color::Rect::new(x0, y0, x1, y1)
    }

    pub fn look(&self) -> Look {
        let (response_ms, cut_boost) = self.intensity.response();
        Look {
            brightness: self.brightness as f32 / 100.0,
            saturation: self.saturation as f32 / 100.0,
            gamma: self.gamma as f32 / 100.0,
            response_ms,
            cut_boost,
        }
    }

    pub fn sample_mode(&self) -> SampleMode {
        match self.mode {
            Mode::Vivid => SampleMode::Vivid,
            Mode::Natural => SampleMode::Natural,
        }
    }

    /// Apply one `key value` change, validating it. Used by the CLI and the panel.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        fn num(v: &str, lo: u32, hi: u32) -> Result<u32, String> {
            let n: u32 = v.parse().map_err(|_| format!("'{v}' is not a whole number"))?;
            if n < lo || n > hi { Err(format!("{n} is outside {lo}..{hi}")) } else { Ok(n) }
        }
        fn word<T: for<'de> Deserialize<'de>>(v: &str) -> Result<T, String> {
            T::deserialize(serde::de::value::StrDeserializer::<serde::de::value::Error>::new(v)).map_err(|_| format!("'{v}' is not a valid choice"))
        }
        fn flag(v: &str) -> Result<bool, String> {
            match v {
                "on" | "true" | "1" => Ok(true),
                "off" | "false" | "0" => Ok(false),
                _ => Err(format!("'{v}' is not on or off")),
            }
        }
        match key {
            "area" => self.area = Some(value.to_string()).filter(|v| !v.is_empty()),
            "output" => self.output = Some(value.to_string()).filter(|v| !v.is_empty()),
            "fps" => self.fps = num(value, 10, 60)?,
            "redetect" => self.redetect = num(value, 5, 60)?,
            "intensity" => self.intensity = word(value)?,
            "brightness" => self.brightness = num(value, 1, 100)?,
            "saturation" => self.saturation = num(value, 0, 300)?,
            "gamma" => self.gamma = num(value, 50, 300)?,
            "mode" => self.mode = word(value)?,
            "black_bars" => self.black_bars = flag(value)?,
            "on_stop" => self.on_stop = word(value)?,
            "edge" => self.layout.edge = word::<Edge>(value)?,
            "depth" => self.layout.depth = num(value, 2, 100)? as f32 / 100.0,
            "reverse" => self.layout.reverse = flag(value)?,
            "widths" => self.layout.widths = word::<Widths>(value)?,
            "channels" => {
                self.single = match value {
                    "each" => false,
                    "single" => true,
                    _ => return Err(format!("'{value}' is not each or single")),
                }
            }
            "region" => {
                self.capture = match value {
                    "band" => Capture::Band,
                    "auto" => Capture::Auto,
                    "custom" => Capture::Custom,
                    _ => return Err(format!("'{value}' is not band, auto or custom")),
                }
            }
            "box" => {
                self.custom = parse_box(value)?;
                self.capture = Capture::Custom;
            }
            _ => return Err(format!("unknown setting '{key}'")),
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Credentials {
    pub bridge_ip: String,
    pub app_key: String,
    pub client_key: String,
    /// SHA-256 of the bridge's TLS certificate, pinned on first contact.
    #[serde(default)]
    pub cert_sha256: Option<String>,
}

pub fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"))
        .join("glint")
}

pub fn runtime_dir() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("glint")
}

/// Write `contents` to `path` atomically, creating parents; `private` makes it 0600.
pub fn write_atomic(path: &Path, contents: &str, private: bool) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(if private { 0o600 } else { 0o644 }).open(&tmp)?;
    f.write_all(contents.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(tmp, path)
}

pub fn load_settings(dir: &Path) -> Settings {
    std::fs::read_to_string(dir.join("config.toml")).ok().and_then(|s| toml::from_str(&s).ok()).unwrap_or_default()
}

pub fn save_settings(dir: &Path, s: &Settings) -> std::io::Result<()> {
    let text = toml::to_string_pretty(s).map_err(std::io::Error::other)?;
    write_atomic(&dir.join("config.toml"), &text, false)
}

pub fn load_credentials(dir: &Path) -> Result<Credentials, String> {
    let path = dir.join("bridge.toml");
    let text = std::fs::read_to_string(&path).map_err(|_| "not paired: run `glint pair --ip <bridge>` or `glint import-huectl`".to_string())?;
    toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn save_credentials(dir: &Path, c: &Credentials) -> std::io::Result<()> {
    let text = toml::to_string_pretty(c).map_err(std::io::Error::other)?;
    write_atomic(&dir.join("bridge.toml"), &text, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_validates_and_roundtrips() {
        let mut s = Settings::default();
        s.set("brightness", "80").unwrap();
        s.set("intensity", "subtle").unwrap();
        s.set("edge", "top").unwrap();
        s.set("depth", "15").unwrap();
        s.set("black_bars", "off").unwrap();
        s.set("on_stop", "off").unwrap();
        s.set("region", "auto").unwrap();
        assert_eq!(s.capture, Capture::Auto);
        s.set("box", "0.9, 0.1 0.1,0.6").unwrap();
        assert_eq!((s.capture, s.custom), (Capture::Custom, [0.1, 0.1, 0.9, 0.6]));
        assert!(s.set("box", "0.1,0.1,0.12,0.9").is_err());
        s.set("redetect", "45").unwrap();
        assert_eq!(s.redetect, 45);
        assert!(s.set("redetect", "90").is_err());
        assert!(s.set("redetect", "2").is_err());
        assert!(s.set("box", "0.1,0.1,0.9").is_err());
        assert!(s.set("region", "corner").is_err());
        assert!(s.set("brightness", "0").is_err());
        assert!(s.set("intensity", "loud").is_err());
        assert!(s.set("nope", "1").is_err());
        let text = toml::to_string_pretty(&s).unwrap();
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.layout.depth, 0.15);
        assert_eq!(back.look().response_ms, 450.0);
    }

    #[test]
    fn partial_file_uses_defaults() {
        let s: Settings = toml::from_str("brightness = 50\n[layout]\nreverse = true\n").unwrap();
        assert_eq!((s.brightness, s.fps, s.layout.reverse, s.layout.depth), (50, 30, true, 0.2));
    }

    #[test]
    fn credentials_are_private() {
        let dir = std::env::temp_dir().join(format!("glint-test-{}", std::process::id()));
        let c = Credentials { bridge_ip: "192.0.2.1".into(), app_key: "k".into(), client_key: "00ff".into(), cert_sha256: None };
        save_credentials(&dir, &c).unwrap();
        let mode = std::fs::metadata(dir.join("bridge.toml")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(load_credentials(&dir).unwrap(), c);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
