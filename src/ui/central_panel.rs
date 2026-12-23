use eframe::egui;
use egui_extras::Column;

use crate::ui::app::MurcottApp;

const HEADERS: [&str; 6] = ["Track", "Title", "Artist", "Album", "Length", "Filename"];

pub fn build(app: &mut MurcottApp, ui: &mut egui::Ui) {
    let songs = &app.songs;
    let mut clicked_song = None;
    egui::CentralPanel::default().show(ui, |ui| {
        egui::ScrollArea::horizontal()
            .id_salt("songs_horizontal_scroll")
            .show(ui, |ui| {
                egui_extras::TableBuilder::new(ui)
                    .id_salt("songs_panel")
                    .striped(true)
                    .sense(egui::Sense::click())
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::auto().resizable(true))
                    .column(Column::auto().resizable(true))
                    .column(Column::auto().resizable(true))
                    .column(Column::auto().resizable(true))
                    .column(Column::auto().resizable(true))
                    .column(Column::auto().resizable(true))
                    .header(20.0, |mut header| {
                        for header_name in HEADERS {
                            header.col(|ui| {
                                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                                    ui.heading(header_name);
                                });
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(20.0, songs.len(), |mut row| {
                            let row_index = row.index();
                            let song = &songs[row_index];
                            row.set_selected(
                                app.current_song
                                    .as_ref()
                                    .is_some_and(|playing| playing.path == song.path),
                            );

                            row.col(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(song.track.to_string());
                                    },
                                );
                            });
                            row.col(|ui| {
                                ui.label(&song.title);
                            });
                            row.col(|ui| {
                                ui.label(&song.artist);
                            });
                            row.col(|ui| {
                                ui.label(&song.album);
                            });
                            row.col(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(format!(
                                            "{}:{:02}",
                                            song.length_secs / 60,
                                            song.length_secs % 60
                                        ));
                                    },
                                );
                            });
                            row.col(|ui| {
                                ui.label(&song.filename);
                            });

                            if row.response().double_clicked() {
                                clicked_song = Some(row_index);
                            }
                        });
                    });
            });
    });

    if let Some(index) = clicked_song {
        app.play_song(index);
    }
}
