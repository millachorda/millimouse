//! Settings stored in %APPDATA%\MilliMouse\config.toml, plus the "start with Windows" registry value.

use crate::layout::{Options, Screen};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ScreenCfg {
    pub name: String,
    pub x_mm: f64,
    pub y_mm: f64,
    pub w_mm: f64,
    pub h_mm: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub enabled: bool,
    pub corner: bool,
    pub loop_x: bool,
    pub loop_y: bool,
    pub start_with_windows: bool,
    /// Pause while the foreground app is full screen (games keep their own cursor confinement).
    pub pause_fullscreen: bool,
    /// Download and install new versions from GitHub releases (installed copies only).
    pub auto_update: bool,
    /// Executable names (e.g. `game.exe`) that pause MilliMouse while in the foreground.
    pub exclude: Vec<String>,
    pub screens: Vec<ScreenCfg>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: true,
            corner: false,
            loop_x: false,
            loop_y: false,
            start_with_windows: false,
            pause_fullscreen: true,
            auto_update: true,
            exclude: Vec::new(),
            screens: Vec::new(),
        }
    }
}

impl ScreenCfg {
    pub fn is_valid(&self) -> bool {
        [self.x_mm, self.y_mm, self.w_mm, self.h_mm].iter().all(|v| v.is_finite()) && self.w_mm >= 10.0 && self.h_mm >= 10.0
    }
}

impl Config {
    pub fn options(&self) -> Options {
        Options { corner: self.corner, loop_x: self.loop_x, loop_y: self.loop_y }
    }

    /// Overwrite physical placement of detected screens with saved values. Matched by id; if
    /// monitors moved to other ports (new instance ids), by model, pairing identical models
    /// left to right when the counts match.
    pub fn apply_to(&self, screens: &mut [Screen]) {
        let valid: Vec<&ScreenCfg> = self.screens.iter().filter(|c| c.is_valid()).collect();
        let detected: Vec<String> = screens.iter().map(|s| s.name.clone()).collect();
        let model = |n: &str| n.split('#').next().unwrap_or(n).to_owned();
        let saved_names: Vec<&str> = valid.iter().map(|c| c.name.as_str()).collect();
        // Unmatched detected screens, left to right, to pair with unmatched saved entries.
        let mut new_ports: Vec<(i32, String)> =
            screens.iter().filter(|s| !saved_names.contains(&s.name.as_str())).map(|s| (s.px.left, s.name.clone())).collect();
        new_ports.sort();
        for s in screens.iter_mut() {
            let exact = valid.iter().find(|c| c.name == s.name).copied();
            let by_model = || {
                let mut m: Vec<&ScreenCfg> =
                    valid.iter().copied().filter(|c| model(&c.name) == model(&s.name) && !detected.contains(&c.name)).collect();
                let peers: Vec<&String> = new_ports.iter().map(|p| &p.1).filter(|n| model(n) == model(&s.name)).collect();
                if m.len() != peers.len() {
                    return None;
                }
                m.sort_by(|a, b| a.x_mm.total_cmp(&b.x_mm));
                peers.iter().position(|n| **n == s.name).map(|i| m[i])
            };
            if let Some(c) = exact.or_else(by_model) {
                (s.x_mm, s.y_mm, s.w_mm, s.h_mm) = (c.x_mm, c.y_mm, c.w_mm, c.h_mm);
                // Monitor rotated since it was saved.
                if (s.px.w() > s.px.h()) != (s.w_mm > s.h_mm) {
                    std::mem::swap(&mut s.w_mm, &mut s.h_mm);
                }
            }
        }
    }

    /// Update entries for these screens; entries of disconnected monitors are kept (docks, laptops).
    pub fn store_screens(&mut self, screens: &[Screen]) {
        for s in screens {
            let c = ScreenCfg { name: s.name.clone(), x_mm: s.x_mm, y_mm: s.y_mm, w_mm: s.w_mm, h_mm: s.h_mm };
            match self.screens.iter_mut().find(|e| e.name == s.name) {
                Some(e) => *e = c,
                None => self.screens.push(c),
            }
        }
    }

    pub fn is_excluded(&self, exe: &str) -> bool {
        self.exclude.iter().any(|e| !e.trim().is_empty() && e.trim().eq_ignore_ascii_case(exe))
    }
}

pub fn path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| ".".into());
    base.join("MilliMouse").join("config.toml")
}

