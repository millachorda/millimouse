//! Background process: tray icon, low-level mouse hook, rescue hotkey, automatic pauses.
//!
//! Threads: the hook runs alone on its own thread so slow work (disk, process queries) can
//! never make Windows drop it; the tray window thread does everything else and also watches
//! the hook, reinstalling it if Windows removed it anyway.

use crate::config::{self, Config};
use crate::i18n::tr;
use crate::layout::{cross, Options, PxRect, Screen};
use crate::monitors;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, TRUE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL};
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, OpenProcess, OpenProcessToken,
    QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetLastInputInfo, RegisterHotKey, LASTINPUTINFO, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const DAEMON_CLASS: &str = "MilliMouseDaemon";
pub const SETTINGS_TITLE: &str = "MilliMouse";
const WM_TRAY: u32 = WM_APP + 1;
pub const WM_RELOAD: u32 = WM_APP + 2;
const WM_UPDATE_READY: u32 = WM_APP + 3;

/// Installer downloaded by the update thread, run by main() once the daemon has exited.
static PENDING_UPDATE: Mutex<Option<crate::update::Update>> = Mutex::new(None);

pub fn take_update() -> Option<crate::update::Update> {
    PENDING_UPDATE.lock().ok()?.take()
}

/// Check a minute after start, then daily. Only for installed copies: they run elevated, so
/// the silent installer needs no UAC prompt.
fn start_update_thread(hwnd: HWND) {
    let hwnd = hwnd as isize; // HWND is not Send
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
        if config::try_load().is_ok_and(|c| c.auto_update) {
            if let Some(u) = crate::update::fetch() {
                *PENDING_UPDATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(u);
                unsafe { PostMessageW(hwnd as HWND, WM_UPDATE_READY, 0, 0) };
                return;
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(24 * 3600 - 60));
    });
}
const ID_OPEN: usize = 1;
const ID_TOGGLE: usize = 2;
const ID_EXIT: usize = 3;

// ---------- hook (shared with the hook thread) ----------

/// The few Win32 calls the hook makes, behind a trait so the hook logic is unit-tested.
pub trait Sys {
    fn clip(&self) -> RECT;
    fn set_clip(&mut self, r: Option<&RECT>);
    fn set_pos(&mut self, x: i32, y: i32);
}

pub struct Win;

impl Sys for Win {
    fn clip(&self) -> RECT {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetClipCursor(&mut r) };
        r
    }
    fn set_clip(&mut self, r: Option<&RECT>) {
        unsafe { ClipCursor(r.map_or(null(), |r| r as *const RECT)) };
    }
    fn set_pos(&mut self, x: i32, y: i32) {
        unsafe { SetCursorPos(x, y) };
    }
}

pub struct Hook<S: Sys> {
    sys: S,
    screens: Vec<Screen>,
    cur: usize,
    opt: Options,
    active: bool,
    /// Bounds of the whole desktop: what GetClipCursor reports when nobody clips.
    desktop: RECT,
    /// The clip we set last; any other non-desktop clip belongs to another app (games, VMs).
    ours: Option<RECT>,
}

static HOOK: Mutex<Hook<Win>> = Mutex::new(Hook {
    sys: Win,
    screens: Vec::new(),
    cur: 0,
    opt: Options { corner: false, loop_x: false, loop_y: false },
    active: false,
    desktop: RECT { left: 0, top: 0, right: 0, bottom: 0 },
    ours: None,
});

/// Incremented by the hook on every mouse event; the watchdog checks it moves.
static HOOK_EVENTS: AtomicU32 = AtomicU32::new(0);
/// GetTickCount of the tray thread's last timer tick; 0 until the first one.
static TRAY_BEAT: AtomicU32 = AtomicU32::new(0);

