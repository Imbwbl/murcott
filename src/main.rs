use std::env;

use eframe::egui;

mod audio;
mod network;
mod song;
mod ui;

#[allow(clippy::absolute_paths, clippy::derive_partial_eq_without_eq)]
pub mod music {
    include!(concat!(env!("OUT_DIR"), "/music.v1.rs"));
}

fn main() {
    let app_name = env::args()
        .nth(1)
        .or_else(|| env::var("MURCOTT_APP_NAME").ok())
        .unwrap_or_else(|| "murcott".to_string());

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(egui::Vec2::new(1080.0, 540.0)),
        ..Default::default()
    };
    let _ = eframe::run_native(
        &app_name,
        native_options,
        Box::new(|cc| Ok(Box::new(ui::app::MurcottApp::new(cc)))),
    );
}
