use eframe::egui;

use crate::{network, song, ui::app::MurcottApp};

pub fn build(app: &mut MurcottApp, ui: &egui::Ui) {
    egui::Window::new("Settings")
        .open(&mut app.show_settings)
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
                        app.browser.filter(&app.songs);
                        let _ = app
                            .net_tx
                            .send(network::Command::UpdateSongs(app.songs.clone()));
                    }
                }

                if let Some(path) = &app.songs_path {
                    ui.label(path.display().to_string());
                } else {
                    ui.label("No folder selected");
                }
            });
        });
}
