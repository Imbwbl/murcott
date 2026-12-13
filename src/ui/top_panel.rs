use eframe::egui;

use crate::ui::app::MurcottApp;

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
                    ui.menu_button("Download musics", |ui| {
                        if app.browser.libraries.is_empty() {
                            ui.label("No libraries found");
                        }
                        for &peer in &app.browser.libraries {
                            if ui.button(super::left_panel::label(peer)).clicked() {
                                app.select_library(Some(peer));
                                ui.close();
                                break;
                            }
                        }
                    });
                    if ui.button("Exit").clicked() {
                        ui.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
        });
}
