use eframe::egui;
use egui_extras::Column;

use crate::{song::Song, ui::app::MurcottApp};

const HEADERS: [&str; 6] = ["Track", "Title", "Artist", "Album", "Length", "Filename"];

pub fn build(app: &mut MurcottApp, ui: &mut egui::Ui) {
    let mut clicked_song = None;
    let mut edit = None;
    let panel = egui::CentralPanel::default().show(ui, |ui| {
        playlist_bar(app, ui);
        if app.show_playlist && app.playlist.is_empty() {
            ui.label("Empty playlist");
            return;
        }
        let songs = if app.show_playlist {
            &app.playlist
        } else {
            &app.songs
        };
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

                            let response = row.response();
                            if response.double_clicked() {
                                clicked_song = Some(song.clone());
                            }
                            response.context_menu(|ui| {
                                let label = if app.show_playlist {
                                    "Remove from playlist"
                                } else {
                                    "Add to playlist"
                                };
                                if ui.button(label).clicked() {
                                    edit = Some(row_index);
                                    ui.close();
                                }
                            });
                        });
                    });
            });
    });

    if let Some(song) = clicked_song {
        app.play(song);
    }
    if let Some(index) = edit {
        if app.show_playlist {
            app.playlist.remove(index);
        } else {
            app.add_to_playlist(app.songs[index].clone());
        }
    }
    if let Some(song) = panel.response.dnd_release_payload::<Song>() {
        app.add_to_playlist((*song).clone());
    }
}

fn playlist_bar(app: &mut MurcottApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut app.show_playlist, false, "Library");
        ui.selectable_value(
            &mut app.show_playlist,
            true,
            format!("Playlist ({})", app.playlist.len()),
        );
        if app.show_playlist && !app.playlist.is_empty() && ui.button("Clear playlist").clicked() {
            app.playlist.clear();
        }
        if egui::DragAndDrop::has_payload_of_type::<Song>(ui.ctx()) {
            ui.strong("Drop here to add to the playlist");
        } else if app.playlist.is_empty() {
            ui.weak("Drag a song here or right-click a track to add it");
        } else if !app.show_playlist {
            ui.weak("Next follows the playlist");
        }
    });
}
