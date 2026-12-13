//! Settings window: drag screens to match the desk, edit sizes and options.
//! Every change is applied automatically; "Undo changes" returns to how things were when
//! the window opened.

use crate::config::{self, Config};
use crate::daemon::{self, wide, DAEMON_CLASS, SETTINGS_TITLE, WM_RELOAD};
use crate::i18n::tr;
use crate::layout::{auto_layout, crossing_segments, Screen, Side};
use crate::{icon, monitors};
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

const BG: Color32 = Color32::from_rgb(15, 17, 23);
const SURFACE: Color32 = Color32::from_rgb(23, 26, 35);
const SURFACE2: Color32 = Color32::from_rgb(32, 36, 48);
const BORDER: Color32 = Color32::from_rgb(42, 47, 63);
const TEXT: Color32 = Color32::from_rgb(230, 232, 239);
const MUTED: Color32 = Color32::from_rgb(138, 144, 162);
const ACCENT: Color32 = Color32::from_rgb(99, 102, 241);
const CYAN: Color32 = Color32::from_rgb(34, 211, 238);
const GREEN: Color32 = Color32::from_rgb(52, 211, 153);
const AMBER: Color32 = Color32::from_rgb(251, 191, 36);
const RED: Color32 = Color32::from_rgb(248, 113, 113);

/// ID-1 card (bank card, ID card, driving licence): ISO/IEC 7810.
const CARD_W_MM: f64 = 85.60;
const CARD_H_MM: f64 = 53.98;

pub fn run() {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(SETTINGS_TITLE)
            .with_inner_size([1180.0, 800.0])
            .with_min_inner_size([920.0, 600.0])
            .with_icon(egui::IconData { rgba: icon::rgba(64), width: 64, height: 64 }),
        ..Default::default()
    };
    let _ = eframe::run_native(SETTINGS_TITLE, options, Box::new(|cc| Ok(Box::new(App::new(cc)))));
}

fn sb(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("sb".into()))
}

/// Use the system's Segoe UI when available so the window feels native.
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::path::PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into())).join("Fonts");
    for (name, file) in [("segoe", "segoeui.ttf"), ("segoe-sb", "seguisb.ttf")] {
        if let Ok(bytes) = std::fs::read(dir.join(file)) {
            fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
        }
    }
    let mut prop = fonts.families[&FontFamily::Proportional].clone();
    if fonts.font_data.contains_key("segoe") {
        prop.insert(0, "segoe".into());
    }
    let mut semibold = prop.clone();
    if fonts.font_data.contains_key("segoe-sb") {
        semibold.insert(0, "segoe-sb".into());
    }
    fonts.families.insert(FontFamily::Proportional, prop);
    fonts.families.insert(FontFamily::Name("sb".into()), semibold);
    ctx.set_fonts(fonts);
}

fn setup_style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = SURFACE;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.window_corner_radius = CornerRadius::same(14);
    v.extreme_bg_color = Color32::from_rgb(11, 13, 18);
    v.faint_bg_color = SURFACE2;
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.hyperlink_color = CYAN;
    v.override_text_color = Some(TEXT);
    let r = CornerRadius::same(8);
    for (w, fill, stroke) in [
        (&mut v.widgets.noninteractive, SURFACE, BORDER),
        (&mut v.widgets.inactive, SURFACE2, BORDER),
        (&mut v.widgets.hovered, Color32::from_rgb(44, 49, 66), Color32::from_rgb(70, 76, 98)),
        (&mut v.widgets.active, Color32::from_rgb(52, 58, 78), ACCENT),
        (&mut v.widgets.open, SURFACE2, BORDER),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0_f32, stroke);
        w.corner_radius = r;
        w.fg_stroke.color = TEXT;
    }
    ctx.set_theme(egui::Theme::Dark); // ignore Windows light mode
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.spacing.item_spacing = Vec2::new(8.0, 7.0);
        s.spacing.button_padding = Vec2::new(14.0, 7.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.scroll = egui::style::ScrollStyle::solid(); // a visible bar says "there is more below"
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.5));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.5));
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.5));
    });
}

/// Dark native title bar on Windows 10/11 to match the window. False until the window exists.
fn dark_title_bar() -> bool {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    let Some(h) = daemon::find_own_window(SETTINGS_TITLE) else { return false };
    unsafe {
        let on: i32 = 1;
        DwmSetWindowAttribute(h, 20, (&on as *const i32).cast(), 4); // DWMWA_USE_IMMERSIVE_DARK_MODE
        let color: u32 = (BG.b() as u32) << 16 | (BG.g() as u32) << 8 | BG.r() as u32;
        DwmSetWindowAttribute(h, 35, (&color as *const u32).cast(), 4); // DWMWA_CAPTION_COLOR (Win11)
    }
    true
}

