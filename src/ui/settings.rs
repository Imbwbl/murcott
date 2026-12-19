use eframe::egui;

use crate::{song, ui::app::MurcottApp};

pub fn build(app: &mut MurcottApp, ui: &egui::Ui) {
    let mut open = app.show_settings;
    egui::Window::new("Settings")
        .open(&mut open)
        .show(ui, |ui| {
            ui.heading("Settings");
            ui.horizontal(|ui| {
                ui.label("Music location");
                if ui.button("Choose Folder...").clicked() {
                    let mut dialog = rfd::FileDialog::new();
                    if let Some(current) = &app.songs_path {
                        dialog = dialog.set_directory(current);
                    }
                    if let Some(folder) = dialog.pick_folder() {
                        app.songs = song::get_songs(&folder);
                        app.songs_path = Some(folder);
                        app.library_changed();
                    }
                }

                if let Some(path) = &app.songs_path {
                    ui.label(path.display().to_string());
                } else {
                    ui.label("No folder selected");
                }
            });
        });
    app.show_settings = open;
}