fn rect(r: &PxRect) -> RECT {
    RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

fn same(a: &RECT, b: &RECT) -> bool {
    (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom)
}

impl<S: Sys> Hook<S> {
    fn set_clip(&mut self, i: usize) {
        let r = rect(&self.screens[i].px);
        self.sys.set_clip(Some(&r));
        self.ours = Some(r);
    }

    /// Release only our own clip, never another app's.
    fn release(&mut self) {
        if let Some(o) = self.ours.take() {
            if same(&self.sys.clip(), &o) {
                self.sys.set_clip(None);
            }
        }
    }

    fn foreign_clip(&self, clip: &RECT) -> bool {
        !same(clip, &self.desktop) && self.ours.as_ref().is_none_or(|o| !same(clip, o))
    }

    /// Returns true when the cursor was warped and the original move must be swallowed.
    fn on_move(&mut self, x: i32, y: i32, injected: bool) -> bool {
        if !self.active || self.screens.is_empty() {
            return false;
        }
        let clip = self.sys.clip();
        if self.foreign_clip(&clip) {
            return false; // a game or VM owns the cursor right now
        }
        if self.screens[self.cur].px.contains(x, y) {
            if !same(&clip, &rect(&self.screens[self.cur].px)) {
                self.set_clip(self.cur); // Windows drops clips on some focus changes
            }
            return false;
        }
        // shortcut: injected relative moves (Barrier, Mouse without Borders) are treated like
        // absolute ones and only followed, never mapped; map them too if users ask.
        if !injected {
            if let Some((to, px, py)) = cross(&self.screens, self.cur, x, y, self.opt) {
                self.cur = to;
                self.set_clip(to);
                self.sys.set_pos(px, py);
                return true;
            }
        }
        // Absolute moves (tablet, pen, remote desktop) or a lost clip: follow the cursor.
        if let Some(i) = self.screens.iter().position(|s| s.px.contains(x, y)) {
            self.cur = i;
            self.set_clip(i);
        }
        false
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        HOOK_EVENTS.fetch_add(1, Ordering::Relaxed);
        if wparam == WM_MOUSEMOVE as WPARAM {
            let info = &*(lparam as *const MSLLHOOKSTRUCT);
            let injected = info.flags & LLMHF_INJECTED != 0;
            // try_lock: if the tray thread is updating the layout, let this one move pass.
            let warped = HOOK.try_lock().map(|mut h| h.on_move(info.pt.x, info.pt.y, injected)).unwrap_or(false);
            if warped {
                return 1;
            }
        }
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

/// Starts the hook thread; returns its thread id, or None if the hook could not be installed.
fn start_hook_thread() -> Option<u32> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let hk = SetWindowsHookExW(WH_MOUSE_LL, Some(hook_proc), GetModuleHandleW(null()), 0);
        let _ = tx.send((!hk.is_null()).then(|| GetCurrentThreadId()));
        if hk.is_null() {
            return;
        }
        // Fail-safe: if the tray thread (rescue hotkey, watchdog) stops ticking, stop clipping
        // so the cursor can never stay trapped. The tray turns it back on when it recovers.
        SetTimer(null_mut(), 0, 1000, None);
        // Three stale ticks in a row: after sleep both timers fire late, and one stale reading
        // is just the tray not having ticked yet.
        let mut stale = 0;
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message != WM_TIMER {
                continue;
            }
            let beat = TRAY_BEAT.load(Ordering::Relaxed);
            stale = if beat != 0 && GetTickCount().wrapping_sub(beat) > 5000 { stale + 1 } else { 0 };
            if stale >= 3 {
                if let Ok(mut h) = HOOK.try_lock() {
                    h.active = false;
                    h.release();
                }
            }
        }
        UnhookWindowsHookEx(hk);
    });
    rx.recv().ok().flatten()
}

fn hook() -> std::sync::MutexGuard<'static, Hook<Win>> {
    HOOK.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------- tray thread ----------

#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum Pause {
    #[default]
    None,
    Excluded,
    Fullscreen,
    Admin,
}

#[derive(Default)]
struct Tray {
    cfg: Config,
    pause: Pause,
    hwnd: HWND,
    taskbar_created: u32,
    hotkey_ok: bool,
    hook_thread: u32,
    // Watchdog: cursor position and hook event count at the previous timer tick.
    last_pt: (i32, i32),
    last_events: u32,
    silent_ticks: u32,
    admin_told: bool,
}

