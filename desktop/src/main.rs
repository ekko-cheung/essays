#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cloud;
mod desktop;
mod image_storage;
mod service;
mod settings;
mod single_instance;
mod updates;
mod workspace;

fn main() {
    if !workspace::graphic_worker() {
        desktop::run();
    }
}