/// Load settings. A missing file gives defaults; a broken one is an error (and is copied once
/// to config.toml.bak), so callers never overwrite it with defaults by accident.
pub fn try_load() -> Result<Config, String> {
    let p = path();
    let Ok(text) = std::fs::read_to_string(&p) else { return Ok(Config::default()) };
    toml::from_str(&text).map_err(|e| {
        let bak = p.with_extension("toml.bak");
        if !bak.exists() {
            let _ = std::fs::copy(&p, bak);
        }
        e.message().to_owned()
    })
}

pub fn save(c: &Config) -> std::io::Result<()> {
    let p = path();
    std::fs::create_dir_all(p.parent().unwrap())?;
    let text = toml::to_string_pretty(c).map_err(std::io::Error::other)?;
    // Write then rename, so a crash mid-write never leaves a truncated config.
    let tmp = p.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, p)
}

pub fn start_with_windows() -> bool {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let (key, val) = (wide(RUN_KEY), wide(RUN_VALUE));
    let rc = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut())
    };
    rc == 0
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "MilliMouse";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn set_start_with_windows(on: bool) {
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let (key, val) = (wide(RUN_KEY), wide(RUN_VALUE));
    unsafe {
        if on {
            let exe = std::env::current_exe().unwrap_or_default();
            let data = wide(&format!("\"{}\"", exe.display()));
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32);
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_partial_file() {
        let mut c = Config::default();
        c.loop_x = true;
        c.exclude = vec!["Game.exe".into()];
        c.screens.push(ScreenCfg { name: "\\\\.\\DISPLAY1".into(), x_mm: 1.0, y_mm: 2.0, w_mm: 3.0, h_mm: 4.0 });
        let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        // Missing fields fall back to defaults.
        let partial: Config = toml::from_str("corner = true").unwrap();
        assert!(partial.enabled && partial.corner);
        assert!(back.is_excluded("game.EXE") && !back.is_excluded("other.exe"));
    }

    fn screen(name: &str) -> Screen {
        Screen { name: name.into(), px: crate::layout::PxRect { left: 0, top: 0, right: 1000, bottom: 600 }, w_mm: 500.0, h_mm: 300.0, ..Default::default() }
    }

    #[test]
    fn apply_matches_moved_port_and_rotation() {
        let mut c = Config::default();
        c.screens.push(ScreenCfg { name: "DEL4123#UID1".into(), x_mm: 5.0, y_mm: 6.0, w_mm: 600.0, h_mm: 340.0 });
        // Same model on another port, now rotated to portrait.
        let mut s = vec![Screen {
            name: "DEL4123#UID9".into(),
            px: crate::layout::PxRect { left: 0, top: 0, right: 1440, bottom: 2560 },
            w_mm: 1.0,
            h_mm: 1.0,
            ..Default::default()
        }];
        c.apply_to(&mut s);
        assert_eq!((s[0].x_mm, s[0].w_mm, s[0].h_mm), (5.0, 340.0, 600.0));
        // Two candidates of the same model: ambiguous, not applied.
        c.screens.push(ScreenCfg { name: "DEL4123#UID2".into(), x_mm: 9.0, y_mm: 9.0, w_mm: 600.0, h_mm: 340.0 });
        s[0].w_mm = 1.0;
        c.apply_to(&mut s);
        assert_eq!(s[0].w_mm, 1.0);
    }

    #[test]
    fn identical_monitors_both_moved_pair_left_to_right() {
        let mut c = Config::default();
        for (n, x) in [("DEL4123#UID1", 0.0), ("DEL4123#UID2", 600.0)] {
            c.screens.push(ScreenCfg { name: n.into(), x_mm: x, y_mm: 0.0, w_mm: 600.0, h_mm: 340.0 });
        }
        let at = |name: &str, left: i32| Screen {
            name: name.into(),
            px: crate::layout::PxRect { left, top: 0, right: left + 1920, bottom: 1080 },
            ..Default::default()
        };
        let mut s = vec![at("DEL4123#UID8", 1920), at("DEL4123#UID7", 0)];
        c.apply_to(&mut s);
        assert_eq!((s[0].x_mm, s[1].x_mm), (600.0, 0.0));
    }

    #[test]
    fn store_keeps_disconnected_and_apply_rejects_nan() {
        let mut c = Config::default();
        c.store_screens(&[screen("dock"), screen("laptop")]);
        let mut only_laptop = vec![screen("laptop")];
        only_laptop[0].x_mm = 42.0;
        c.store_screens(&only_laptop);
        assert_eq!(c.screens.len(), 2);
        assert_eq!(c.screens[1].x_mm, 42.0);

        c.screens[1].w_mm = f64::NAN;
        let mut s = vec![screen("laptop")];
        c.apply_to(&mut s);
        assert_eq!(s[0].w_mm, 500.0);
    }
}
