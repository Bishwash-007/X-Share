//! XShare desktop executable entry point.

// Prevents an additional console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    xshare_desktop_lib::run();
}
