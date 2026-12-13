//! MilliMouse: moves the cursor between monitors by physical size (mm), not pixels.
//! No arguments: tray icon + mouse hook. `--settings`: settings window.
#![windows_subsystem = "windows"]

mod config;
mod daemon;
mod gui;
mod i18n;
mod icon;
mod layout;
mod monitors;
mod update;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

fn main() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if std::env::args().any(|a| a == "--settings") {
        return gui::run();
    }
    // Installed copies run elevated through a scheduled task (see daemon::run_task).
    // --from-task stops a loop if the task ever starts us without elevation.
    if !daemon::we_are_elevated() && !std::env::args().any(|a| a == "--from-task") && daemon::run_task() {
        return;
    }
    // Single instance; the installer also checks this mutex before updating or uninstalling.
    let name = daemon::wide("MilliMouseMutex");
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return daemon::open_settings();
    }
    daemon::run();
    if let Some(u) = daemon::take_update() {
        unsafe { CloseHandle(mutex) }; // setup waits for this mutex before replacing the exe
        update::install(&u);
    }
}
