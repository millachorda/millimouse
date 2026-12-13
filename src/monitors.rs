//! Detect connected monitors: pixel rect (physical pixels), stable id, model name and
//! physical size from the monitor's EDID.

use crate::config::Config;
use crate::layout::{auto_layout, PxRect, Screen};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{BOOL, LPARAM, RECT, TRUE};
use windows_sys::Win32::Graphics::Gdi::{
    CreateDCW, DeleteDC, EnumDisplayDevicesW, EnumDisplayMonitors, GetDeviceCaps, GetMonitorInfoW, DISPLAY_DEVICEW,
    HDC, HMONITOR, HORZSIZE, MONITORINFOEXW, VERTSIZE,
};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY};
use windows_sys::Win32::UI::WindowsAndMessaging::{EDD_GET_DEVICE_INTERFACE_NAME, MONITORINFOF_PRIMARY};

/// Model name and image size (mm) parsed from a raw EDID block.
#[derive(Debug, PartialEq)]
pub struct Edid {
    pub name: String,
    pub w_mm: f64,
    pub h_mm: f64,
}

pub fn parse_edid(b: &[u8]) -> Option<Edid> {
    if b.len() < 128 || b[..8] != [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0] {
        return None;
    }
    // Preferred: first detailed timing descriptor, size in mm.
    let (mut w, mut h) = (0.0, 0.0);
    if b[54] != 0 || b[55] != 0 {
        w = (b[66] as u32 | ((b[68] as u32 & 0xF0) << 4)) as f64;
        h = (b[67] as u32 | ((b[68] as u32 & 0x0F) << 8)) as f64;
    }
    if w < 10.0 || h < 10.0 {
        // Fallback: basic size in cm.
        (w, h) = (b[21] as f64 * 10.0, b[22] as f64 * 10.0);
    }
    let mut name = String::new();
    for d in [54, 72, 90, 108] {
        if b[d..d + 3] == [0, 0, 0] && b[d + 3] == 0xFC {
            name = b[d + 5..d + 18]
                .iter()
                .take_while(|&&c| c != 0x0A)
                .map(|&c| c as char)
                .collect::<String>()
                .trim()
                .to_owned();
        }
    }
    Some(Edid { name, w_mm: w, h_mm: h })
}

/// True when the size gives a believable pixel density (TVs, projectors and KVM adapters
/// often report nonsense in their EDID).
pub fn plausible(px_w: f64, w_mm: f64) -> bool {
    let ppi = px_w / (w_mm / 25.4);
    (50.0..=600.0).contains(&ppi)
}

/// `\\?\DISPLAY#SAM76E3#5&1dd54ca8&0&UID4355#{guid}` -> `SAM76E3#5&1dd54ca8&0&UID4355`.
pub fn instance_id(interface: &str) -> Option<String> {
    let mut parts = interface.trim_start_matches("\\\\?\\").split('#');
    (parts.next()? == "DISPLAY").then_some(())?;
    Some(format!("{}#{}", parts.next()?, parts.next()?))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn read_edid(id: &str) -> Option<Edid> {
    let key = wide(&format!("SYSTEM\\CurrentControlSet\\Enum\\DISPLAY\\{}\\Device Parameters", id.replacen('#', "\\", 1)));
    let val = wide("EDID");
    let mut buf = [0u8; 512];
    let mut len = buf.len() as u32;
    let rc = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), val.as_ptr(), RRF_RT_REG_BINARY, null_mut(), buf.as_mut_ptr().cast(), &mut len)
    };
    if rc != 0 {
        return None;
    }
    parse_edid(&buf[..len as usize])
}

