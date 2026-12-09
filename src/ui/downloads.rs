use eframe::egui;

use crate::{song, ui::app::MurcottApp};

pub fn build(app: &mut MurcottApp, ui: &egui::Ui) {
    egui::Window::new("Downloads")
        .open(&mut app.show_downloads)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Downloads");
                ui.add(
                    eframe::egui::TextEdit::singleline(&mut app.downloads_query)
                        .font(egui::TextStyle::Heading),
                );
                if ui.button("Search").clicked() {
                    let client = app.wreq_client.clone();
                    app.rt.spawn(async move {
                        let resp = client
                            .post("https://pingly.us.kg/api/all")
                            .send()
                            .await
                            .expect("Failed to send the request");
                        println!("{}", resp.text().await.expect("Failed to see the response"));
                    });
                }
            });
        });
}