thread_local! {
    static TRAY: RefCell<Tray> = RefCell::new(Tray { hwnd: null_mut(), ..Default::default() });
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Push config/pause state to the hook and set or release the clip.
fn sync_hook(t: &Tray, screens: Option<Vec<Screen>>) {
    let mut h = hook();
    if let Some(s) = screens {
        h.screens = s;
        let mut pt = POINT { x: 0, y: 0 };
        unsafe { GetCursorPos(&mut pt) };
        h.cur = h.screens.iter().position(|s| s.px.contains(pt.x, pt.y)).unwrap_or(0);
        h.desktop = unsafe {
            let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
            RECT { left: x, top: y, right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN), bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN) }
        };
    }
    h.opt = t.cfg.options();
    h.active = t.cfg.enabled && t.pause == Pause::None && h.screens.len() > 1;
    if !h.active {
        h.release();
    } else if !h.foreign_clip(&h.sys.clip()) {
        let cur = h.cur;
        h.set_clip(cur);
    }
}

fn reload(t: &mut Tray) {
    // A broken file keeps the settings already in memory.
    if let Ok(c) = config::try_load() {
        t.cfg = c;
    }
    sync_hook(t, Some(monitors::load(&t.cfg)));
    tray_icon(t, NIM_MODIFY, None);
}

fn tray_icon(t: &Tray, action: u32, balloon: Option<(&str, &str)>) {
    if t.hwnd.is_null() {
        return;
    }
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = t.hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = unsafe {
        let ico = LoadImageW(
            GetModuleHandleW(null()),
            1 as _, // icon resource id 1, set in build.rs
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            0,
        );
        if ico.is_null() { LoadIconW(null_mut(), IDI_APPLICATION) } else { ico }
    };
    let state = match (t.cfg.enabled, t.pause) {
        (false, _) => tr("desactivado", "off"),
        (_, Pause::Excluded) => tr("en pausa (app excluida)", "paused (excluded app)"),
        (_, Pause::Fullscreen) => tr("en pausa (pantalla completa)", "paused (full screen)"),
        (_, Pause::Admin) => tr("en pausa (ventana de administrador)", "paused (administrator window)"),
        _ => tr("activado", "on"),
    };
    copy(&mut nid.szTip, &format!("MilliMouse: {state}"));
    if let Some((title, text)) = balloon {
        nid.uFlags |= NIF_INFO;
        nid.dwInfoFlags = NIIF_WARNING;
        copy(&mut nid.szInfoTitle, title);
        copy(&mut nid.szInfo, text);
    }
    unsafe { Shell_NotifyIconW(action, &nid) };
}

fn copy(dst: &mut [u16], s: &str) {
    let w = wide(s);
    let n = w.len().min(dst.len());
    dst[..n].copy_from_slice(&w[..n]);
    dst[dst.len() - 1] = 0;
}

fn open_process(pid: u32) -> Option<HANDLE> {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    (!h.is_null()).then_some(h)
}

fn exe_of_pid(pid: u32) -> Option<String> {
    let h = open_process(pid)?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) };
    unsafe { CloseHandle(h) };
    if ok == 0 {
        return None;
    }
    String::from_utf16_lossy(&buf[..len as usize]).rsplit('\\').next().map(str::to_owned)
}

pub fn we_are_elevated() -> bool {
    token_elevated(unsafe { GetCurrentProcess() })
}

/// Scheduled task created by the installer: runs MilliMouse with highest privileges, so the
/// hook keeps working over administrator windows, without a UAC prompt.
const TASK: &str = "MilliMouse";

/// Start the elevated instance through the task. False if there is no task (portable or dev
/// build) or it could not start.
pub fn run_task() -> bool {
    use std::os::windows::process::CommandExt;
    let sys = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
    std::process::Command::new(sys.join("System32").join("schtasks.exe"))
        .args(["/Run", "/TN", TASK])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .status()
        .is_ok_and(|s| s.success())
}

fn token_elevated(process: HANDLE) -> bool {
    unsafe {
        let mut tok: HANDLE = null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut tok) == 0 {
            return false;
        }
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0;
        let ok = GetTokenInformation(tok, TokenElevation, (&mut e as *mut TOKEN_ELEVATION).cast(), size_of::<TOKEN_ELEVATION>() as u32, &mut len);
        CloseHandle(tok);
        ok != 0 && e.TokenIsElevated != 0
    }
}

fn pid_of(w: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(w, &mut pid) };
    pid
}