unsafe extern "system" fn enum_cb(mon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    let out = &mut *(data as *mut Vec<(bool, Screen)>);
    let mut info: MONITORINFOEXW = std::mem::zeroed();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(mon, &mut info as *mut _ as *mut _) == 0 {
        return TRUE;
    }
    let r = info.monitorInfo.rcMonitor;
    let dev = info.szDevice;
    let dev_len = dev.iter().position(|&c| c == 0).unwrap_or(dev.len());
    let dev_name = String::from_utf16_lossy(&dev[..dev_len]);

    let mut dd: DISPLAY_DEVICEW = std::mem::zeroed();
    dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
    let mut id = None;
    if EnumDisplayDevicesW(dev.as_ptr(), 0, &mut dd, EDD_GET_DEVICE_INTERFACE_NAME) != 0 {
        let l = dd.DeviceID.iter().position(|&c| c == 0).unwrap_or(dd.DeviceID.len());
        id = instance_id(&String::from_utf16_lossy(&dd.DeviceID[..l]));
    }
    let edid = id.as_deref().and_then(read_edid);

    let (pw, ph) = ((r.right - r.left) as f64, (r.bottom - r.top) as f64);
    let (mut w_mm, mut h_mm, mut estimated) = (0.0, 0.0, false);
    if let Some(e) = &edid {
        (w_mm, h_mm) = (e.w_mm, e.h_mm);
    }
    if w_mm < 10.0 || h_mm < 10.0 {
        let dc = CreateDCW(dev.as_ptr(), dev.as_ptr(), null_mut(), null_mut());
        if !dc.is_null() {
            w_mm = GetDeviceCaps(dc, HORZSIZE as _) as f64;
            h_mm = GetDeviceCaps(dc, VERTSIZE as _) as f64;
            DeleteDC(dc);
        }
    }
    if w_mm < 10.0 || h_mm < 10.0 {
        (w_mm, h_mm, estimated) = (pw * 25.4 / 96.0, ph * 25.4 / 96.0, true);
    }
    if !estimated && !plausible(pw.max(ph), w_mm.max(h_mm)) {
        estimated = true; // reported, but not believable
    }
    // EDID is always landscape; follow the pixel orientation for rotated monitors.
    if (pw > ph) != (w_mm > h_mm) {
        std::mem::swap(&mut w_mm, &mut h_mm);
    }
    out.push((
        info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        Screen {
            name: id.unwrap_or(dev_name),
            label: edid.map(|e| e.name).unwrap_or_default(),
            estimated,
            px: PxRect { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
            w_mm,
            h_mm,
            ..Default::default()
        },
    ));
    TRUE
}

/// Screens in Windows' arrangement, primary first, placed physically by `auto_layout`.
pub fn detect() -> Vec<Screen> {
    let mut found: Vec<(bool, Screen)> = Vec::new();
    unsafe { EnumDisplayMonitors(null_mut(), null_mut(), Some(enum_cb), &mut found as *mut _ as LPARAM) };
    found.sort_by_key(|(primary, _)| !primary); // primary first: it anchors the layout
    let mut screens: Vec<Screen> = found.into_iter().map(|(_, s)| s).collect();
    auto_layout(&mut screens);
    screens
}

/// Detected screens with the user's saved physical layout applied.
pub fn load(cfg: &Config) -> Vec<Screen> {
    let mut s = detect();
    cfg.apply_to(&mut s);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edid() -> Vec<u8> {
        let mut b = vec![0u8; 128];
        b[..8].copy_from_slice(&[0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]);
        (b[21], b[22]) = (60, 34);
        // DTD 1: pixel clock non-zero, 597 x 336 mm (0x255 x 0x150).
        (b[54], b[55]) = (0x01, 0x1D);
        (b[66], b[67], b[68]) = (0x55, 0x50, 0x21);
        // Name descriptor.
        b[72..77].copy_from_slice(&[0, 0, 0, 0xFC, 0]);
        b[77..90].copy_from_slice(b"LC27G7x\n     ");
        b
    }

    #[test]
    fn parses_size_and_name() {
        assert_eq!(parse_edid(&edid()), Some(Edid { name: "LC27G7x".into(), w_mm: 597.0, h_mm: 336.0 }));
    }

    #[test]
    fn falls_back_to_cm_and_rejects_garbage() {
        let mut b = edid();
        (b[66], b[67], b[68]) = (0, 0, 0);
        assert_eq!(parse_edid(&b).map(|e| (e.w_mm, e.h_mm)), Some((600.0, 340.0)));
        assert_eq!(parse_edid(&b[..100]), None);
        b[0] = 1;
        assert_eq!(parse_edid(&b), None);
    }

    #[test]
    fn plausibility() {
        assert!(plausible(3840.0, 597.0)); // 27" 4K: 163 ppi
        assert!(!plausible(1920.0, 1600.0)); // "TV" claiming 1.6 m at 1080p: 30 ppi
        assert!(!plausible(3840.0, 100.0)); // 975 ppi
    }

    #[test]
    fn instance_id_from_interface_path() {
        let p = "\\\\?\\DISPLAY#SAM76E3#5&1dd54ca8&0&UID4355#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        assert_eq!(instance_id(p).as_deref(), Some("SAM76E3#5&1dd54ca8&0&UID4355"));
        assert_eq!(instance_id("garbage"), None);
    }
}
