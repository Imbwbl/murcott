use std::collections::BTreeMap;

use eframe::egui;

use crate::ui::app::MurcottApp;

fn library_tree(ui: &mut egui::Ui, app: &mut MurcottApp) {
    let mut artists: BTreeMap<&str, BTreeMap<&str, Vec<usize>>> = BTreeMap::new();
    for (index, song) in app.songs.iter().enumerate() {
        let album = if song.artist.is_empty() {
            ""
        } else {
            &song.album
        };
        artists
            .entry(&song.artist)
            .or_default()
            .entry(album)
            .or_default()
            .push(index);
    }

    let mut play = None;
    let mut add = None;
    for (artist, albums) in artists {
        group(ui, artist, |ui| {
            for (album, tracks) in albums {
                group(ui, album, |ui| {
                    for index in tracks {
                        let song = &app.songs[index];
                        let label = egui::Label::new(&song.title)
                            .truncate()
                            .sense(egui::Sense::click_and_drag());
                        let response = ui.add(label).on_hover_text(&song.title);
                        if response.drag_started() {
                            response.dnd_set_drag_payload(song.clone());
                        }
                        response.context_menu(|ui| {
                            if ui.button("Add to playlist").clicked() {
                                add = Some(song.clone());
                                ui.close();
                            }
                        });
                        if response.double_clicked() {
                            play = Some(index);
                        }
                    }
                });
            }
        });
    }
    if let Some(song) = add {
        app.add_to_playlist(song);
    }
    if let Some(index) = play {
        app.play_song(index);
    }
}

fn group(ui: &mut egui::Ui, name: &str, contents: impl FnOnce(&mut egui::Ui)) {
    if name.is_empty() {
        contents(ui);
    } else {
        ui.collapsing(name, contents);
    }
}

pub fn build(ui: &mut egui::Ui, app: &mut MurcottApp) {
    egui::Panel::left("left_pannel")
        .default_size(210.0)
        .resizable(true)
        .show(ui, |ui| {
            ui.heading("Library");
            egui::ScrollArea::vertical().show(ui, |ui| {
                library_tree(ui, app);
            });
        });
}
