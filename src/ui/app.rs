use std::path::PathBuf;

use eframe::egui;

use crate::{song, ui};

#[derive(Default)]
pub struct MurcottApp {
    pub show_settings: bool,
    pub songs: Vec<song::Song>,
    pub songs_path: Option<PathBuf>,
    pub progress: f32,
    pub prev_volume: f32,
    pub volume: f32,
}

impl MurcottApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Customize egui here with cc.egui_ctx.set_fonts and cc.egui_ctx.set_global_style.
        // Restore app state using cc.storage (requires the "persistence" feature).
        // Use the cc.gl (a glow::Context) to create graphics shaders and buffers that you can use
        // for e.g. egui::PaintCallback.
        let songs_path: Option<PathBuf> = cc
            .storage
            .and_then(|storage| eframe::get_value(storage, "murcott.songs_path"));
        let songs = songs_path
            .as_ref()
            .map_or_else(Vec::new, |path| song::get_songs(path.as_path()));

        Self {
            songs,
            songs_path,
            ..Self::default()
        }
    }
}

impl eframe::App for MurcottApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Some(path) = &self.songs_path {
            eframe::set_value(storage, "murcott.songs_path", path);
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.songs.is_empty() {
            self.show_settings = true;
            ui::settings::build(self, ui);
            return;
        }
        ui::settings::build(self, ui);
        ui::menu_bar::build(self, ui);
        ui::bottom_pannel::build(self, ui, &self.songs.clone());
        ui::left_panel::build(ui);
        ui::central_panel::build(ui, &self.songs.clone());
    }
}