fn exe_of_window(w: HWND) -> Option<String> {
    exe_of_pid(pid_of(w))
}

fn class_of(w: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(w, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Full screen = covers the whole monitor without a title bar. A maximized window also
/// overhangs its monitor (by the frame width) when there is no taskbar, so it must not count.
fn covers_monitor(style: u32, zoomed: bool, wr: &RECT, m: &RECT) -> bool {
    !zoomed
        && style & WS_CAPTION != WS_CAPTION
        && wr.left <= m.left
        && wr.top <= m.top
        && wr.right >= m.right
        && wr.bottom >= m.bottom
}

fn is_fullscreen(w: HWND) -> bool {
    if w.is_null() || matches!(class_of(w).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
        return false;
    }
    unsafe {
        let mon = MonitorFromWindow(w, MONITOR_DEFAULTTONULL);
        if mon.is_null() {
            return false;
        }
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let mut wr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        GetMonitorInfoW(mon, &mut mi);
        GetWindowRect(w, &mut wr);
        covers_monitor(GetWindowLongW(w, GWL_STYLE) as u32, IsZoomed(w) != 0, &wr, &mi.rcMonitor)
    }
}

/// Why MilliMouse should step aside for the current foreground window, if at all.
fn pause_reason(cfg: &Config) -> Pause {
    let w = unsafe { GetForegroundWindow() };
    if w.is_null() || pid_of(w) == unsafe { GetCurrentProcessId() } {
        return Pause::None;
    }
    if !cfg.exclude.is_empty() && exe_of_window(w).is_some_and(|e| cfg.is_excluded(&e)) {
        return Pause::Excluded;
    }
    // Windows does not deliver mouse events to our hook while an elevated window has focus
    // (UIPI), so keeping the clip would trap the cursor.
    if !we_are_elevated() {
        if let Some(h) = open_process(pid_of(w)) {
            let elevated = token_elevated(h);
            unsafe { CloseHandle(h) };
            if elevated {
                return Pause::Admin;
            }
        }
    }
    if cfg.pause_fullscreen && is_fullscreen(w) {
        return Pause::Fullscreen;
    }
    Pause::None
}

fn check_pause(t: &mut Tray) {
    let p = pause_reason(&t.cfg);
    if p != t.pause {
        t.pause = p;
        sync_hook(t, None);
        // Say once per run why it stopped working over admin windows, so it does not look broken.
        let balloon = (p == Pause::Admin && !t.admin_told).then(|| {
            t.admin_told = true;
            (
                tr("MilliMouse en pausa", "MilliMouse paused"),
                tr(
                    "Windows no deja controlar el ratón sobre ventanas de administrador. Vuelve solo al cambiar de ventana.",
                    "Windows blocks mouse control over administrator windows. It resumes when you switch windows.",
                ),
            )
        });
        tray_icon(t, NIM_MODIFY, balloon);
    }
}

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    TRAY.with(|s| {
        if let Ok(mut t) = s.try_borrow_mut() {
            check_pause(&mut t);
        }
    });
}

/// If the cursor moved but the hook saw nothing for two ticks, Windows removed it
/// (LowLevelHooksTimeout on a very busy PC): release the clip and reinstall.
fn watchdog(t: &mut Tray) {
    let mut pt = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut pt) };
    let events = HOOK_EVENTS.load(Ordering::Relaxed);
    // Only real input counts: SetCursorPos from other apps moves the cursor without hook events.
    let mut lii = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let real = unsafe { GetLastInputInfo(&mut lii) } != 0 && unsafe { GetTickCount() }.wrapping_sub(lii.dwTime) < 1500;
    t.silent_ticks = silent_ticks(t.silent_ticks, (pt.x, pt.y) != t.last_pt, real, events != t.last_events);
    (t.last_pt, t.last_events) = ((pt.x, pt.y), events);
    if t.silent_ticks >= 3 && hook().active {
        t.silent_ticks = 0;
        hook().release();
        unsafe { PostThreadMessageW(t.hook_thread, WM_QUIT, 0, 0) };
        if let Some(id) = start_hook_thread() {
            t.hook_thread = id;
            sync_hook(t, None);
        }
    }
}

