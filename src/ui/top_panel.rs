use eframe::egui;

use crate::ui::app::{MurcottApp, View};

pub fn build(app: &mut MurcottApp, ui: &mut egui::Ui) {
    egui::Panel::top("top_pannel")
        .resizable(false)
        .show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("Settings").clicked() {
                        app.show_settings = true;
                        ui.close();
                    }
                    if ui.button("Download musics").clicked() {
                        app.select_library(View::All);
                        ui.close();
                    }
                    if ui.button("Exit").clicked() {
                        ui.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
        });
}
