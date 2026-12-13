//! App icon drawn in code (used by build.rs for the .ico and by the settings window).

fn sd_round_box(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - hw + r;
    let qy = (py - cy).abs() - hh + r;
    let (ox, oy) = (qx.max(0.0), qy.max(0.0));
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Square RGBA image: indigo-to-cyan rounded tile with a white mouse.
pub fn rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (u, v) = ((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
            let cover = |d: f32| (0.5 - d * s).clamp(0.0, 1.0);
            let tile = cover(sd_round_box(u, v, 0.5, 0.5, 0.5, 0.5, 0.22));
            let t = (u + v) * 0.5;
            let (r, g, b) = (mix(99.0, 6.0, t), mix(102.0, 182.0, t), mix(241.0, 212.0, t));
            let body = cover(sd_round_box(u, v, 0.5, 0.54, 0.2, 0.29, 0.2));
            let lw = (0.022f32).max(0.6 / s);
            let vline = cover(((u - 0.5).abs() - lw).max(v - 0.44));
            let hline = cover((v - 0.44).abs() - lw);
            let white = body * (1.0 - vline.max(hline));
            out.extend_from_slice(&[
                mix(r, 255.0, white) as u8,
                mix(g, 255.0, white) as u8,
                mix(b, 255.0, white) as u8,
                (tile.max(white) * 255.0) as u8,
            ]);
        }
    }
    out
}

/// Multi-size .ico file with 32-bit BMP entries.
#[allow(dead_code)] // used by build.rs only
pub fn ico(sizes: &[u32]) -> Vec<u8> {
    let mut images: Vec<Vec<u8>> = Vec::new();
    for &n in sizes {
        let px = rgba(n);
        let mask_row = n.div_ceil(32) * 4;
        let mut d = Vec::new();
        for v in [40u32, n, n * 2] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.extend_from_slice(&1u16.to_le_bytes());
        d.extend_from_slice(&32u16.to_le_bytes());
        for v in [0u32, n * n * 4 + mask_row * n, 0, 0, 0, 0] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        for y in (0..n).rev() {
            for x in 0..n {
                let i = ((y * n + x) * 4) as usize;
                d.extend_from_slice(&[px[i + 2], px[i + 1], px[i], px[i + 3]]);
            }
        }
        d.resize(d.len() + (mask_row * n) as usize, 0);
        images.push(d);
    }
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (&n, img) in sizes.iter().zip(&images) {
        let b = if n >= 256 { 0 } else { n as u8 };
        out.extend_from_slice(&[b, b, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in images {
        out.extend(img);
    }
    out
}