/// Consecutive ticks in which the cursor moved with real user input but the hook saw nothing.
/// Input from the keyboard also counts as "real", so it takes 3 ticks in a row to act.
fn silent_ticks(prev: u32, moved: bool, real_input: bool, hook_saw_events: bool) -> u32 {
    if moved && real_input && !hook_saw_events { prev + 1 } else { 0 }
}

/// Visible top-level windows as (hwnd, exe name, title).
pub fn windows() -> Vec<(HWND, String, String)> {
    unsafe extern "system" fn cb(w: HWND, data: LPARAM) -> BOOL {
        let out = &mut *(data as *mut Vec<(HWND, String, String)>);
        if IsWindowVisible(w) != 0 {
            let mut buf = [0u16; 256];
            let n = GetWindowTextW(w, buf.as_mut_ptr(), buf.len() as i32);
            let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
            if !title.is_empty() {
                if let Some(exe) = exe_of_window(w) {
                    out.push((w, exe, title));
                }
            }
        }
        TRUE
    }
    let mut out = Vec::new();
    unsafe { EnumWindows(Some(cb), &mut out as *mut _ as LPARAM) };
    out
}

/// A window with this title that belongs to a MilliMouse process (not, say, an Explorer
/// window opened on a folder called "MilliMouse").
pub fn find_own_window(title: &str) -> Option<HWND> {
    let me = std::env::current_exe().ok()?.file_name()?.to_string_lossy().to_lowercase();
    windows().into_iter().find(|(_, exe, t)| t == title && exe.to_lowercase() == me).map(|(w, _, _)| w)
}

/// Exe names of apps with a visible window, for the exclusion picker.
pub fn open_apps() -> Vec<String> {
    let own = unsafe { GetCurrentProcessId() };
    let mut v: Vec<String> = windows()
        .into_iter()
        .filter(|(w, _, _)| pid_of(*w) != own)
        .map(|(_, exe, _)| exe)
        .filter(|e| !e.eq_ignore_ascii_case("explorer.exe") && !e.eq_ignore_ascii_case("millimouse.exe"))
        .collect();
    v.sort_by_key(|e| e.to_lowercase());
    v.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    v
}

pub fn open_settings() {
    if let Some(w) = find_own_window(SETTINGS_TITLE) {
        unsafe {
            ShowWindow(w, SW_RESTORE);
            SetForegroundWindow(w);
        }
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--settings").spawn();
    }
}

fn toggle(t: &mut Tray) {
    // Re-read first so a toggle never overwrites settings just saved from the window;
    // with a broken file, toggle in memory only and leave the file for the user to fix.
    let ok = match config::try_load() {
        Ok(c) => {
            t.cfg = c;
            true
        }
        Err(_) => false,
    };
    t.cfg.enabled = !t.cfg.enabled;
    if ok {
        let _ = config::save(&t.cfg);
    }
    sync_hook(t, None);
    tray_icon(t, NIM_MODIFY, None);
}

