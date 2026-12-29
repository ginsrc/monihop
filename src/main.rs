#![windows_subsystem = "windows"]
#![cfg(target_os = "windows")]

mod app;
mod config;
mod input;
mod platform;
mod presentation;
mod ui;
mod update;
mod windowing;

fn main() {
    app::start();
}
