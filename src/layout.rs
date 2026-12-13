//! Pure layout logic: physical (mm) placement of screens and cursor mapping between them.

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct PxRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PxRect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
    pub fn w(&self) -> i32 {
        self.right - self.left
    }
    pub fn h(&self) -> i32 {
        self.bottom - self.top
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Screen {
    /// Stable id (EDID hardware id + instance), used as the config key.
    pub name: String,
    /// Human name from EDID, e.g. "DELL U2720Q"; may be empty.
    pub label: String,
    /// True when the physical size is a 96-DPI guess, not reported by the monitor.
    pub estimated: bool,
    pub px: PxRect,
    /// Physical position (mm) of the top-left corner.
    pub x_mm: f64,
    pub y_mm: f64,
    /// Physical size (mm).
    pub w_mm: f64,
    pub h_mm: f64,
}

impl Screen {
    fn mm_per_px_x(&self) -> f64 {
        self.w_mm / self.px.w() as f64
    }
    fn mm_per_px_y(&self) -> f64 {
        self.h_mm / self.px.h() as f64
    }
    fn to_mm(&self, x: i32, y: i32) -> (f64, f64) {
        (
            self.x_mm + (x - self.px.left) as f64 * self.mm_per_px_x(),
            self.y_mm + (y - self.px.top) as f64 * self.mm_per_px_y(),
        )
    }
    fn contains_mm(&self, x: f64, y: f64) -> bool {
        x >= self.x_mm && x < self.x_mm + self.w_mm && y >= self.y_mm && y < self.y_mm + self.h_mm
    }
    fn in_row(&self, y: f64) -> bool {
        y >= self.y_mm && y < self.y_mm + self.h_mm
    }
    fn in_col(&self, x: f64) -> bool {
        x >= self.x_mm && x < self.x_mm + self.w_mm
    }
    fn to_px(&self, x: f64, y: f64) -> (i32, i32) {
        let px = self.px.left + ((x - self.x_mm) / self.mm_per_px_x()).floor() as i32;
        let py = self.px.top + ((y - self.y_mm) / self.mm_per_px_y()).floor() as i32;
        (
            px.clamp(self.px.left, self.px.right - 1),
            py.clamp(self.px.top, self.px.bottom - 1),
        )
    }
    /// Diagonal in inches, for display.
    pub fn diagonal_in(&self) -> f64 {
        (self.w_mm * self.w_mm + self.h_mm * self.h_mm).sqrt() / 25.4
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Options {
    /// Allow diagonal jumps through a corner to a screen touching only at that corner.
    pub corner: bool,
    /// Leaving the last screen on the right/left re-enters on the opposite side.
    pub loop_x: bool,
    /// Same, top/bottom.
    pub loop_y: bool,
}

/// Fill x_mm/y_mm from the Windows pixel arrangement.
/// Rule: start at screen 0 (primary) at (0,0); each neighbour that touches a placed screen in
/// pixel space is placed touching it physically, with its offset along the shared edge
/// scaled by the placed screen's mm/px (so screens top-aligned in Windows are top-aligned on the desk).
pub fn auto_layout(screens: &mut [Screen]) {
    if screens.is_empty() {
        return;
    }
    let mut placed = vec![false; screens.len()];
    screens[0].x_mm = 0.0;
    screens[0].y_mm = 0.0;
    placed[0] = true;
    let mut queue = vec![0];
    while let Some(a) = queue.pop() {
        for b in 0..screens.len() {
            if placed[b] {
                continue;
            }
            let (pa, pb) = (screens[a].px, screens[b].px);
            let v_overlap = pa.top < pb.bottom && pb.top < pa.bottom;
            let h_overlap = pa.left < pb.right && pb.left < pa.right;
            let ky = screens[a].mm_per_px_y();
            let kx = screens[a].mm_per_px_x();
            let (ax, ay, aw, ah) = (screens[a].x_mm, screens[a].y_mm, screens[a].w_mm, screens[a].h_mm);
            let (bw, bh) = (screens[b].w_mm, screens[b].h_mm);
            let pos = if v_overlap && pb.left == pa.right {
                Some((ax + aw, ay + (pb.top - pa.top) as f64 * ky))
            } else if v_overlap && pb.right == pa.left {
                Some((ax - bw, ay + (pb.top - pa.top) as f64 * ky))
            } else if h_overlap && pb.top == pa.bottom {
                Some((ax + (pb.left - pa.left) as f64 * kx, ay + ah))
            } else if h_overlap && pb.bottom == pa.top {
                Some((ax + (pb.left - pa.left) as f64 * kx, ay - bh))
            } else {
                None
            };
            if let Some((x, y)) = pos {
                screens[b].x_mm = x;
                screens[b].y_mm = y;
                placed[b] = true;
                queue.push(b);
            }
        }
    }
    // shortcut: screens not touching any other keep a pixel-scaled guess; fix them in the editor.
    for i in 0..screens.len() {
        if !placed[i] {
            screens[i].x_mm = screens[i].px.left as f64 * screens[i].mm_per_px_x();
            screens[i].y_mm = screens[i].px.top as f64 * screens[i].mm_per_px_y();
        }
    }
}

/// Cursor on screen `from` tries to move to pixel (x, y) outside it.
/// Returns the target screen and pixel, or None if the move is blocked.
pub fn cross(sc: &[Screen], from: usize, x: i32, y: i32, o: Options) -> Option<(usize, i32, i32)> {
    let r = sc[from].px;
    let dx = if x < r.left { -1 } else if x >= r.right { 1 } else { 0 };
    let dy = if y < r.top { -1 } else if y >= r.bottom { 1 } else { 0 };
    match (dx, dy) {
        (0, 0) => None,
        (_, 0) | (0, _) => direct(sc, from, x, y).or_else(|| straight(sc, from, x, y, dx, dy, o)),
        _ => {
            if o.corner {
                if let Some(t) = direct(sc, from, x, y) {
                    return Some(t);
                }
            }
            // Pushing diagonally: try sliding through one edge at a time.
            let (cx, cy) = (x.clamp(r.left, r.right - 1), y.clamp(r.top, r.bottom - 1));
            cross(sc, from, x, cy, o).or_else(|| cross(sc, from, cx, y, o))
        }
    }
}

fn direct(sc: &[Screen], from: usize, x: i32, y: i32) -> Option<(usize, i32, i32)> {
    let (mx, my) = sc[from].to_mm(x, y);
    let to = (0..sc.len()).find(|&i| i != from && sc[i].contains_mm(mx, my))?;
    let (px, py) = sc[to].to_px(mx, my);
    Some((to, px, py))
}

/// Nothing right at the exit point: jump a physical gap straight ahead, or loop around.
fn straight(sc: &[Screen], from: usize, x: i32, y: i32, dx: i32, dy: i32, o: Options) -> Option<(usize, i32, i32)> {
    let (mx, my) = sc[from].to_mm(x, y);
    let n = sc.len();
    let lo = |a: &f64, b: &f64| a.total_cmp(b);
    let to = if dx != 0 {
        let row: Vec<usize> = (0..n).filter(|&i| sc[i].in_row(my)).collect();
        let ahead = row.iter().copied().filter(|&i| {
            i != from && if dx > 0 { sc[i].x_mm >= mx } else { sc[i].x_mm + sc[i].w_mm <= mx }
        });
        let near = if dx > 0 {
            ahead.min_by(|&a, &b| lo(&sc[a].x_mm, &sc[b].x_mm))
        } else {
            ahead.max_by(|&a, &b| lo(&(sc[a].x_mm + sc[a].w_mm), &(sc[b].x_mm + sc[b].w_mm)))
        };
        let to = match near {
            Some(t) => t,
            None if o.loop_x && dx > 0 => *row.iter().min_by(|&&a, &&b| lo(&sc[a].x_mm, &sc[b].x_mm))?,
            None if o.loop_x => {
                *row.iter().max_by(|&&a, &&b| lo(&(sc[a].x_mm + sc[a].w_mm), &(sc[b].x_mm + sc[b].w_mm)))?
            }
            None => return None,
        };
        let tx = if dx > 0 { sc[to].x_mm } else { sc[to].x_mm + sc[to].w_mm - 1e-6 };
        (to, sc[to].to_px(tx, my))
    } else {
        let col: Vec<usize> = (0..n).filter(|&i| sc[i].in_col(mx)).collect();
        let ahead = col.iter().copied().filter(|&i| {
            i != from && if dy > 0 { sc[i].y_mm >= my } else { sc[i].y_mm + sc[i].h_mm <= my }
        });
        let near = if dy > 0 {
            ahead.min_by(|&a, &b| lo(&sc[a].y_mm, &sc[b].y_mm))
        } else {
            ahead.max_by(|&a, &b| lo(&(sc[a].y_mm + sc[a].h_mm), &(sc[b].y_mm + sc[b].h_mm)))
        };
        let to = match near {
            Some(t) => t,
            None if o.loop_y && dy > 0 => *col.iter().min_by(|&&a, &&b| lo(&sc[a].y_mm, &sc[b].y_mm))?,
            None if o.loop_y => {
                *col.iter().max_by(|&&a, &&b| lo(&(sc[a].y_mm + sc[a].h_mm), &(sc[b].y_mm + sc[b].h_mm)))?
            }
            None => return None,
        };
        let ty = if dy > 0 { sc[to].y_mm } else { sc[to].y_mm + sc[to].h_mm - 1e-6 };
        (to, sc[to].to_px(mx, ty))
    };
    Some((to.0, to.1 .0, to.1 .1))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// Stretches of each screen's edges (in mm along that edge) where the cursor can cross to
/// another screen ahead, ignoring loops. Used to show the user where crossing works.
pub fn crossing_segments(sc: &[Screen]) -> Vec<(usize, Side, f64, f64)> {
    const EPS: f64 = 0.5;
    let mut out = Vec::new();
    for (i, a) in sc.iter().enumerate() {
        for (j, b) in sc.iter().enumerate() {
            if i == j {
                continue;
            }
            let (ylo, yhi) = (a.y_mm.max(b.y_mm), (a.y_mm + a.h_mm).min(b.y_mm + b.h_mm));
            let (xlo, xhi) = (a.x_mm.max(b.x_mm), (a.x_mm + a.w_mm).min(b.x_mm + b.w_mm));
            if yhi > ylo && b.x_mm >= a.x_mm + a.w_mm - EPS {
                out.push((i, Side::Right, ylo, yhi));
            }
            if yhi > ylo && b.x_mm + b.w_mm <= a.x_mm + EPS {
                out.push((i, Side::Left, ylo, yhi));
            }
            if xhi > xlo && b.y_mm >= a.y_mm + a.h_mm - EPS {
                out.push((i, Side::Bottom, xlo, xhi));
            }
            if xhi > xlo && b.y_mm + b.h_mm <= a.y_mm + EPS {
                out.push((i, Side::Top, xlo, xhi));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const OFF: Options = Options { corner: false, loop_x: false, loop_y: false };

    fn scr(name: &str, l: i32, t: i32, w: i32, h: i32, wmm: f64, hmm: f64) -> Screen {
        Screen {
            name: name.into(),
            px: PxRect { left: l, top: t, right: l + w, bottom: t + h },
            x_mm: 0.0,
            y_mm: 0.0,
            w_mm: wmm,
            h_mm: hmm,
            ..Default::default()
        }
    }

    #[test]
    fn three_screens_row_and_stack() {
        // Laptop below the middle of two side-by-side monitors.
        let mut s = vec![
            scr("M", 0, 0, 2560, 1440, 597.0, 336.0),
            scr("R", 2560, 0, 1920, 1080, 531.0, 299.0),
            scr("L", 640, 1440, 1920, 1200, 300.0, 190.0),
        ];
        auto_layout(&mut s);
        assert_eq!((s[2].x_mm, s[2].y_mm), (640.0 * 597.0 / 2560.0, 336.0));
        // Down from the middle of M lands on the laptop, at the same physical x.
        let (to, x, y) = cross(&s, 0, 1280, 1440, OFF).unwrap();
        assert_eq!((to, y), (2, 1440));
        let mx: f64 = 1280.0 * 597.0 / 2560.0 - 640.0 * 597.0 / 2560.0;
        assert_eq!(x, 640 + (mx / (300.0 / 1920.0)).floor() as i32);
        // Down from the far right of M: nothing below -> blocked.
        assert_eq!(cross(&s, 0, 2550, 1440, OFF), None);
        // Up from the laptop goes back to M.
        assert_eq!(cross(&s, 2, 1000, 1439, OFF).map(|t| t.0), Some(0));
    }

    #[test]
    fn crossing_zones_match_cross() {
        let s = desk();
        let z = crossing_segments(&s);
        // A's right edge is crossable only for B's height (0..299 mm).
        assert!(z.contains(&(0, Side::Right, 0.0, 299.0)));
        assert!(z.contains(&(1, Side::Left, 0.0, 299.0)));
        assert_eq!(z.len(), 2);
    }

    // 27" 4K (597x336 mm) left, 24" 1080p (531x299 mm) right, top-aligned in Windows.
    fn desk() -> Vec<Screen> {
        let mut s = vec![
            scr("A", 0, 0, 3840, 2160, 597.0, 336.0),
            scr("B", 3840, 0, 1920, 1080, 531.0, 299.0),
        ];
        auto_layout(&mut s);
        s
    }

    #[test]
    fn auto_layout_places_neighbour_touching() {
        let s = desk();
        assert_eq!((s[1].x_mm, s[1].y_mm), (597.0, 0.0));
    }

    #[test]
    fn crossing_keeps_physical_height() {
        let s = desk();
        // Half-way down the 4K screen = 168 mm; on B that is pixel 168/299*1080 = 606.
        let (to, x, y) = cross(&s, 0, 3840, 1080, OFF).unwrap();
        assert_eq!((to, x), (1, 3840));
        assert_eq!(y, (168.0 / (299.0 / 1080.0)) as i32);
    }

    #[test]
    fn crossing_back_is_inverse() {
        let s = desk();
        let (to, x, y) = cross(&s, 1, 3839, 500, OFF).unwrap();
        assert_eq!((to, x), (0, 3838)); // B px is ~1.8 A px wide
        let mm: f64 = 500.0 * 299.0 / 1080.0;
        assert_eq!(y, (mm / (336.0 / 2160.0)).floor() as i32);
    }

    #[test]
    fn blocked_where_nothing_is_physically_there() {
        let s = desk();
        // Bottom of A (2100px = 326 mm) is below B's 299 mm height: blocked.
        assert_eq!(cross(&s, 0, 3840, 2100, OFF), None);
        assert_eq!(cross(&s, 0, -1, 10, OFF), None);
    }

    #[test]
    fn vertical_neighbour_and_left_neighbour() {
        let mut s = vec![
            scr("A", 0, 0, 1920, 1080, 531.0, 299.0),
            scr("B", 0, 1080, 1920, 1080, 531.0, 299.0),
            scr("C", -1920, 0, 1920, 1080, 531.0, 299.0),
        ];
        auto_layout(&mut s);
        assert_eq!((s[1].x_mm, s[1].y_mm), (0.0, 299.0));
        assert_eq!((s[2].x_mm, s[2].y_mm), (-531.0, 0.0));
        assert_eq!(cross(&s, 0, 100, 1080, OFF), Some((1, 100, 1080)));
        assert_eq!(cross(&s, 0, -1, 50, OFF), Some((2, -1, 50)));
    }

    #[test]
    fn jumps_physical_gap() {
        let mut s = desk();
        s[1].x_mm = 620.0; // 23 mm bezel gap
        let (to, x, _) = cross(&s, 0, 3840, 100, OFF).unwrap();
        assert_eq!((to, x), (1, 3840));
    }

    #[test]
    fn loops() {
        let s = desk();
        let lx = Options { loop_x: true, ..OFF };
        // Right edge of B wraps to left edge of A.
        assert_eq!(cross(&s, 1, 5760, 100, lx).map(|t| (t.0, t.1)), Some((0, 0)));
        // Left edge of A wraps to right edge of B.
        assert_eq!(cross(&s, 0, -1, 100, lx).map(|t| (t.0, t.1)), Some((1, 5759)));
        // Single screen column: top of A wraps to bottom of A.
        let ly = Options { loop_y: true, ..OFF };
        assert_eq!(cross(&s, 0, 3000, -1, ly).map(|t| (t.0, t.2)), Some((0, 2159)));
        assert_eq!(cross(&s, 0, 3000, -1, OFF), None);
    }

    #[test]
    fn corner_crossing() {
        // B touches A only at A's bottom-right corner.
        let mut s = vec![scr("A", 0, 0, 1000, 1000, 300.0, 300.0), scr("B", 1000, 1000, 1000, 1000, 300.0, 300.0)];
        auto_layout(&mut s); // not pixel-adjacent: pixel-scaled guess puts B at (300,300)
        assert_eq!((s[1].x_mm, s[1].y_mm), (300.0, 300.0));
        assert_eq!(cross(&s, 0, 1000, 1000, OFF), None);
        let c = Options { corner: true, ..OFF };
        assert_eq!(cross(&s, 0, 1000, 1000, c), Some((1, 1000, 1000)));
    }

    #[test]
    fn diagonal_push_slides_through_edge() {
        let s = desk();
        // Pushing right+up at the top-right corner of A still crosses into B.
        assert_eq!(cross(&s, 0, 3840, -1, OFF).map(|t| t.0), Some(1));
    }
}