fn show_menu(t: &Tray) {
    unsafe {
        let m = CreatePopupMenu();
        let open = wide(tr("Abrir ajustes", "Open settings"));
        let label = if t.hotkey_ok { format!("{}\tCtrl+Alt+Shift+M", tr("Activado", "Enabled")) } else { tr("Activado", "Enabled").into() };
        let on = wide(&label);
        let exit = wide(tr("Salir", "Exit"));
        AppendMenuW(m, MF_STRING, ID_OPEN, open.as_ptr());
        AppendMenuW(m, MF_STRING | if t.cfg.enabled { MF_CHECKED } else { 0 }, ID_TOGGLE, on.as_ptr());
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(m, MF_STRING, ID_EXIT, exit.as_ptr());
        SetMenuDefaultItem(m, ID_OPEN as u32, 0);
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(t.hwnd); // required so the menu closes when clicking elsewhere
        TrackPopupMenu(m, TPM_RIGHTBUTTON, pt.x, pt.y, 0, t.hwnd, null());
        PostMessageW(t.hwnd, WM_NULL, 0, 0);
        DestroyMenu(m);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // Outside the borrow: the tray menu's modal loop holds it, but the thread is still alive.
    if msg == WM_TIMER {
        TRAY_BEAT.store(GetTickCount(), Ordering::Relaxed);
    }
    let handled = TRAY.with(|s| {
        let Ok(mut t) = s.try_borrow_mut() else { return false };
        match msg {
            WM_TRAY => match lparam as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => open_settings(),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(&t),
                _ => {}
            },
            WM_COMMAND => match wparam & 0xffff {
                ID_OPEN => open_settings(),
                ID_TOGGLE => toggle(&mut t),
                // Posted, not DestroyWindow here: WM_DESTROY must run outside this borrow.
                ID_EXIT => {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                _ => {}
            },
            WM_HOTKEY => toggle(&mut t),
            WM_TIMER => {
                check_pause(&mut t); // also catches a window going full screen after focus
                watchdog(&mut t);
                sync_hook(&t, None); // re-arms the hook after the fail-safe turned it off
            }
            WM_DISPLAYCHANGE | WM_RELOAD => reload(&mut t),
            // Exit; main() then runs the installer, which restarts MilliMouse.
            WM_UPDATE_READY => {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            WM_DESTROY => {
                tray_icon(&t, NIM_DELETE, None);
                hook().release();
                PostQuitMessage(0);
            }
            m if m == t.taskbar_created && m != 0 => tray_icon(&t, NIM_ADD, None), // Explorer restarted
            _ => return false,
        }
        true
    });
    if handled {
        0
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

fn error_box(text: &str) {
    let (t, c) = (wide(text), wide("MilliMouse (error)"));
    unsafe { MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), MB_ICONERROR) };
}

pub fn run() {
    // Never leave the cursor clipped if anything panics.
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        unsafe { ClipCursor(null()) };
        prev(info);
    }));
    let first_run = !config::path().exists();
    if first_run {
        let _ = config::save(&Config::default());
    }
    unsafe {
        let hinst = GetModuleHandleW(null());
        let class = wide(DAEMON_CLASS);
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = hinst;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        // Hidden top-level window (not message-only) so it receives WM_DISPLAYCHANGE broadcasts.
        let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_OVERLAPPED, 0, 0, 0, 0, null_mut(), null_mut(), hinst, null());
        if hwnd.is_null() {
            return error_box(tr("No se pudo crear la ventana interna.", "Could not create the internal window."));
        }
        let Some(hook_thread) = start_hook_thread() else {
            DestroyWindow(hwnd);
            return error_box(tr("No se pudo instalar el hook del ratón.", "Could not install the mouse hook."));
        };
        let tb = wide("TaskbarCreated");
        let hotkey_ok = RegisterHotKey(hwnd, 1, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, 'M' as u32) != 0;
        TRAY.with(|s| {
            let mut t = s.borrow_mut();
            t.hwnd = hwnd;
            t.hotkey_ok = hotkey_ok;
            t.hook_thread = hook_thread;
            t.taskbar_created = RegisterWindowMessageW(tb.as_ptr());
            // When elevated, UIPI drops messages from lower-integrity processes: let Explorer's
            // restart notice and the settings window's reload request through.
            for m in [t.taskbar_created, WM_RELOAD] {
                ChangeWindowMessageFilterEx(hwnd, m, MSGFLT_ALLOW, null_mut());
            }
            reload(&mut t);
            tray_icon(&t, NIM_ADD, None);
            if !hotkey_ok {
                let title = tr("Atajo de rescate no disponible", "Rescue shortcut unavailable");
                let msg = tr(
                    "Otra aplicación usa Ctrl+Alt+Shift+M. Usa el menú de este icono para desactivar MilliMouse.",
                    "Another app uses Ctrl+Alt+Shift+M. Use this icon's menu to turn MilliMouse off.",
                );
                tray_icon(&t, NIM_MODIFY, Some((title, msg)));
            }
            if std::env::args().any(|a| a == "--updated") {
                let msg = format!("{} {}", tr("Actualizado a la versión", "Updated to version"), env!("CARGO_PKG_VERSION"));
                tray_icon(&t, NIM_MODIFY, Some(("MilliMouse", &msg)));
            }
            check_pause(&mut t);
        });
        if we_are_elevated() {
            start_update_thread(hwnd);
        }
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(), Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        SetTimer(hwnd, 1, 1000, None);
        if first_run {
            open_settings();
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        TRAY.with(|s| PostThreadMessageW(s.borrow().hook_thread, WM_QUIT, 0, 0));
        hook().release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::auto_layout;

    #[derive(Default)]
    struct Fake {
        clip: Option<RECT>,
        pos: Option<(i32, i32)>,
    }

    const DESK: RECT = RECT { left: 0, top: 0, right: 5760, bottom: 2160 };

    #[test]
    fn watchdog_needs_real_silent_movement() {
        let mut n = 0;
        for _ in 0..3 {
            n = silent_ticks(n, true, true, false);
        }
        assert_eq!(n, 3); // hook dead: acts on the 3rd tick
        assert_eq!(silent_ticks(2, true, false, false), 0); // SetCursorPos from another app
        assert_eq!(silent_ticks(2, true, true, true), 0); // hook alive
        assert_eq!(silent_ticks(2, false, true, false), 0); // typing, cursor still
    }

    #[test]
    fn fullscreen_vs_maximized() {
        let m = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let over = RECT { left: -8, top: -8, right: 1928, bottom: 1088 }; // maximized, no taskbar
        assert!(!covers_monitor(WS_OVERLAPPEDWINDOW, true, &over, &m));
        assert!(!covers_monitor(WS_OVERLAPPEDWINDOW, false, &over, &m));
        assert!(covers_monitor(WS_POPUP, false, &m, &m)); // borderless game
        assert!(!covers_monitor(WS_POPUP, false, &RECT { right: 1280, ..m }, &m));
    }

    impl Sys for Fake {
        fn clip(&self) -> RECT {
            self.clip.unwrap_or(DESK)
        }
        fn set_clip(&mut self, r: Option<&RECT>) {
            self.clip = r.copied();
        }
        fn set_pos(&mut self, x: i32, y: i32) {
            self.pos = Some((x, y));
        }
    }

    fn hook() -> Hook<Fake> {
        let px = |l, t, w, h| PxRect { left: l, top: t, right: l + w, bottom: t + h };
        let mut screens = vec![
            Screen { name: "A".into(), px: px(0, 0, 3840, 2160), w_mm: 597.0, h_mm: 336.0, ..Default::default() },
            Screen { name: "B".into(), px: px(3840, 0, 1920, 1080), w_mm: 531.0, h_mm: 299.0, ..Default::default() },
        ];
        auto_layout(&mut screens);
        Hook { sys: Fake::default(), screens, cur: 0, opt: Options::default(), active: true, desktop: DESK, ours: None }
    }

    #[test]
    fn clips_when_inside_and_warps_at_edge() {
        let mut h = hook();
        assert!(!h.on_move(100, 100, false));
        assert!(same(&h.sys.clip(), &rect(&h.screens[0].px)));
        assert!(h.on_move(3840, 1080, false));
        assert_eq!(h.cur, 1);
        assert_eq!(h.sys.pos.map(|p| p.0), Some(3840));
        assert!(same(&h.sys.clip(), &rect(&h.screens[1].px)));
    }

    #[test]
    fn steps_aside_for_foreign_clip() {
        let mut h = hook();
        h.sys.clip = Some(RECT { left: 100, top: 100, right: 900, bottom: 700 }); // a game's clip
        assert!(!h.on_move(3840, 1080, false));
        assert_eq!(h.sys.pos, None);
        h.release();
        assert!(h.sys.clip.is_some(), "never clears another app's clip");
    }

    #[test]
    fn injected_moves_are_followed_not_mapped() {
        let mut h = hook();
        h.on_move(100, 100, false);
        h.sys.clip = None; // clip lost, tablet jumps to B
        assert!(!h.on_move(4000, 500, true));
        assert_eq!((h.cur, h.sys.pos), (1, None));
        assert!(same(&h.sys.clip(), &rect(&h.screens[1].px)));
    }

    #[test]
    fn inactive_does_nothing_and_release_frees_own_clip() {
        let mut h = hook();
        h.on_move(100, 100, false);
        h.release();
        assert!(h.sys.clip.is_none());
        h.active = false;
        assert!(!h.on_move(3840, 1080, false));
        assert!(h.sys.clip.is_none());
    }
}