/// Pixel rect of the monitor this window is on, and whether the window lies entirely on it
/// (otherwise the drawn card may use another monitor's scale).
fn window_monitor() -> Option<((i32, i32, i32, i32), bool)> {
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let h = daemon::find_own_window(SETTINGS_TITLE)?;
    unsafe {
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi);
        let mut w = std::mem::zeroed();
        GetWindowRect(h, &mut w);
        let r = mi.rcMonitor;
        let slack = 16; // invisible resize borders
        let inside = w.left + slack >= r.left && w.top >= r.top && w.right - slack <= r.right && w.bottom - slack <= r.bottom;
        Some(((r.left, r.top, r.right, r.bottom), inside))
    }
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(40.0, 22.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let r = rect.height() / 2.0;
    let bg = mix(Color32::from_rgb(58, 63, 82), ACCENT, t);
    let bg = if resp.hovered() { mix(bg, Color32::WHITE, 0.08) } else { bg };
    ui.painter().rect_filled(rect, r, bg);
    let cx = egui::lerp((rect.left() + r)..=(rect.right() - r), t);
    ui.painter().circle_filled(Pos2::new(cx, rect.center().y), r - 3.0, Color32::WHITE);
    resp
}

/// Title + description on the left, switch on the right.
fn toggle_row(ui: &mut egui::Ui, on: &mut bool, title: &str, desc: &str) {
    ui.horizontal_top(|ui| {
        let w = ui.available_width() - 52.0;
        ui.vertical(|ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(title).font(sb(14.5)));
            ui.label(RichText::new(desc).size(12.5).color(MUTED));
        });
        ui.add_space(4.0);
        toggle(ui, on).on_hover_text(title);
    });
    ui.add_space(6.0);
}

fn card(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    card_with(ui, title, BORDER, add);
}

fn card_with(ui: &mut egui::Ui, title: &str, stroke: Color32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, stroke))
        .corner_radius(12)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !title.is_empty() {
                ui.label(RichText::new(title.to_uppercase()).font(sb(11.5)).color(MUTED).extra_letter_spacing(1.2));
                ui.add_space(2.0);
            }
            add(ui);
        });
    ui.add_space(10.0);
}

fn primary_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).font(sb(14.5)).color(Color32::WHITE)).fill(ACCENT).stroke(Stroke::NONE)
}

fn ghost_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).color(TEXT)).fill(Color32::TRANSPARENT)
}

fn key_cap(ui: &mut egui::Ui, k: &str) {
    egui::Frame::new()
        .fill(SURFACE2)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(5)
        .inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(k).font(sb(11.5)));
        });
}

struct View {
    min: (f64, f64),
    scale: f32,
    origin: Pos2,
}

struct Calib {
    screen: usize,
    /// Card scale being tried: physical pixels per millimetre. Bigger = bigger card.
    px_per_mm: f64,
    start: f64,
}

impl Calib {
    fn new(screen: usize, s: &Screen) -> Self {
        let p = s.px.w() as f64 / s.w_mm;
        Calib { screen, px_per_mm: p, start: p }
    }
}

