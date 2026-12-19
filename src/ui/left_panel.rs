use std::collections::BTreeMap;

use eframe::egui;

use crate::ui::app::MurcottApp;

#[derive(Debug, Default)]
struct Library {
    artists: BTreeMap<String, Artist>,
}

#[derive(Debug, Default)]
struct Artist {
    albums: BTreeMap<String, Album>,
}

#[derive(Debug, Default)]
struct Album {
    songs: Vec<String>,
}

pub fn build(ui: &mut egui::Ui, app: &mut MurcottApp) {
    let mut lib = Library::default();
    for song in &app.songs {
        lib.artists
            .entry(song.artist.clone())
            .or_default()
            .albums
            .entry(song.album.clone())
            .or_default()
            .songs
            .push(song.title.clone());
    }
    egui::Panel::left("left_pannel")
        .resizable(false)
        .show(ui, |ui| {
            ui.heading("Library");
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (artist_name, artist) in &lib.artists {
                    ui.collapsing(artist_name, |ui| {
                        for (album_name, album) in &artist.albums {
                            ui.collapsing(album_name, |ui| {
                                for title in &album.songs {
                                    ui.label(title);
                                }
                            });
                        }
                    });
                }
            });
        });
}
