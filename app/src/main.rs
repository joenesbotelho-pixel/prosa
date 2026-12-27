#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod icons;
mod model;
mod theme;
mod ui;

use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Prosa").with_icon(icons::window_icon()).with_inner_size([1240.0, 800.0]).with_min_inner_size([960.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native("Prosa", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