struct App {
    cfg: Config,
    /// What is on disk now (auto-applied).
    saved: Config,
    /// What was on disk when the window opened, for "Undo changes".
    initial: Config,
    screens: Vec<Screen>,
    sel: usize,
    exclude_text: String,
    toast: Option<(String, Color32, Instant)>,
    pending: Option<Instant>,
    view: Option<View>,
    drag_raw: (f64, f64),
    logo: egui::TextureHandle,
    title_bar_done: bool,
    last_poll: Instant,
    open_apps: Vec<String>,
    load_error: Option<String>,
    welcome: bool,
    calib: Option<Calib>,
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        setup_fonts(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);
        let logo = cc.egui_ctx.load_texture(
            "logo",
            egui::ColorImage::from_rgba_unmultiplied([128, 128], &icon::rgba(128)),
            egui::TextureOptions::LINEAR,
        );
        let mut app = App {
            cfg: Config::default(),
            saved: Config::default(),
            initial: Config::default(),
            screens: Vec::new(),
            sel: 0,
            exclude_text: String::new(),
            toast: None,
            pending: None,
            view: None,
            drag_raw: (0.0, 0.0),
            logo,
            title_bar_done: false,
            last_poll: Instant::now(),
            open_apps: Vec::new(),
            load_error: None,
            welcome: false,
            calib: None,
        };
        app.revert();
        app.initial = app.saved.clone();
        app.welcome = app.cfg.screens.is_empty();
        app
    }

    /// Reload everything from disk and the monitors.
    fn revert(&mut self) {
        match config::try_load() {
            Ok(c) => {
                self.cfg = c;
                self.load_error = None;
            }
            Err(e) => {
                self.cfg = Config::default();
                self.load_error = Some(e);
            }
        }
        self.cfg.start_with_windows = config::start_with_windows(); // the registry is the truth
        self.screens = monitors::load(&self.cfg);
        self.exclude_text = self.cfg.exclude.join("\n");
        self.sel = self.sel.min(self.screens.len().saturating_sub(1));
        self.view = None;
        self.saved = self.current();
        self.pending = None;
    }

    /// What would be written to disk right now.
    fn current(&self) -> Config {
        let mut c = self.cfg.clone();
        c.store_screens(&self.screens);
        c.exclude = self.exclude_text.lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect();
        c
    }

    fn write(&mut self, mut c: Config) -> bool {
        // `enabled` is owned by the header switch, tray and hotkey, which write it at once.
        if let Ok(disk) = config::try_load() {
            c.enabled = disk.enabled;
        }
        if let Err(e) = config::save(&c) {
            self.toast = Some((format!("{}: {e}", tr("No se pudo guardar", "Could not save")), RED, Instant::now()));
            return false;
        }
        config::set_start_with_windows(c.start_with_windows);
        notify_daemon();
        self.load_error = None;
        self.cfg.enabled = c.enabled;
        self.saved = c;
        true
    }

    /// Apply edits shortly after the user stops changing things (never mid-drag).
    fn auto_apply(&mut self, ctx: &egui::Context) {
        if self.current() == self.saved {
            self.pending = None;
            return;
        }
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let since = *self.pending.get_or_insert_with(Instant::now);
        if since.elapsed() >= Duration::from_millis(350) {
            self.pending = None;
            self.write(self.current());
        } else {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn undo_all(&mut self) {
        let initial = self.initial.clone();
        if self.write(initial) {
            self.revert();
            self.toast = Some((tr("Cambios deshechos", "Changes undone").into(), MUTED, Instant::now()));
        }
    }

    /// The on/off switch applies immediately, like the tray menu and the hotkey.
    fn set_enabled(&mut self, on: bool) {
        let Ok(mut disk) = config::try_load() else {
            self.toast = Some((tr("Arregla primero el archivo de configuración", "Fix the settings file first").into(), RED, Instant::now()));
            self.cfg.enabled = !on;
            return;
        };
        disk.enabled = on;
        if let Err(e) = config::save(&disk) {
            self.toast = Some((format!("{}: {e}", tr("No se pudo guardar", "Could not save")), RED, Instant::now()));
            return;
        }
        notify_daemon();
        self.saved.enabled = on;
        let msg = if on { tr("MilliMouse activado", "MilliMouse on") } else { tr("MilliMouse desactivado", "MilliMouse off") };
        self.toast = Some((msg.into(), if on { GREEN } else { MUTED }, Instant::now()));
    }

    /// Re-place screens from the Windows arrangement, keeping the sizes the user set.
    fn place_from_windows(&mut self) {
        let mut d = monitors::detect();
        for s in &mut d {
            if let Some(o) = self.screens.iter().find(|o| o.name == s.name) {
                (s.w_mm, s.h_mm) = (o.w_mm, o.h_mm);
            }
        }
        auto_layout(&mut d);
        self.screens = d;
        self.view = None;
        self.toast = Some((tr("Colocadas según Windows", "Placed from Windows").into(), CYAN, Instant::now()));
    }

    fn snap(&self, i: usize, x: f64, y: f64, tol: f64) -> (f64, f64) {
        let me = &self.screens[i];
        let best = |v: f64, cands: Vec<f64>| {
            cands
                .into_iter()
                .filter(|c| (c - v).abs() < tol)
                .min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs()))
                .unwrap_or(v)
        };
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        for (_, o) in self.screens.iter().enumerate().filter(|(j, _)| *j != i) {
            xs.extend([o.x_mm - me.w_mm, o.x_mm + o.w_mm, o.x_mm, o.x_mm + o.w_mm - me.w_mm]);
            ys.extend([o.y_mm - me.h_mm, o.y_mm + o.h_mm, o.y_mm, o.y_mm + o.h_mm - me.h_mm]);
        }
        (best(x, xs), best(y, ys))
    }

    /// A new port for a model with several saved, disconnected entries: the saved values could
    /// not be applied, so the user should check this screen.
    fn ambiguous(&self, i: usize) -> bool {
        let model = |n: &str| n.split('#').next().unwrap_or(n).to_owned();
        // Same rule as Config::apply_to: identical models pair up only when the counts match.
        let m = model(&self.screens[i].name);
        let valid = || self.cfg.screens.iter().filter(|c| c.is_valid());
        let saved = |n: &str| valid().any(|c| c.name == n);
        let detected = |n: &str| self.screens.iter().any(|d| d.name == n);
        let gone = valid().filter(|c| model(&c.name) == m && !detected(&c.name)).count();
        let new = self.screens.iter().filter(|d| model(&d.name) == m && !saved(&d.name)).count();
        !saved(&self.screens[i].name) && gone > 0 && gone != new
    }

    fn screen_title(&self, i: usize) -> String {
        let s = &self.screens[i];
        if s.label.is_empty() {
            format!("{} {}", tr("Pantalla", "Screen"), i + 1)
        } else {
            format!("{} · {}", i + 1, s.label)
        }
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::hover());
        let area = resp.rect;
        painter.rect_filled(area, CornerRadius::same(14), Color32::from_rgb(11, 13, 18));
        painter.rect_stroke(area, CornerRadius::same(14), Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
        let mut gy = area.top() + 14.0;
        while gy < area.bottom() - 4.0 {
            let mut gx = area.left() + 14.0;
            while gx < area.right() - 4.0 {
                painter.circle_filled(Pos2::new(gx, gy), 1.0, Color32::from_rgb(30, 34, 46));
                gx += 22.0;
            }
            gy += 22.0;
        }
        painter.text(
            area.left_top() + Vec2::new(16.0, 14.0),
            egui::Align2::LEFT_TOP,
            tr(
                "Arrastra las pantallas para que coincidan con tu mesa · se ajustan solas a los bordes",
                "Drag the screens to match your desk · they snap to each other's edges",
            ),
            FontId::proportional(12.5),
            MUTED,
        );
        if self.screens.is_empty() {
            return;
        }
        // Freeze the view while dragging so the screen does not jump under the pointer.
        if self.view.is_none() || !ui.input(|i| i.pointer.any_down()) {
            let minx = self.screens.iter().map(|s| s.x_mm).fold(f64::MAX, f64::min);
            let miny = self.screens.iter().map(|s| s.y_mm).fold(f64::MAX, f64::min);
            let maxx = self.screens.iter().map(|s| s.x_mm + s.w_mm).fold(f64::MIN, f64::max);
            let maxy = self.screens.iter().map(|s| s.y_mm + s.h_mm).fold(f64::MIN, f64::max);
            let m = 70.0;
            let scale =
                ((area.width() - 2.0 * m) / (maxx - minx) as f32).min((area.height() - 2.0 * m) / (maxy - miny) as f32);
            let used = Vec2::new((maxx - minx) as f32, (maxy - miny) as f32) * scale;
            self.view = Some(View { min: (minx, miny), scale, origin: area.center() - used / 2.0 });
        }
        let v = self.view.as_ref().unwrap();
        let (scale, origin, min) = (v.scale, v.origin, v.min);
        let to_screen =
            |x: f64, y: f64| origin + Vec2::new(((x - min.0) as f32) * scale, ((y - min.1) as f32) * scale);
        let rect_of = |s: &Screen| Rect::from_min_max(to_screen(s.x_mm, s.y_mm), to_screen(s.x_mm + s.w_mm, s.y_mm + s.h_mm));

        let mut hovered = None;
        for i in 0..self.screens.len() {
            let rect = rect_of(&self.screens[i]);
            let r = ui.interact(rect, ui.id().with(("screen", i)), Sense::click_and_drag());
            if r.clicked() || r.drag_started() {
                self.sel = i;
                self.drag_raw = (self.screens[i].x_mm, self.screens[i].y_mm);
            }
            if r.dragged() {
                let d = r.drag_delta();
                self.drag_raw.0 += (d.x / scale) as f64;
                self.drag_raw.1 += (d.y / scale) as f64;
                let (x, y) = self.snap(i, self.drag_raw.0, self.drag_raw.1, 12.0 / scale as f64);
                (self.screens[i].x_mm, self.screens[i].y_mm) = (x, y);
            }
            if r.hovered() {
                hovered = Some(i);
                ui.ctx().set_cursor_icon(if r.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
            }
        }

        let mut order: Vec<usize> = (0..self.screens.len()).filter(|&i| i != self.sel).collect();
        order.push(self.sel);
        for i in order {
            let s = &self.screens[i];
            let rect = rect_of(s).shrink(2.0);
            let selected = i == self.sel;
            let hot = hovered == Some(i);
            let shadow = egui::epaint::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(120) };
            painter.add(shadow.as_shape(rect, CornerRadius::same(10)));
            painter.rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(8, 9, 13));
            let panel = rect.shrink((rect.height() * 0.035).clamp(3.0, 9.0));
            let base = if selected { Color32::from_rgb(38, 40, 92) } else { Color32::from_rgb(28, 32, 44) };
            let base = if hot && !selected { mix(base, Color32::WHITE, 0.05) } else { base };
            painter.rect_filled(panel, CornerRadius::same(6), base);
            let border = if selected { Stroke::new(2.0_f32, CYAN) } else { Stroke::new(1.0_f32, Color32::from_rgb(56, 62, 82)) };
            painter.rect_stroke(rect, CornerRadius::same(10), border, StrokeKind::Inside);

            let c = panel.center();
            let big: f32 = (panel.height() * 0.26).clamp(16.0, 60.0);
            let num_col = if selected { CYAN } else { Color32::from_gray(205) };
            painter.text(c - Vec2::new(0.0, big * 0.5), egui::Align2::CENTER_CENTER, format!("{}", i + 1), sb(big), num_col);
            let small: f32 = (panel.height() * 0.06).clamp(11.0, 14.0);
            painter.text(
                c + Vec2::new(0.0, big * 0.35),
                egui::Align2::CENTER_TOP,
                format!("{:.1}\" · {} × {}", s.diagonal_in(), s.px.w(), s.px.h()),
                sb(small),
                TEXT,
            );
            painter.text(
                c + Vec2::new(0.0, big * 0.35 + small * 1.5),
                egui::Align2::CENTER_TOP,
                format!("{:.0} × {:.0} mm", s.w_mm, s.h_mm),
                FontId::proportional(small),
                MUTED,
            );
            if !s.label.is_empty() && panel.height() > 90.0 {
                painter.text(Pos2::new(c.x, panel.bottom() - 10.0), egui::Align2::CENTER_BOTTOM, &s.label, FontId::proportional(small), MUTED);
            }
            if s.estimated {
                painter.text(panel.right_top() + Vec2::new(-10.0, 8.0), egui::Align2::RIGHT_TOP, tr("tamaño dudoso", "size unverified"), sb(11.0), AMBER);
            }
            if i == 0 {
                let label = tr("Principal", "Primary");
                let pill = Rect::from_min_size(panel.left_top() + Vec2::new(8.0, 8.0), Vec2::new(74.0, 20.0));
                painter.rect_filled(pill, 10.0, Color32::from_rgba_unmultiplied(99, 102, 241, 60));
                painter.text(pill.center(), egui::Align2::CENTER_CENTER, label, sb(11.0), Color32::from_rgb(199, 200, 255));
            }
        }

        // Where the cursor can cross: green bars along the edges.
        for &(i, side, a, b) in &crossing_segments(&self.screens) {
            let s = &self.screens[i];
            let inset = 5.0_f32;
            let (p, q, n) = match side {
                Side::Right => (to_screen(s.x_mm + s.w_mm, a), to_screen(s.x_mm + s.w_mm, b), Vec2::new(-inset, 0.0)),
                Side::Left => (to_screen(s.x_mm, a), to_screen(s.x_mm, b), Vec2::new(inset, 0.0)),
                Side::Bottom => (to_screen(a, s.y_mm + s.h_mm), to_screen(b, s.y_mm + s.h_mm), Vec2::new(0.0, -inset)),
                Side::Top => (to_screen(a, s.y_mm), to_screen(b, s.y_mm), Vec2::new(0.0, inset)),
            };
            let along = (q - p).normalized() * 6.0;
            painter.line_segment([p + n + along, q + n - along], Stroke::new(3.0_f32, GREEN.gamma_multiply(0.85)));
        }
        let legend = Pos2::new(area.right() - 20.0, area.bottom() - 22.0);
        let text = tr("el cursor cruza solo por las zonas verdes", "the cursor crosses only at green edges");
        let lw = painter.text(legend, egui::Align2::RIGHT_CENTER, text, FontId::proportional(12.0), MUTED).width();
        let lx = legend.x - lw - 10.0;
        painter.line_segment([Pos2::new(lx - 22.0, legend.y), Pos2::new(lx, legend.y)], Stroke::new(3.0_f32, GREEN));

        // Physical scale bar.
        let len_mm = [50.0, 100.0, 200.0, 500.0, 1000.0].into_iter().find(|l| (l * scale) >= 70.0).unwrap_or(1000.0);
        let a = Pos2::new(area.left() + 20.0, area.bottom() - 22.0);
        let b = a + Vec2::new(len_mm * scale, 0.0);
        let st = Stroke::new(1.5_f32, MUTED);
        painter.line_segment([a, b], st);
        painter.line_segment([a - Vec2::new(0.0, 5.0), a + Vec2::new(0.0, 5.0)], st);
        painter.line_segment([b - Vec2::new(0.0, 5.0), b + Vec2::new(0.0, 5.0)], st);
        painter.text(b + Vec2::new(8.0, 0.0), egui::Align2::LEFT_CENTER, format!("{} cm", len_mm / 10.0), FontId::proportional(12.0), MUTED);
    }

    fn side(&mut self, ui: &mut egui::Ui) {
        if let Some(e) = &self.load_error {
            card_with(ui, "", RED, |ui| {
                ui.label(RichText::new(tr("Configuración dañada", "Settings file damaged")).font(sb(14.5)).color(RED));
                ui.label(
                    RichText::new(format!(
                        "{} {e}",
                        tr(
                            "Se guardó una copia en config.toml.bak y se usan valores por defecto. Cualquier cambio reemplazará el archivo.",
                            "A copy was saved as config.toml.bak and defaults are in use. Any change will replace the file.",
                        )
                    ))
                    .size(12.5)
                    .color(MUTED),
                );
            });
        }
        let sel = self.sel;
        if sel < self.screens.len() {
            let title = self.screen_title(sel);
            let ambiguous = self.ambiguous(sel);
            let mut calibrate = false;
            let s = &mut self.screens[sel];
            card(ui, tr("Pantalla seleccionada", "Selected screen"), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).font(sb(18.0)));
                    if sel == 0 {
                        ui.label(RichText::new(tr("Principal", "Primary")).size(12.0).color(Color32::from_rgb(199, 200, 255)));
                    }
                });
                let dpi = s.px.w() as f64 / (s.w_mm / 25.4);
                ui.label(
                    RichText::new(format!("{:.1}\"  ·  {} × {} px  ·  {:.0} {}", s.diagonal_in(), s.px.w(), s.px.h(), dpi, tr("ppp reales", "real PPI")))
                        .size(12.5)
                        .color(MUTED),
                );
                egui::Grid::new("dims").num_columns(4).spacing([10.0, 8.0]).show(ui, |ui| {
                    ui.label(RichText::new(tr("Ancho", "Width")).color(MUTED));
                    ui.add(egui::DragValue::new(&mut s.w_mm).speed(0.5).range(50.0..=3000.0).max_decimals(1).suffix(" mm"));
                    ui.label(RichText::new(tr("Alto", "Height")).color(MUTED));
                    ui.add(egui::DragValue::new(&mut s.h_mm).speed(0.5).range(50.0..=3000.0).max_decimals(1).suffix(" mm"));
                    ui.end_row();
                    ui.label(RichText::new("X").color(MUTED));
                    ui.add(egui::DragValue::new(&mut s.x_mm).speed(0.5).max_decimals(1).suffix(" mm"));
                    ui.label(RichText::new("Y").color(MUTED));
                    ui.add(egui::DragValue::new(&mut s.y_mm).speed(0.5).max_decimals(1).suffix(" mm"));
                    ui.end_row();
                });
                if ambiguous {
                    ui.label(
                        RichText::new(tr(
                            "Tienes guardados varios monitores de este modelo y no sé cuál es este. Revisa su tamaño y posición.",
                            "Several monitors of this model are saved and this one cannot be told apart. Check its size and position.",
                        ))
                        .size(12.5)
                        .color(AMBER),
                    );
                }
                if s.estimated {
                    ui.label(
                        RichText::new(tr("El monitor no da un tamaño fiable. Calíbralo con una tarjeta.", "The monitor does not report a reliable size. Calibrate it with a card."))
                            .size(12.5)
                            .color(AMBER),
                    );
                }
                calibrate = ui
                    .button(tr("Calibrar con una tarjeta…", "Calibrate with a card…"))
                    .on_hover_text(tr("Comprueba el tamaño real con una tarjeta bancaria o un DNI", "Check the real size with a bank card or ID card"))
                    .clicked();
            });
            if calibrate {
                self.calib = Some(Calib::new(sel, &self.screens[sel]));
            }
        }
        card(ui, tr("Cruce entre pantallas", "Crossing"), |ui| {
            toggle_row(ui, &mut self.cfg.corner, tr("Cruzar por las esquinas", "Cross at corners"), tr("Salta en diagonal a una pantalla que solo toca la esquina.", "Jump diagonally to a screen that only touches a corner."));
            toggle_row(ui, &mut self.cfg.loop_x, tr("Bucle horizontal", "Horizontal loop"), tr("Al salir por un lado entras por el contrario.", "Leave one side, come back on the other."));
            toggle_row(ui, &mut self.cfg.loop_y, tr("Bucle vertical", "Vertical loop"), tr("Al salir por arriba entras por abajo.", "Leave the top, come back at the bottom."));
        });
        card(ui, tr("General", "General"), |ui| {
            toggle_row(ui, &mut self.cfg.start_with_windows, tr("Iniciar con Windows", "Start with Windows"), tr("Arranca en la bandeja al encender el PC.", "Starts in the tray when you sign in."));
            toggle_row(ui, &mut self.cfg.auto_update, tr("Actualizar automáticamente", "Update automatically"), tr("Instala solo las versiones nuevas de GitHub y se reinicia.", "Installs new versions from GitHub by itself and restarts."));
            toggle_row(ui, &mut self.cfg.pause_fullscreen, tr("Pausar en pantalla completa", "Pause in full screen"), tr("Los juegos a pantalla completa controlan el cursor ellos mismos.", "Full-screen games keep control of the cursor."));
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr("Rescate:", "Rescue:")).size(12.5).color(MUTED));
                for k in ["Ctrl", "Alt", "Shift", "M"] {
                    key_cap(ui, k);
                }
                ui.label(RichText::new(tr("activa o desactiva", "turns it on or off")).size(12.5).color(MUTED));
            });
        });
        card(ui, tr("Aplicaciones excluidas", "Excluded apps"), |ui| {
            ui.label(RichText::new(tr("Se pausa mientras alguna esté en primer plano. Una por línea.", "Pauses while one of them is in front. One per line.")).size(12.5).color(MUTED));
            ui.add(
                egui::TextEdit::multiline(&mut self.exclude_text)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("game.exe")
                    .margin(egui::Margin::same(8)),
            );
            let open_apps = &mut self.open_apps;
            let exclude_text = &mut self.exclude_text;
            let r = ui.menu_button(tr("Añadir una app abierta…", "Add an open app…"), |ui| {
                if open_apps.is_empty() {
                    ui.label(RichText::new(tr("No hay otras apps con ventana", "No other apps with a window")).color(MUTED));
                }
                for exe in open_apps.iter() {
                    if ui.button(exe).clicked() {
                        if !exclude_text.lines().any(|l| l.trim().eq_ignore_ascii_case(exe)) {
                            if !exclude_text.is_empty() && !exclude_text.ends_with('\n') {
                                exclude_text.push('\n');
                            }
                            exclude_text.push_str(exe);
                        }
                        ui.close_menu();
                    }
                }
            });
            if r.response.clicked() {
                *open_apps = daemon::open_apps();
            }
        });
    }

    /// Card-on-screen calibration: the user holds a real ID-1 card against the monitor and
    /// adjusts until the drawn card matches. Only possible on the monitor this window is on.
    fn calibration(&mut self, ctx: &egui::Context) {
        let Some(cal) = self.calib.as_mut() else { return };
        let mon = window_monitor();
        let inside = mon.is_some_and(|m| m.1);
        let here = mon
            .and_then(|((l, t, r, b), _)| self.screens.iter().position(|s| (s.px.left, s.px.top, s.px.right, s.px.bottom) == (l, t, r, b)));
        let mut open = true;
        let mut apply = false;
        let mut switch_to = None;
        egui::Window::new(tr("Calibrar con una tarjeta", "Calibrate with a card"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .open(&mut open)
            .frame(egui::Frame::window(&ctx.style()).inner_margin(20))
            .show(ctx, |ui| {
                ui.set_width(520.0);
                let s = &self.screens[cal.screen];
                if here != Some(cal.screen) {
                    ui.label(RichText::new(format!(
                        "{} {}.",
                        tr("Mueve esta ventana a la pantalla", "Move this window to screen"),
                        cal.screen + 1
                    )).font(sb(15.0)));
                    ui.label(RichText::new(tr("La tarjeta tiene que dibujarse en la pantalla que quieres medir.", "The card must be drawn on the screen you want to measure.")).color(MUTED));
                    if let Some(h) = here {
                        if ui.button(format!("{} {}", tr("Calibrar la pantalla", "Calibrate screen"), h + 1)).clicked() {
                            switch_to = Some(h);
                        }
                    }
                    ctx.request_repaint_after(Duration::from_millis(300));
                    return;
                }
                if !inside {
                    ui.label(RichText::new(tr("Coloca la ventana entera dentro de esta pantalla.", "Move the whole window onto this screen.")).font(sb(15.0)).color(AMBER));
                    ui.label(RichText::new(tr("Si está entre dos pantallas, la tarjeta puede dibujarse con la escala equivocada.", "Across two screens, the card may be drawn at the wrong scale.")).color(MUTED));
                    ctx.request_repaint_after(Duration::from_millis(300));
                    return;
                }
                ui.label(RichText::new(tr(
                    "Apoya una tarjeta bancaria o un DNI sobre el rectángulo y ajusta hasta que coincidan los bordes.",
                    "Hold a bank card or ID card against the rectangle and adjust until the edges match.",
                )).color(MUTED));
                ui.add_space(10.0);
                // Physical px per mm for the candidate width, converted to egui points.
                let px_per_mm = cal.px_per_mm;
                let ppp = ctx.pixels_per_point() as f64;
                let size = Vec2::new((CARD_W_MM * px_per_mm / ppp) as f32, (CARD_H_MM * px_per_mm / ppp) as f32);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), size.y + 24.0), Sense::hover());
                let card = Rect::from_center_size(rect.center(), size);
                let p = ui.painter();
                let radius = (3.18 * px_per_mm / ppp) as f32; // ISO corner radius
                p.rect_filled(card, radius, Color32::from_rgb(40, 44, 92));
                p.rect_stroke(card, radius, Stroke::new(2.0_f32, CYAN), StrokeKind::Inside);
                let chip = Rect::from_min_size(card.left_top() + size * Vec2::new(0.1, 0.35), size * Vec2::new(0.14, 0.2));
                p.rect_filled(chip, 3.0, Color32::from_rgb(200, 170, 90));
                p.text(card.center() + Vec2::new(0.0, size.y * 0.3), egui::Align2::CENTER_CENTER, "85,60 × 53,98 mm", FontId::proportional(12.0), MUTED);
                ui.add_space(8.0);
                let range = (cal.start * 0.6)..=(cal.start * 1.6);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Tamaño de la tarjeta", "Card size")).color(MUTED));
                    if ui.button("−").on_hover_text(tr("Tarjeta más pequeña", "Smaller card")).clicked() {
                        cal.px_per_mm *= 0.995;
                    }
                    ui.add(egui::Slider::new(&mut cal.px_per_mm, range.clone()).show_value(false).trailing_fill(true));
                    if ui.button("+").on_hover_text(tr("Tarjeta más grande", "Bigger card")).clicked() {
                        cal.px_per_mm *= 1.005;
                    }
                });
                cal.px_per_mm = cal.px_per_mm.clamp(*range.start(), *range.end());
                let w = s.px.w() as f64 / cal.px_per_mm;
                let h = s.px.h() as f64 / cal.px_per_mm;
                let diag = (w * w + h * h).sqrt() / 25.4;
                ui.label(RichText::new(format!("{}: {:.0} × {:.0} mm · {:.1}\"", tr("Resultado", "Result"), w, h, diag)).font(sb(14.5)));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(primary_button(tr("Usar este tamaño", "Use this size"))).clicked() {
                        apply = true;
                    }
                });
            });
        if let Some(h) = switch_to {
            self.calib = Some(Calib::new(h, &self.screens[h]));
            return;
        }
        if apply {
            let cal = self.calib.take().unwrap();
            let s = &mut self.screens[cal.screen];
            s.w_mm = s.px.w() as f64 / cal.px_per_mm; // square pixels
            s.h_mm = s.px.h() as f64 / cal.px_per_mm;
            s.estimated = false;
            self.view = None;
            self.toast = Some((tr("Tamaño calibrado", "Size calibrated").into(), GREEN, Instant::now()));
        } else if !open {
            self.calib = None;
        }
    }
}

