use eframe::egui;

use crate::{network, song, ui::app::MurcottApp};

pub fn build(app: &mut MurcottApp, ui: &mut egui::Ui) {
    egui::CentralPanel::default().show(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(100.0);
            ui.heading("Welcome to murcott");
            ui.add_space(100.0);
            ui.label(
                egui::RichText::new("You need to choose where music is going to be picked up")
                    .italics(),
            );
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
        });
    });
}