fn notify_daemon() {
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
        let class = wide(DAEMON_CLASS);
        let w = FindWindowW(class.as_ptr(), std::ptr::null());
        if w.is_null() {
            // Daemon not running: start it, elevated through the task when installed.
            if !daemon::run_task() {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).spawn();
                }
            }
        } else {
            PostMessageW(w, WM_RELOAD, 0, 0);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.title_bar_done {
            self.title_bar_done = dark_title_bar();
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        // Follow changes made from the tray or the rescue hotkey while this window is open.
        if self.last_poll.elapsed() > Duration::from_secs(1) {
            self.last_poll = Instant::now();
            if let Ok(disk) = config::try_load() {
                self.cfg.enabled = disk.enabled;
                self.saved.enabled = disk.enabled;
            }
        }
        ctx.request_repaint_after(Duration::from_secs(1));

        egui::TopBottomPanel::top("top")
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(24, 16)).fill(BG))
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.image((self.logo.id(), Vec2::splat(40.0)));
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new("MilliMouse").font(sb(22.0)).color(Color32::WHITE));
                        ui.label(RichText::new(tr("El ratón cruza entre monitores según su tamaño real", "Your mouse crosses monitors by their real size")).size(13.0).color(MUTED));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if toggle(ui, &mut self.cfg.enabled).on_hover_text(tr("Activa o desactiva MilliMouse", "Turn MilliMouse on or off")).changed() {
                            self.set_enabled(self.cfg.enabled);
                        }
                        let (t, c) = if self.cfg.enabled { (tr("Activado", "On"), GREEN) } else { (tr("Desactivado", "Off"), MUTED) };
                        ui.label(RichText::new(t).font(sb(14.5)).color(c));
                    });
                });
            });

        egui::TopBottomPanel::bottom("bottom")
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(24, 12)).fill(SURFACE).stroke(Stroke::new(1.0_f32, BORDER)))
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let toast = self.toast.as_ref().filter(|t| t.2.elapsed() < Duration::from_secs(3));
                    let (msg, col) = match toast {
                        Some((m, c, _)) => (m.clone(), *c),
                        None if self.pending.is_some() => (tr("Aplicando…", "Applying…").into(), MUTED),
                        None => (tr("Los cambios se aplican al momento", "Changes apply instantly").into(), GREEN),
                    };
                    let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.0, col);
                    ui.label(RichText::new(msg).color(col));
                    if toast.is_some() {
                        ctx.request_repaint_after(Duration::from_millis(500));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(primary_button(tr("Cerrar", "Close"))).clicked() {
                            if self.current() != self.saved {
                                self.write(self.current());
                            }
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        let changed = {
                            let mut a = self.saved.clone();
                            a.enabled = self.initial.enabled;
                            a != self.initial
                        };
                        if ui
                            .add_enabled(changed, ghost_button(tr("Deshacer cambios", "Undo changes")))
                            .on_hover_text(tr("Vuelve a como estaba al abrir esta ventana", "Back to how it was when this window opened"))
                            .clicked()
                        {
                            self.undo_all();
                        }
                    });
                });
            });

        egui::SidePanel::right("side")
            .resizable(false)
            .exact_width(370.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 0, right: 20, top: 4, bottom: 10 }).fill(BG))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width() - 12.0);
                        self.side(ui);
                        ui.add_space(24.0); // keep the last card clear of the footer
                    });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 24, right: 16, top: 4, bottom: 16 }).fill(BG))
            .show(ctx, |ui| {
                if self.welcome {
                    card_with(ui, "", ACCENT, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width() - 110.0);
                                ui.label(RichText::new(tr("¡Bienvenido a MilliMouse!", "Welcome to MilliMouse!")).font(sb(15.0)));
                                ui.label(
                                    RichText::new(tr(
                                        "Comprueba que las pantallas están colocadas como en tu mesa. Todo se aplica solo; MilliMouse queda en la bandeja del sistema.",
                                        "Check that the screens are placed like on your desk. Everything applies by itself; MilliMouse lives in the system tray.",
                                    ))
                                    .size(13.0)
                                    .color(MUTED),
                                );
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.add(primary_button(tr("Entendido", "Got it"))).clicked() {
                                    self.welcome = false;
                                    self.write(self.current()); // saving the screens marks setup as done
                                }
                            });
                        });
                    });
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Disposición física", "Physical layout")).font(sb(16.0)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(ghost_button(tr("Colocar según Windows", "Place from Windows")))
                            .on_hover_text(tr("Recalcula la posición física desde la disposición de pantallas de Windows", "Recompute physical positions from Windows' display arrangement"))
                            .clicked()
                        {
                            self.place_from_windows();
                        }
                    });
                });
                self.canvas(ui);
            });

        self.calibration(ctx);
        self.auto_apply(ctx);
    }
}
